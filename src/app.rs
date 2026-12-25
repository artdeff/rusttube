use eframe::egui::{self, CornerRadius, Frame, Margin, RichText, Stroke, Vec2};
use eframe::glow;
use reqwest::Client;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};
use tokio::runtime::Runtime;
use tokio::sync::mpsc;

use crate::auth::{self, GoogleAuth};
use crate::models::{
    AppRoute, QualityPreset, SponsorSegment, StreamInfo, VideoDetails, VideoItem, VideoPage,
    HOME_CATEGORIES,
};
use crate::player::VideoPlayer;
use crate::sponsorblock;
use crate::storage::Storage;
use crate::thumbnails::ThumbnailCache;
use crate::ui::history::show_history_page;
use crate::ui::settings::show_settings_page;
use crate::ui::sidebar::show_sidebar;
use crate::ui::subscriptions::show_subscriptions_page;
use crate::ui::theme;
use crate::ui::topbar::show_topbar;
use crate::ui::video_grid::show_video_grid;
use crate::ui::watch::{show_mini_player, show_watch_page, WatchViewState};
use crate::ui::{draw_pill_button, process_ram_mb, UiAction};
use crate::youtube;

enum AsyncEvent {
    HomeLoaded {
        category_idx: usize,
        append: bool,
        result: Result<VideoPage, String>,
    },
    SearchLoaded {
        query: String,
        append: bool,
        result: Result<VideoPage, String>,
    },
    ChannelVideosLoaded {
        channel_id: String,
        append: bool,
        result: Result<VideoPage, String>,
    },
    SubscriptionsFeedLoaded(Vec<VideoItem>),
    ChannelResolved(Result<(String, String), String>),
    StreamResolved {
        video_id: String,
        generation: u64,
        resume_secs: Option<f64>,
        result: Result<StreamInfo, String>,
    },
    VideoDetailsLoaded {
        video_id: String,
        result: Result<VideoDetails, String>,
    },
    SponsorSegmentsLoaded {
        video_id: String,
        result: Result<Vec<SponsorSegment>, String>,
    },
    YtdlpVersionChecked(Result<String, String>),
    GoogleLoginCompleted {
        source: Option<String>,
        result: Result<(String, String, String), String>,
    },
    GoogleSubscriptionsSynced(Result<Vec<(String, String)>, String>),
}

pub struct RustTubeApp {
    rt: Runtime,
    http: Client,
    event_tx: mpsc::Sender<AsyncEvent>,
    event_rx: mpsc::Receiver<AsyncEvent>,
    storage: Storage,
    auth: GoogleAuth,
    player: VideoPlayer,
    thumbnails: ThumbnailCache,

    route: AppRoute,
    nav_back: Vec<AppRoute>,
    nav_forward: Vec<AppRoute>,
    sidebar_open: bool,
    search_query: String,
    focus_search_requested: bool,

    stream_cache: HashMap<(String, QualityPreset), (StreamInfo, Instant)>,

    home_category_idx: usize,
    home_videos: Vec<VideoItem>,
    home_continuation: Option<String>,
    home_loading: bool,
    home_loading_more: bool,
    home_error: Option<String>,

    search_videos: Vec<VideoItem>,
    search_continuation: Option<String>,
    search_loading: bool,
    search_loading_more: bool,
    search_error: Option<String>,

    channel_videos: Vec<VideoItem>,
    channel_continuation: Option<String>,
    channel_loading: bool,
    channel_loading_more: bool,
    channel_error: Option<String>,

    subs_feed: Vec<VideoItem>,
    subs_loading: bool,
    subs_channel_input: String,
    subs_filter_channel_id: Option<String>,

    history_filter: String,

    login_modal_open: bool,
    login_busy: bool,
    login_status: Option<String>,
    zen_choices: Vec<(String, String)>,

    watch: WatchViewState,
    stream_generation: u64,
    skipped_segments: HashSet<String>,
    last_skipped_segment: Option<(String, f64)>,

    ytdlp_status: String,
    status_banner: Option<(String, Instant)>,

    last_history_save: Instant,
    last_ram_poll: Instant,
    ram_mb_cached: f64,
}

impl RustTubeApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::configure_fonts(&cc.egui_ctx);
        theme::apply_youtube_dark_theme(&cc.egui_ctx);

        let rt = Runtime::new().expect("Impossible de créer le runtime Tokio");
        let http = youtube::build_http_client();
        let (event_tx, event_rx) = mpsc::channel(64);
        let storage = Storage::load();
        let auth = GoogleAuth::load(&storage.data_dir, storage.settings.google_auth_user);

        let custom_lib = if storage.settings.libmpv_path.trim().is_empty() {
            None
        } else {
            Some(storage.settings.libmpv_path.as_str())
        };
        let player = VideoPlayer::new(
            cc.egui_ctx.clone(),
            custom_lib,
            storage.settings.hwdec_enabled,
            storage.settings.volume,
        );
        let thumbnails = ThumbnailCache::new(http.clone(), rt.handle().clone());

        let mut watch = WatchViewState::default();
        watch.current_quality = storage.settings.default_quality;

        let mut app = Self {
            rt,
            http,
            event_tx,
            event_rx,
            storage,
            auth,
            player,
            thumbnails,
            route: AppRoute::Home,
            nav_back: Vec::new(),
            nav_forward: Vec::new(),
            sidebar_open: true,
            search_query: String::new(),
            focus_search_requested: false,
            stream_cache: HashMap::new(),
            home_category_idx: 0,
            home_videos: Vec::new(),
            home_continuation: None,
            home_loading: false,
            home_loading_more: false,
            home_error: None,
            search_videos: Vec::new(),
            search_continuation: None,
            search_loading: false,
            search_loading_more: false,
            search_error: None,
            channel_videos: Vec::new(),
            channel_continuation: None,
            channel_loading: false,
            channel_loading_more: false,
            channel_error: None,
            subs_feed: Vec::new(),
            subs_loading: false,
            subs_channel_input: String::new(),
            subs_filter_channel_id: None,
            history_filter: String::new(),
            login_modal_open: false,
            login_busy: false,
            login_status: None,
            zen_choices: auth::list_zen_login_choices(),
            watch,
            stream_generation: 0,
            skipped_segments: HashSet::new(),
            last_skipped_segment: None,
            ytdlp_status: "Vérification...".to_string(),
            status_banner: None,
            last_history_save: Instant::now(),
            last_ram_poll: Instant::now() - Duration::from_secs(10),
            ram_mb_cached: process_ram_mb().unwrap_or(0.0),
        };

        if app.auth.is_logged_in() {
            app.refresh_account_info();
        }
        app.load_home(false);
        app.check_ytdlp_version();
        if !app.storage.subscriptions.is_empty() {
            app.refresh_subscriptions();
        }
        app
    }

    fn set_banner(&mut self, msg: impl Into<String>) {
        self.status_banner = Some((msg.into(), Instant::now()));
    }

    fn push_route(&mut self, next: AppRoute) {
        if self.route != next {
            let prev = std::mem::replace(&mut self.route, next);
            self.nav_back.push(prev);
            if self.nav_back.len() > 50 {
                self.nav_back.remove(0);
            }
            self.nav_forward.clear();
        }
    }

    fn go_back(&mut self, ctx: &egui::Context) {
        if let Some(target) = self.nav_back.pop() {
            self.exit_fullscreen_if_needed(ctx);
            let cur = std::mem::replace(&mut self.route, target.clone());
            self.nav_forward.push(cur);
            if self.nav_forward.len() > 50 {
                self.nav_forward.remove(0);
            }
            self.hydrate_route_if_needed(&target);
        }
    }

    fn go_forward(&mut self, ctx: &egui::Context) {
        if let Some(target) = self.nav_forward.pop() {
            self.exit_fullscreen_if_needed(ctx);
            let cur = std::mem::replace(&mut self.route, target.clone());
            self.nav_back.push(cur);
            if self.nav_back.len() > 50 {
                self.nav_back.remove(0);
            }
            self.hydrate_route_if_needed(&target);
        }
    }

    fn hydrate_route_if_needed(&mut self, target: &AppRoute) {
        match target {
            AppRoute::Home => {
                if self.home_videos.is_empty() && !self.home_loading {
                    self.load_home(false);
                }
            }
            AppRoute::Search(q) => {
                self.search_query = q.clone();
                if self.search_videos.is_empty() && !self.search_loading {
                    self.run_search_internal(q.clone(), false);
                }
            }
            AppRoute::Channel { id, name } => {
                if self.channel_videos.is_empty() && !self.channel_loading {
                    self.open_channel_internal(id.clone(), name.clone(), false);
                }
            }
            AppRoute::Subscriptions => {
                if self.subs_feed.is_empty()
                    && !self.storage.subscriptions.is_empty()
                    && !self.subs_loading
                {
                    self.refresh_subscriptions();
                }
            }
            _ => {}
        }
    }

    fn refresh_account_info(&self) {
        let client = self.http.clone();
        let auth = self.auth.clone();
        let tx = self.event_tx.clone();
        self.rt.spawn(async move {
            let res = auth::fetch_account_info(&client, &auth)
                .await
                .map_err(|e| e.to_string());
            let _ = tx
                .send(AsyncEvent::GoogleLoginCompleted {
                    source: None,
                    result: res,
                })
                .await;
        });
    }

    fn load_home(&mut self, append: bool) {
        let continuation = if append {
            match self.home_continuation.clone() {
                Some(tok) => Some(tok),
                None => return,
            }
        } else {
            self.home_videos.clear();
            self.home_continuation = None;
            None
        };

        if append {
            self.home_loading_more = true;
        } else {
            self.home_loading = true;
            self.home_error = None;
        }

        let category_idx = self.home_category_idx;
        let client = self.http.clone();
        let auth = if self.auth.is_logged_in() {
            Some(self.auth.clone())
        } else {
            None
        };
        let ytdlp = self.storage.settings.ytdlp_path.clone();
        let tx = self.event_tx.clone();
        self.rt.spawn(async move {
            let res = youtube::fetch_home_page(
                &client,
                auth.as_ref(),
                category_idx,
                continuation.as_deref(),
                &ytdlp,
            )
            .await
            .map_err(|e| e.to_string());
            let _ = tx
                .send(AsyncEvent::HomeLoaded {
                    category_idx,
                    append,
                    result: res,
                })
                .await;
        });
    }

    fn run_search(&mut self, query: String, append: bool) {
        if !append {
            self.push_route(AppRoute::Search(query.clone()));
        }
        self.run_search_internal(query, append);
    }

    fn run_search_internal(&mut self, query: String, append: bool) {
        let continuation = if append {
            match self.search_continuation.clone() {
                Some(tok) => Some(tok),
                None => return,
            }
        } else {
            self.search_videos.clear();
            self.search_continuation = None;
            None
        };

        if append {
            self.search_loading_more = true;
        } else {
            self.search_loading = true;
            self.search_error = None;
        }

        let client = self.http.clone();
        let auth = if self.auth.is_logged_in() {
            Some(self.auth.clone())
        } else {
            None
        };
        let ytdlp = self.storage.settings.ytdlp_path.clone();
        let tx = self.event_tx.clone();
        self.rt.spawn(async move {
            let res = youtube::search_videos_page(
                &client,
                auth.as_ref(),
                &query,
                continuation.as_deref(),
                &ytdlp,
            )
            .await
            .map_err(|e| e.to_string());
            let _ = tx
                .send(AsyncEvent::SearchLoaded {
                    query,
                    append,
                    result: res,
                })
                .await;
        });
    }

    fn open_channel(&mut self, channel_id: String, channel_name: String, append: bool) {
        if !append {
            self.push_route(AppRoute::Channel {
                id: channel_id.clone(),
                name: channel_name.clone(),
            });
        }
        self.open_channel_internal(channel_id, channel_name, append);
    }

    fn open_channel_internal(&mut self, channel_id: String, _channel_name: String, append: bool) {
        let continuation = if append {
            match self.channel_continuation.clone() {
                Some(tok) => Some(tok),
                None => return,
            }
        } else {
            self.channel_videos.clear();
            self.channel_continuation = None;
            None
        };

        if append {
            self.channel_loading_more = true;
        } else {
            self.channel_loading = true;
            self.channel_error = None;
        }

        let client = self.http.clone();
        let auth = if self.auth.is_logged_in() {
            Some(self.auth.clone())
        } else {
            None
        };
        let ytdlp = self.storage.settings.ytdlp_path.clone();
        let tx = self.event_tx.clone();
        self.rt.spawn(async move {
            let res = youtube::fetch_channel_page(
                &client,
                auth.as_ref(),
                &channel_id,
                continuation.as_deref(),
                &ytdlp,
            )
            .await
            .map_err(|e| e.to_string());
            let _ = tx
                .send(AsyncEvent::ChannelVideosLoaded {
                    channel_id,
                    append,
                    result: res,
                })
                .await;
        });
    }

    fn refresh_subscriptions(&mut self) {
        self.subs_loading = true;
        let client = self.http.clone();
        let subs = self.storage.subscriptions.clone();
        let tx = self.event_tx.clone();
        self.rt.spawn(async move {
            let feed = youtube::fetch_subscriptions_feed(&client, &subs).await;
            let _ = tx.send(AsyncEvent::SubscriptionsFeedLoaded(feed)).await;
        });
    }

    fn add_channel_by_input(&mut self, input: String) {
        let client = self.http.clone();
        let tx = self.event_tx.clone();
        self.set_banner(format!("Résolution de la chaîne '{input}'..."));
        self.rt.spawn(async move {
            let res = youtube::resolve_channel(&client, &input)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(AsyncEvent::ChannelResolved(res)).await;
        });
    }

    fn login_from_browser(&mut self, browser: String) {
        self.login_busy = true;
        self.login_status = Some(format!(
            "Recherche de la session YouTube dans {browser} (et ses containers)..."
        ));
        let ytdlp = self.storage.settings.ytdlp_path.clone();
        let cookies_path = self.auth.cookies_path.clone();
        let auth_user = self.auth.auth_user;
        let client = self.http.clone();
        let tx = self.event_tx.clone();
        self.rt.spawn(async move {
            match auth::extract_cookies_from_browser(&ytdlp, &browser, &cookies_path).await {
                Ok(source_label) => {
                    let temp_auth = GoogleAuth::load(
                        cookies_path.parent().unwrap_or(&cookies_path),
                        auth_user,
                    );
                    match auth::fetch_account_info(&client, &temp_auth).await {
                        Ok(info) => {
                            let _ = tx
                                .send(AsyncEvent::GoogleLoginCompleted {
                                    source: Some(source_label),
                                    result: Ok(info),
                                })
                                .await;
                        }
                        Err(e) => {
                            let _ = std::fs::remove_file(&cookies_path);
                            let _ = tx
                                .send(AsyncEvent::GoogleLoginCompleted {
                                    source: Some(source_label),
                                    result: Err(e.to_string()),
                                })
                                .await;
                        }
                    }
                }
                Err(e) => {
                    let _ = tx
                        .send(AsyncEvent::GoogleLoginCompleted {
                            source: None,
                            result: Err(e.to_string()),
                        })
                        .await;
                }
            }
        });
    }

    fn sync_google_subscriptions(&mut self) {
        if !self.auth.is_logged_in() {
            self.login_modal_open = true;
            return;
        }
        self.set_banner("Synchronisation des abonnements Google...");
        let client = self.http.clone();
        let auth = self.auth.clone();
        let tx = self.event_tx.clone();
        self.rt.spawn(async move {
            let res = auth::fetch_google_subscriptions(&client, &auth)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(AsyncEvent::GoogleSubscriptionsSynced(res)).await;
        });
    }

    fn open_video(&mut self, video: VideoItem, quality: QualityPreset, resume_override: Option<f64>) {
        self.persist_current_history();

        let video_id = video.id.clone();
        let resume_secs = resume_override.or_else(|| self.storage.get_resume_position(&video_id));

        self.push_route(AppRoute::Watch(video_id.clone()));
        self.watch.current_video = Some(video.clone());
        self.watch.details = None;
        self.watch.loading_stream = true;
        self.watch.stream_error = None;
        self.watch.current_quality = quality;
        self.watch.description_expanded = false;
        self.watch.sponsor_segments.clear();
        self.watch.skip_toast = None;
        self.skipped_segments.clear();
        self.last_skipped_segment = None;

        self.storage
            .add_or_update_history(video, resume_secs.unwrap_or(0.0), 0.0);

        self.spawn_stream_resolve(video_id.clone(), quality, resume_secs);

        // Charger détails + vidéos similaires (« À suivre »)
        let client = self.http.clone();
        let auth = if self.auth.is_logged_in() {
            Some(self.auth.clone())
        } else {
            None
        };
        let tx = self.event_tx.clone();
        let vid_details = video_id.clone();
        self.rt.spawn(async move {
            let res = youtube::fetch_video_details(&client, auth.as_ref(), &vid_details)
                .await
                .map_err(|e| e.to_string());
            let _ = tx
                .send(AsyncEvent::VideoDetailsLoaded {
                    video_id: vid_details,
                    result: res,
                })
                .await;
        });

        if self.storage.settings.sponsorblock_enabled {
            let client = self.http.clone();
            let tx = self.event_tx.clone();
            let cats = self.storage.settings.sponsorblock_categories.clone();
            self.rt.spawn(async move {
                let res = sponsorblock::fetch_segments(&client, &video_id, &cats)
                    .await
                    .map_err(|e| e.to_string());
                let _ = tx
                    .send(AsyncEvent::SponsorSegmentsLoaded {
                        video_id,
                        result: res,
                    })
                    .await;
            });
        }
    }

    fn spawn_stream_resolve(
        &mut self,
        video_id: String,
        quality: QualityPreset,
        resume_secs: Option<f64>,
    ) {
        // Cache mémoire des flux (0 ms à la réouverture pendant 30 min)
        let cache_key = (video_id.clone(), quality);
        if let Some((cached, at)) = self.stream_cache.get(&cache_key) {
            if at.elapsed() < Duration::from_secs(30 * 60) {
                self.watch.loading_stream = false;
                self.watch.stream_error = None;
                self.player.load_stream(cached, resume_secs);
                return;
            }
        }

        self.stream_generation = self.stream_generation.wrapping_add(1);
        let gen = self.stream_generation;
        self.watch.loading_stream = true;
        self.watch.stream_error = None;

        let ytdlp = self.storage.settings.ytdlp_path.clone();
        let cookies_file = self.auth.cookies_file_arg();
        let cookies_browser = self.storage.settings.cookies_from_browser.clone();
        let tx = self.event_tx.clone();
        self.rt.spawn(async move {
            let res = youtube::resolve_stream(
                &video_id,
                quality,
                &ytdlp,
                cookies_file.as_deref(),
                cookies_browser.as_deref(),
            )
            .await
            .map_err(|e| e.to_string());
            let _ = tx
                .send(AsyncEvent::StreamResolved {
                    video_id,
                    generation: gen,
                    resume_secs,
                    result: res,
                })
                .await;
        });
    }

    fn check_ytdlp_version(&mut self) {
        let ytdlp = self.storage.settings.ytdlp_path.clone();
        let tx = self.event_tx.clone();
        self.rt.spawn(async move {
            let res = youtube::check_ytdlp_version(&ytdlp)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(AsyncEvent::YtdlpVersionChecked(res)).await;
        });
    }

    fn persist_current_history(&mut self) {
        let snap = self.player.poll_state();
        if snap.has_media && snap.position_secs > 1.0 {
            if let Some(video) = self.watch.current_video.clone() {
                self.storage
                    .add_or_update_history(video, snap.position_secs, snap.duration_secs);
            }
        }
    }

    fn append_unique(target: &mut Vec<VideoItem>, new_items: Vec<VideoItem>) {
        let existing: HashSet<String> = target.iter().map(|v| v.id.clone()).collect();
        for item in new_items {
            if !existing.contains(&item.id) && !target.iter().any(|v| v.id == item.id) {
                target.push(item);
            }
        }
    }

    fn poll_events(&mut self, ctx: &egui::Context) {
        while let Ok(ev) = self.event_rx.try_recv() {
            match ev {
                AsyncEvent::HomeLoaded {
                    category_idx,
                    append,
                    result,
                } => {
                    if category_idx != self.home_category_idx {
                        continue;
                    }
                    self.home_loading = false;
                    self.home_loading_more = false;
                    match result {
                        Ok(page) => {
                            if append {
                                Self::append_unique(&mut self.home_videos, page.videos);
                            } else {
                                self.home_videos = page.videos;
                            }
                            self.home_continuation = page.continuation;
                            self.home_error = None;
                        }
                        Err(e) => {
                            if !append {
                                self.home_error = Some(e);
                            } else {
                                self.set_banner(format!("Erreur chargement : {e}"));
                            }
                        }
                    }
                }
                AsyncEvent::SearchLoaded {
                    query,
                    append,
                    result,
                } => {
                    if matches!(&self.route, AppRoute::Search(q) if q == &query) {
                        self.search_loading = false;
                        self.search_loading_more = false;
                        match result {
                            Ok(page) => {
                                if append {
                                    Self::append_unique(&mut self.search_videos, page.videos);
                                } else {
                                    self.search_videos = page.videos;
                                }
                                self.search_continuation = page.continuation;
                                self.search_error = None;
                            }
                            Err(e) => {
                                if !append {
                                    self.search_error = Some(e);
                                } else {
                                    self.set_banner(format!("Erreur chargement : {e}"));
                                }
                            }
                        }
                    }
                }
                AsyncEvent::ChannelVideosLoaded {
                    channel_id,
                    append,
                    result,
                } => {
                    if matches!(&self.route, AppRoute::Channel { id, .. } if id == &channel_id) {
                        self.channel_loading = false;
                        self.channel_loading_more = false;
                        match result {
                            Ok(page) => {
                                if append {
                                    Self::append_unique(&mut self.channel_videos, page.videos);
                                } else {
                                    self.channel_videos = page.videos;
                                }
                                self.channel_continuation = page.continuation;
                                self.channel_error = None;
                            }
                            Err(e) => {
                                if !append {
                                    self.channel_error = Some(e);
                                }
                            }
                        }
                    }
                }
                AsyncEvent::SubscriptionsFeedLoaded(feed) => {
                    self.subs_loading = false;
                    self.subs_feed = feed;
                }
                AsyncEvent::ChannelResolved(res) => match res {
                    Ok((id, name)) => {
                        if self.storage.add_subscription(id, name.clone()) {
                            self.set_banner(format!("Abonné à {name} !"));
                            self.refresh_subscriptions();
                        } else {
                            self.set_banner(format!("Déjà abonné à {name}."));
                        }
                    }
                    Err(e) => self.set_banner(format!("Erreur : {e}")),
                },
                AsyncEvent::StreamResolved {
                    video_id,
                    generation,
                    resume_secs,
                    result,
                } => {
                    if generation != self.stream_generation {
                        continue;
                    }
                    self.watch.loading_stream = false;
                    match result {
                        Ok(stream) => {
                            if let Some(vid) = &mut self.watch.current_video {
                                if vid.id == video_id {
                                    if vid.title.is_empty() && !stream.title.is_empty() {
                                        vid.title = stream.title.clone();
                                    }
                                    if vid.channel_name.is_empty() && !stream.channel_name.is_empty() {
                                        vid.channel_name = stream.channel_name.clone();
                                    }
                                    if vid.channel_id.is_empty() && !stream.channel_id.is_empty() {
                                        vid.channel_id = stream.channel_id.clone();
                                    }
                                    if vid.duration_secs.is_none() {
                                        vid.duration_secs = stream.duration_secs;
                                    }
                                    if vid.description.is_empty() && !stream.description.is_empty() {
                                        vid.description = stream.description.clone();
                                    }
                                    if vid.published_text.is_empty() && !stream.upload_date.is_empty() {
                                        vid.published_text = stream.upload_date.clone();
                                    }
                                    if vid.thumbnail_url.is_empty() && !stream.thumbnail_url.is_empty() {
                                        vid.thumbnail_url = stream.thumbnail_url.clone();
                                    }
                                }
                            }
                            if self.stream_cache.len() >= 30 {
                                if let Some(oldest_key) = self
                                    .stream_cache
                                    .iter()
                                    .min_by_key(|(_, (_, t))| *t)
                                    .map(|(k, _)| k.clone())
                                {
                                    self.stream_cache.remove(&oldest_key);
                                }
                            }
                            self.stream_cache.insert(
                                (video_id.clone(), self.watch.current_quality),
                                (stream.clone(), Instant::now()),
                            );
                            self.player.load_stream(&stream, resume_secs);
                            self.watch.stream_error = None;
                        }
                        Err(e) => {
                            self.watch.stream_error = Some(e);
                        }
                    }
                }
                AsyncEvent::VideoDetailsLoaded { video_id, result } => {
                    if self
                        .watch
                        .current_video
                        .as_ref()
                        .map(|v| v.id == video_id)
                        .unwrap_or(false)
                    {
                        if let Ok(details) = result {
                            if let Some(vid) = &mut self.watch.current_video {
                                if vid.title.is_empty() && !details.video.title.is_empty() {
                                    vid.title = details.video.title.clone();
                                }
                                if vid.channel_id.is_empty() && !details.video.channel_id.is_empty() {
                                    vid.channel_id = details.video.channel_id.clone();
                                }
                                if vid.channel_name.is_empty() && !details.video.channel_name.is_empty() {
                                    vid.channel_name = details.video.channel_name.clone();
                                }
                                if vid.channel_avatar_url.is_empty()
                                    && !details.video.channel_avatar_url.is_empty()
                                {
                                    vid.channel_avatar_url =
                                        details.video.channel_avatar_url.clone();
                                }
                            }
                            self.watch.details = Some(details);
                        }
                    }
                }
                AsyncEvent::SponsorSegmentsLoaded { video_id, result } => {
                    if self
                        .watch
                        .current_video
                        .as_ref()
                        .map(|v| v.id == video_id)
                        .unwrap_or(false)
                    {
                        if let Ok(segs) = result {
                            self.watch.sponsor_segments = segs;
                        }
                    }
                }
                AsyncEvent::YtdlpVersionChecked(res) => {
                    self.ytdlp_status = match res {
                        Ok(v) => format!("OK — version {v}"),
                        Err(e) => format!("Introuvable ({e})"),
                    };
                }
                AsyncEvent::GoogleLoginCompleted { source, result } => {
                    self.login_busy = false;
                    match result {
                        Ok((name, handle, avatar_url)) => {
                            let was_open = self.login_modal_open;
                            self.auth.reload_from_disk();
                            if !name.is_empty() {
                                self.auth.account_name = Some(name);
                            }
                            if !handle.is_empty() {
                                self.auth.account_handle = Some(handle);
                            }
                            if !avatar_url.is_empty() {
                                self.auth.account_avatar_url = Some(avatar_url);
                            }
                            self.login_status = None;
                            if was_open {
                                self.login_modal_open = false;
                                let src = source
                                    .map(|s| format!(" via {s}"))
                                    .unwrap_or_default();
                                self.set_banner(format!(
                                    "Connecté en tant que {}{src} !",
                                    self.auth.display_name()
                                ));
                                self.load_home(false);
                                self.sync_google_subscriptions();
                            }
                        }
                        Err(e) => {
                            self.auth.reload_from_disk();
                            if self.login_modal_open {
                                self.login_status = Some(format!("Erreur : {e}"));
                            }
                        }
                    }
                }
                AsyncEvent::GoogleSubscriptionsSynced(res) => match res {
                    Ok(channels) => {
                        let mut added = 0usize;
                        for (id, name) in channels {
                            if self.storage.add_subscription(id, name) {
                                added += 1;
                            }
                        }
                        self.set_banner(format!(
                            "{added} nouvel(s) abonnement(s) Google synchronisé(s) !"
                        ));
                        self.refresh_subscriptions();
                    }
                    Err(e) => self.set_banner(format!("Échec sync abonnements : {e}")),
                },
            }
            ctx.request_repaint();
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        // Boutons latéraux de souris (Précédent / Suivant) actifs partout
        let (mouse_back, mouse_fwd, alt_back, alt_fwd) = ctx.input(|i| {
            (
                i.pointer.button_pressed(egui::PointerButton::Extra1),
                i.pointer.button_pressed(egui::PointerButton::Extra2),
                i.modifiers.alt && i.key_pressed(egui::Key::ArrowLeft),
                i.modifiers.alt && i.key_pressed(egui::Key::ArrowRight),
            )
        });
        if mouse_back || alt_back {
            self.go_back(ctx);
            return;
        }
        if mouse_fwd || alt_fwd {
            self.go_forward(ctx);
            return;
        }

        if ctx.wants_keyboard_input() || self.login_modal_open {
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Backspace)) {
            self.go_back(ctx);
            return;
        }
        let is_watch = matches!(self.route, AppRoute::Watch(_));

        ctx.input(|i| {
            if i.key_pressed(egui::Key::Slash) {
                self.focus_search_requested = true;
            }
            if !is_watch {
                return;
            }
            if i.key_pressed(egui::Key::Space) || i.key_pressed(egui::Key::K) {
                self.player.toggle_pause();
            }
            if i.key_pressed(egui::Key::ArrowLeft) && !i.modifiers.alt {
                self.player.seek_relative(-5.0);
            }
            if i.key_pressed(egui::Key::ArrowRight) && !i.modifiers.alt {
                self.player.seek_relative(5.0);
            }
            if i.key_pressed(egui::Key::J) {
                self.player.seek_relative(-10.0);
            }
            if i.key_pressed(egui::Key::L) {
                self.player.seek_relative(10.0);
            }
            if i.key_pressed(egui::Key::M) {
                let snap = self.player.poll_state();
                self.player.set_mute(!snap.muted);
            }
            if i.key_pressed(egui::Key::ArrowUp) {
                let snap = self.player.poll_state();
                let v = (snap.volume + 5.0).clamp(0.0, 100.0);
                self.player.set_volume(v);
                self.storage.settings.volume = v;
            }
            if i.key_pressed(egui::Key::ArrowDown) {
                let snap = self.player.poll_state();
                let v = (snap.volume - 5.0).clamp(0.0, 100.0);
                self.player.set_volume(v);
                self.storage.settings.volume = v;
            }
            if i.key_pressed(egui::Key::F) {
                self.watch.is_fullscreen = !self.watch.is_fullscreen;
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.watch.is_fullscreen));
            }
            if i.key_pressed(egui::Key::T) && !self.watch.is_fullscreen {
                self.watch.theater_mode = !self.watch.theater_mode;
            }
            if i.key_pressed(egui::Key::Escape) && self.watch.is_fullscreen {
                self.watch.is_fullscreen = false;
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
            }
        });
    }

    fn handle_actions(&mut self, ctx: &egui::Context, actions: Vec<UiAction>) {
        for action in actions {
            match action {
                UiAction::NavigateHome => {
                    self.exit_fullscreen_if_needed(ctx);
                    self.push_route(AppRoute::Home);
                    if self.home_videos.is_empty() && !self.home_loading {
                        self.load_home(false);
                    }
                }
                UiAction::NavigateSubscriptions => {
                    self.exit_fullscreen_if_needed(ctx);
                    self.push_route(AppRoute::Subscriptions);
                    if self.subs_feed.is_empty()
                        && !self.storage.subscriptions.is_empty()
                        && !self.subs_loading
                    {
                        self.refresh_subscriptions();
                    }
                }
                UiAction::NavigateHistory => {
                    self.exit_fullscreen_if_needed(ctx);
                    self.push_route(AppRoute::History);
                }
                UiAction::NavigateSettings => {
                    self.exit_fullscreen_if_needed(ctx);
                    self.push_route(AppRoute::Settings);
                }
                UiAction::NavigateBack => {
                    self.go_back(ctx);
                }
                UiAction::NavigateForward => {
                    self.go_forward(ctx);
                }
                UiAction::Search(q) => {
                    self.exit_fullscreen_if_needed(ctx);
                    self.run_search(q, false);
                }
                UiAction::OpenVideo { video, audio_only } => {
                    let q = if audio_only {
                        QualityPreset::AudioOnly
                    } else {
                        self.storage.settings.default_quality
                    };
                    self.open_video(video, q, None);
                }
                UiAction::OpenChannel { id, name } => {
                    self.exit_fullscreen_if_needed(ctx);
                    self.open_channel(id, name, false);
                }
                UiAction::ToggleSubscribe {
                    channel_id,
                    channel_name,
                } => {
                    if self.storage.is_subscribed(&channel_id) {
                        self.storage.remove_subscription(&channel_id);
                        self.set_banner(format!("Désabonné de {channel_name}."));
                    } else {
                        self.storage
                            .add_subscription(channel_id, channel_name.clone());
                        self.set_banner(format!("Abonné à {channel_name} !"));
                    }
                }
                UiAction::AddChannelByInput(input) => {
                    self.add_channel_by_input(input);
                }
                UiAction::RefreshSubscriptions => {
                    self.refresh_subscriptions();
                }
                UiAction::ImportSubscriptions => {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("Abonnements YouTube", &["csv", "opml", "xml", "json"])
                        .pick_file()
                    {
                        match self.storage.import_subscriptions_from_file(&path) {
                            Ok(added) => {
                                self.set_banner(format!("{added} abonnement(s) importé(s) !"));
                                self.refresh_subscriptions();
                            }
                            Err(e) => self.set_banner(format!("Échec import : {e}")),
                        }
                    }
                }
                UiAction::ExportSubscriptionsOpml => {
                    if let Some(path) = rfd::FileDialog::new()
                        .set_file_name("rusttube-subscriptions.opml")
                        .add_filter("OPML", &["opml"])
                        .save_file()
                    {
                        match self.storage.export_subscriptions_opml(&path) {
                            Ok(()) => self.set_banner("Abonnements exportés en OPML."),
                            Err(e) => self.set_banner(format!("Échec export : {e}")),
                        }
                    }
                }
                UiAction::ExportSubscriptionsJson => {
                    if let Some(path) = rfd::FileDialog::new()
                        .set_file_name("rusttube-subscriptions.json")
                        .add_filter("JSON", &["json"])
                        .save_file()
                    {
                        match self.storage.export_subscriptions_json(&path) {
                            Ok(()) => self.set_banner("Abonnements exportés en JSON."),
                            Err(e) => self.set_banner(format!("Échec export : {e}")),
                        }
                    }
                }
                UiAction::RemoveHistory(video_id) => {
                    self.storage.remove_history_entry(&video_id);
                }
                UiAction::ClearHistory => {
                    self.storage.clear_history();
                    self.set_banner("Historique effacé.");
                }
                UiAction::ChangeQuality(preset) => {
                    if let Some(video) = self.watch.current_video.clone() {
                        let snap = self.player.poll_state();
                        let pos = if snap.position_secs > 1.0 {
                            Some(snap.position_secs)
                        } else {
                            None
                        };
                        self.watch.current_quality = preset;
                        self.spawn_stream_resolve(video.id, preset, pos);
                    }
                }
                UiAction::SaveSettings => {
                    self.storage.save_settings();
                    self.set_banner("Paramètres sauvegardés.");
                }
                UiAction::CheckYtdlpVersion => {
                    self.ytdlp_status = "Vérification...".to_string();
                    self.check_ytdlp_version();
                }
                UiAction::ToggleFullscreen => {
                    self.watch.is_fullscreen = !self.watch.is_fullscreen;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(
                        self.watch.is_fullscreen,
                    ));
                }
                UiAction::ToggleTheater => {
                    self.watch.theater_mode = !self.watch.theater_mode;
                }
                UiAction::PlayNext => {
                    if let Some(next) = self
                        .watch
                        .details
                        .as_ref()
                        .and_then(|d| d.related.first())
                        .cloned()
                    {
                        let q = self.watch.current_quality;
                        self.open_video(next, q, Some(0.0));
                    }
                }
                UiAction::UndoSponsorSkip => {
                    if let Some((_uuid, back_pos)) = self.last_skipped_segment.take() {
                        self.player.seek_absolute(back_pos);
                        self.watch.skip_toast = None;
                    }
                }
                UiAction::ClearThumbnailCache => {
                    self.thumbnails.clear();
                    self.set_banner("Cache des miniatures vidé.");
                }
                UiAction::CopyUrl(url) => {
                    ctx.copy_text(url);
                    self.set_banner("Lien copié dans le presse-papiers.");
                }
                UiAction::RestoreWatch => {
                    if let Some(video) = &self.watch.current_video {
                        let id = video.id.clone();
                        self.push_route(AppRoute::Watch(id));
                    }
                }
                UiAction::CloseMiniPlayer => {
                    self.persist_current_history();
                    self.player.stop();
                    self.watch.current_video = None;
                    self.watch.details = None;
                    self.watch.sponsor_segments.clear();
                }
                UiAction::OpenLoginModal => {
                    self.zen_choices = auth::list_zen_login_choices();
                    self.login_modal_open = true;
                    self.login_status = None;
                }
                UiAction::SetAuthUser(idx) => {
                    self.auth.auth_user = idx;
                    self.storage.settings.google_auth_user = idx;
                    self.storage.save_settings();
                    if self.auth.is_logged_in() {
                        self.set_banner(format!("Bascule sur le compte Google #{}...", idx + 1));
                        self.refresh_account_info();
                        self.load_home(false);
                        self.sync_google_subscriptions();
                    }
                }
                UiAction::LoginFromBrowser(browser) => {
                    self.login_from_browser(browser);
                }
                UiAction::LoginFromCookiesFile => {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("Cookies Netscape", &["txt"])
                        .pick_file()
                    {
                        match auth::import_cookies_file(&path, &self.auth.cookies_path) {
                            Ok(()) => {
                                self.auth.reload_from_disk();
                                self.login_status = Some("Vérification du compte...".to_string());
                                self.login_busy = true;
                                self.refresh_account_info();
                            }
                            Err(e) => {
                                self.login_status = Some(format!("Erreur : {e}"));
                            }
                        }
                    }
                }
                UiAction::SyncGoogleSubscriptions => {
                    self.sync_google_subscriptions();
                }
                UiAction::LogoutGoogle => {
                    self.auth.logout();
                    self.set_banner("Déconnecté du compte Google.");
                    self.load_home(false);
                }
                UiAction::LoadMoreHome => {
                    if !self.home_loading_more {
                        self.load_home(true);
                    }
                }
                UiAction::LoadMoreSearch => {
                    if !self.search_loading_more {
                        if let AppRoute::Search(q) = self.route.clone() {
                            self.run_search(q, true);
                        }
                    }
                }
                UiAction::LoadMoreChannel => {
                    if !self.channel_loading_more {
                        if let AppRoute::Channel { id, name } = self.route.clone() {
                            self.open_channel(id, name, true);
                        }
                    }
                }
                UiAction::SelectHomeCategory(idx) => {
                    if idx != self.home_category_idx {
                        self.home_category_idx = idx;
                        self.load_home(false);
                    }
                }
                UiAction::OpenExternalUrl(url) => {
                    let _ = webbrowser::open(&url);
                }
            }
        }
    }

    fn show_login_modal(&mut self, ctx: &egui::Context, actions: &mut Vec<UiAction>) {
        if !self.login_modal_open {
            return;
        }
        let mut open = self.login_modal_open;
        egui::Window::new("Connexion au compte Google / YouTube")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .default_width(480.0)
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(
                        "Connectez-vous pour retrouver votre accueil personnalisé, synchroniser vos abonnements Google et lire les vidéos restreintes.",
                    )
                    .size(13.0)
                    .color(theme::TEXT_SECONDARY),
                );
                ui.add_space(12.0);

                ui.label(
                    RichText::new("1. Importer la session depuis votre navigateur")
                        .strong()
                        .size(14.0)
                        .color(theme::TEXT_PRIMARY),
                );
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    for (id, label) in &self.zen_choices {
                        let btn = egui::Button::new(
                            RichText::new(label).color(theme::TEXT_PRIMARY),
                        )
                        .fill(theme::BG_CHIP)
                        .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(16))
                        .min_size(Vec2::new(108.0, 32.0));
                        if ui.add_enabled(!self.login_busy, btn).clicked() {
                            actions.push(UiAction::LoginFromBrowser(id.clone()));
                        }
                    }
                    for (id, label) in [
                        ("firefox", "Firefox"),
                        ("edge", "Edge"),
                        ("chrome", "Chrome"),
                        ("brave", "Brave"),
                        ("opera", "Opera"),
                    ] {
                        let btn = egui::Button::new(
                            RichText::new(label).color(theme::TEXT_PRIMARY),
                        )
                        .fill(theme::BG_CHIP)
                        .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(16))
                        .min_size(Vec2::new(78.0, 32.0));
                        if ui.add_enabled(!self.login_busy, btn).clicked() {
                            actions.push(UiAction::LoginFromBrowser(id.to_string()));
                        }
                    }
                });

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Compte Google (si plusieurs connectés) :")
                            .size(12.0)
                            .color(theme::TEXT_SECONDARY),
                    );
                    for idx in 0u8..3u8 {
                        let active = self.auth.auth_user == idx;
                        if ui.selectable_label(active, format!("#{}", idx + 1)).clicked() {
                            self.auth.auth_user = idx;
                            self.storage.settings.google_auth_user = idx;
                            self.storage.save_settings();
                        }
                    }
                });

                ui.add_space(12.0);
                ui.separator();
                ui.add_space(10.0);

                ui.label(
                    RichText::new("2. Ou importer un fichier cookies.txt (tous navigateurs)")
                        .strong()
                        .size(14.0)
                        .color(theme::TEXT_PRIMARY),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(
                        "Utile si Chrome/Edge bloque l'accès direct (chiffrement App-Bound). Exportez vos cookies youtube.com au format Netscape via une extension comme « Get cookies.txt LOCALLY ».",
                    )
                    .size(12.0)
                    .color(theme::TEXT_SECONDARY),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            !self.login_busy,
                            egui::Button::new(
                                RichText::new("Importer cookies.txt")
                                    .color(theme::BG_ROOT)
                                    .strong(),
                            )
                            .fill(theme::TEXT_PRIMARY)
                            .corner_radius(CornerRadius::same(16))
                            .min_size(Vec2::new(160.0, 32.0)),
                        )
                        .clicked()
                    {
                        actions.push(UiAction::LoginFromCookiesFile);
                    }
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Ouvrir YouTube")
                                    .color(theme::YT_BLUE),
                            )
                            .fill(theme::BG_CHIP)
                            .corner_radius(CornerRadius::same(16))
                            .min_size(Vec2::new(120.0, 32.0)),
                        )
                        .clicked()
                    {
                        actions.push(UiAction::OpenExternalUrl(
                            "https://www.youtube.com".to_string(),
                        ));
                    }
                });

                if let Some(status) = &self.login_status {
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new(status)
                            .size(12.5)
                            .color(if status.starts_with("Erreur") {
                                egui::Color32::from_rgb(255, 110, 110)
                            } else {
                                theme::YT_BLUE
                            }),
                    );
                }

                ui.add_space(10.0);
                ui.label(
                    RichText::new(format!(
                        "Stockage 100 % local : {}",
                        self.auth.cookies_path.display()
                    ))
                    .size(11.0)
                    .color(theme::TEXT_MUTED),
                );
            });
        self.login_modal_open = open;
    }

    fn show_load_more_button(
        ui: &mut egui::Ui,
        has_more: bool,
        loading_more: bool,
        action: UiAction,
        actions: &mut Vec<UiAction>,
    ) {
        if !has_more {
            return;
        }
        ui.add_space(12.0);
        ui.vertical_centered(|ui| {
            let lbl = if loading_more {
                "Chargement de plus de vidéos..."
            } else {
                "Charger plus de vidéos"
            };
            let btn = egui::Button::new(
                RichText::new(lbl)
                    .size(13.5)
                    .strong()
                    .color(theme::TEXT_PRIMARY),
            )
            .fill(theme::BG_CHIP)
            .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(18))
            .min_size(Vec2::new(220.0, 38.0));
            if ui.add_enabled(!loading_more, btn).clicked() {
                actions.push(action);
            }
        });
        ui.add_space(20.0);
    }

    fn exit_fullscreen_if_needed(&mut self, ctx: &egui::Context) {
        if self.watch.is_fullscreen {
            self.watch.is_fullscreen = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
        }
    }
}

impl eframe::App for RustTubeApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_events(ctx);
        self.thumbnails.poll(ctx);
        self.handle_shortcuts(ctx);

        if self.last_ram_poll.elapsed() >= Duration::from_secs(2) {
            self.last_ram_poll = Instant::now();
            if let Some(ram) = process_ram_mb() {
                self.ram_mb_cached = ram;
            }
        }

        let snapshot = self.player.poll_state();
        let mut actions = Vec::new();

        // Logique SponsorBlock automatique
        if self.storage.settings.sponsorblock_enabled
            && snapshot.has_media
            && !snapshot.paused
            && !self.watch.seeking_drag
        {
            if let Some(seg) = sponsorblock::find_active_segment(
                &self.watch.sponsor_segments,
                snapshot.position_secs,
                &self.skipped_segments,
            ) {
                let uuid = seg.uuid.clone();
                let end = seg.end_secs;
                let lbl = sponsorblock::category_label(&seg.category).to_string();
                let prev = snapshot.position_secs;
                self.skipped_segments.insert(uuid.clone());
                self.last_skipped_segment = Some((uuid, prev));
                self.watch.skip_toast = Some((lbl, Instant::now()));
                self.player.seek_absolute(end);
            }
        }

        // Sauvegarde périodique de l'historique (toutes les 5s)
        if snapshot.has_media
            && !snapshot.paused
            && self.last_history_save.elapsed() >= Duration::from_secs(5)
        {
            self.last_history_save = Instant::now();
            if let Some(video) = self.watch.current_video.clone() {
                self.storage
                    .add_or_update_history(video, snapshot.position_secs, snapshot.duration_secs);
            }
        }

        // Lecture automatique suivante à la fin
        if snapshot.eof_reached
            && snapshot.has_media
            && self.storage.settings.autoplay_next
            && matches!(self.route, AppRoute::Watch(_))
        {
            actions.push(UiAction::PlayNext);
        }

        if snapshot.has_media && !snapshot.paused {
            ctx.request_repaint_after(Duration::from_millis(120));
        } else if self.watch.loading_stream
            || self.home_loading
            || self.home_loading_more
            || self.search_loading
            || self.search_loading_more
            || self.subs_loading
            || self.login_busy
        {
            ctx.request_repaint_after(Duration::from_millis(150));
        }

        // Interface
        if !self.watch.is_fullscreen {
            show_topbar(
                ctx,
                &mut self.search_query,
                &mut self.sidebar_open,
                &mut self.focus_search_requested,
                self.ram_mb_cached,
                &self.auth,
                !self.nav_back.is_empty(),
                !self.nav_forward.is_empty(),
                &mut self.thumbnails,
                &mut actions,
            );

            if self.sidebar_open {
                show_sidebar(
                    ctx,
                    &self.route,
                    &self.storage.subscriptions,
                    &mut actions,
                );
            }
        }

        let central_frame = Frame::NONE
            .fill(theme::BG_ROOT)
            .inner_margin(if self.watch.is_fullscreen {
                Margin::ZERO
            } else {
                Margin::same(18)
            });

        egui::CentralPanel::default()
            .frame(central_frame)
            .show(ctx, |ui| {
                if !self.watch.is_fullscreen {
                    if let Some((msg, at)) = &self.status_banner {
                        if at.elapsed() < Duration::from_secs(4) {
                            Frame::NONE
                                .fill(theme::BG_ELEVATED)
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::symmetric(12, 8))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(msg).size(13.0).color(theme::TEXT_PRIMARY),
                                    );
                                });
                            ui.add_space(10.0);
                        }
                    }
                }

                match self.route.clone() {
                    AppRoute::Home => {
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.heading(
                                        RichText::new(if self.auth.is_logged_in() && self.home_category_idx == 0 {
                                            "Accueil (personnalisé)"
                                        } else {
                                            "Découvrir"
                                        })
                                        .size(22.0)
                                        .strong()
                                        .color(theme::TEXT_PRIMARY),
                                    );
                                    if ui
                                        .add(
                                            egui::Button::new("Actualiser")
                                                .fill(theme::BG_CHIP)
                                                .corner_radius(CornerRadius::same(16)),
                                        )
                                        .clicked()
                                    {
                                        self.load_home(false);
                                    }
                                });
                                ui.add_space(8.0);
                                egui::ScrollArea::horizontal()
                                    .id_salt("home_categories_scroll")
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            for (idx, (label, _)) in
                                                HOME_CATEGORIES.iter().enumerate()
                                            {
                                                if draw_pill_button(
                                                    ui,
                                                    label,
                                                    idx == self.home_category_idx,
                                                )
                                                .clicked()
                                                {
                                                    actions
                                                        .push(UiAction::SelectHomeCategory(idx));
                                                }
                                            }
                                        });
                                    });
                                ui.add_space(12.0);
                                if self.home_loading {
                                    ui.label(
                                        RichText::new("Chargement des vidéos...")
                                            .color(theme::TEXT_SECONDARY),
                                    );
                                } else if let Some(err) = &self.home_error {
                                    ui.label(
                                        RichText::new(format!("Erreur de chargement : {err}"))
                                            .color(egui::Color32::from_rgb(255, 110, 110)),
                                    );
                                } else if self.home_videos.is_empty() {
                                    ui.label(
                                        RichText::new(
                                            "Aucune vidéo à afficher. Essayez une recherche ci-dessus.",
                                        )
                                        .color(theme::TEXT_SECONDARY),
                                    );
                                } else {
                                    show_video_grid(
                                        ui,
                                        &self.home_videos,
                                        &mut self.thumbnails,
                                        &self.storage,
                                        &mut actions,
                                    );
                                    Self::show_load_more_button(
                                        ui,
                                        self.home_continuation.is_some(),
                                        self.home_loading_more,
                                        UiAction::LoadMoreHome,
                                        &mut actions,
                                    );
                                }
                            });
                    }
                    AppRoute::Search(q) => {
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.heading(
                                    RichText::new(format!("Résultats pour « {q} »"))
                                        .size(20.0)
                                        .strong()
                                        .color(theme::TEXT_PRIMARY),
                                );
                                ui.add_space(12.0);
                                if self.search_loading {
                                    ui.label(
                                        RichText::new("Recherche en cours...")
                                            .color(theme::TEXT_SECONDARY),
                                    );
                                } else if let Some(err) = &self.search_error {
                                    ui.label(
                                        RichText::new(format!("Erreur de recherche : {err}"))
                                            .color(egui::Color32::from_rgb(255, 110, 110)),
                                    );
                                } else if self.search_videos.is_empty() {
                                    ui.label(
                                        RichText::new("Aucun résultat trouvé.")
                                            .color(theme::TEXT_SECONDARY),
                                    );
                                } else {
                                    show_video_grid(
                                        ui,
                                        &self.search_videos,
                                        &mut self.thumbnails,
                                        &self.storage,
                                        &mut actions,
                                    );
                                    Self::show_load_more_button(
                                        ui,
                                        self.search_continuation.is_some(),
                                        self.search_loading_more,
                                        UiAction::LoadMoreSearch,
                                        &mut actions,
                                    );
                                }
                            });
                    }
                    AppRoute::Channel { id, name } => {
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                let is_sub = self.storage.is_subscribed(&id);
                                ui.horizontal(|ui| {
                                    ui.heading(
                                        RichText::new(&name)
                                            .size(22.0)
                                            .strong()
                                            .color(theme::TEXT_PRIMARY),
                                    );
                                    let (lbl, bg, fg) = if is_sub {
                                        ("Abonné ✓", theme::BG_CHIP, theme::TEXT_PRIMARY)
                                    } else {
                                        ("S'abonner", theme::TEXT_PRIMARY, theme::BG_ROOT)
                                    };
                                    if ui
                                        .add(
                                            egui::Button::new(RichText::new(lbl).color(fg).strong())
                                                .fill(bg)
                                                .corner_radius(CornerRadius::same(18)),
                                        )
                                        .clicked()
                                    {
                                        actions.push(UiAction::ToggleSubscribe {
                                            channel_id: id.clone(),
                                            channel_name: name.clone(),
                                        });
                                    }
                                });
                                ui.add_space(12.0);
                                if self.channel_loading {
                                    ui.label(
                                        RichText::new("Chargement des vidéos de la chaîne...")
                                            .color(theme::TEXT_SECONDARY),
                                    );
                                } else if let Some(err) = &self.channel_error {
                                    ui.label(
                                        RichText::new(format!("Erreur : {err}"))
                                            .color(egui::Color32::from_rgb(255, 110, 110)),
                                    );
                                } else {
                                    show_video_grid(
                                        ui,
                                        &self.channel_videos,
                                        &mut self.thumbnails,
                                        &self.storage,
                                        &mut actions,
                                    );
                                    Self::show_load_more_button(
                                        ui,
                                        self.channel_continuation.is_some(),
                                        self.channel_loading_more,
                                        UiAction::LoadMoreChannel,
                                        &mut actions,
                                    );
                                }
                            });
                    }
                    AppRoute::Subscriptions => {
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                show_subscriptions_page(
                                    ui,
                                    &mut self.subs_channel_input,
                                    &mut self.subs_filter_channel_id,
                                    &self.subs_feed,
                                    self.subs_loading,
                                    &mut self.thumbnails,
                                    &self.storage,
                                    &mut actions,
                                );
                            });
                    }
                    AppRoute::History => {
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                show_history_page(
                                    ui,
                                    &mut self.history_filter,
                                    &mut self.thumbnails,
                                    &self.storage,
                                    &mut actions,
                                );
                            });
                    }
                    AppRoute::Watch(_) => {
                        show_watch_page(
                            ui,
                            &mut self.watch,
                            &mut self.player,
                            &snapshot,
                            &mut self.thumbnails,
                            &mut self.storage,
                            &mut actions,
                        );
                    }
                    AppRoute::Settings => {
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                show_settings_page(
                                    ui,
                                    &mut self.storage,
                                    &self.player,
                                    &self.ytdlp_status,
                                    &mut actions,
                                );
                            });
                    }
                }
            });

        // Mini-lecteur flottant en bas à droite hors de la page de lecture
        if !matches!(self.route, AppRoute::Watch(_)) && !self.watch.is_fullscreen {
            show_mini_player(
                ctx,
                &self.watch,
                &mut self.player,
                &snapshot,
                &mut self.thumbnails,
                &mut actions,
            );
        }

        // Modale de connexion Google / YouTube
        self.show_login_modal(ctx, &mut actions);

        self.handle_actions(ctx, actions);
    }

    fn on_exit(&mut self, gl: Option<&glow::Context>) {
        self.persist_current_history();
        self.storage.save_settings();
        self.player.destroy(gl);
    }
}
