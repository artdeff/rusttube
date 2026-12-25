use eframe::egui::{self, CornerRadius, Frame, Margin, RichText};
use eframe::glow;
use reqwest::Client;
use std::collections::HashSet;
use std::time::{Duration, Instant};
use tokio::runtime::Runtime;
use tokio::sync::mpsc;

use crate::models::{AppRoute, QualityPreset, SponsorSegment, StreamInfo, VideoDetails, VideoItem};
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
use crate::ui::watch::{show_watch_page, WatchViewState};
use crate::ui::{process_ram_mb, UiAction};
use crate::youtube;

enum AsyncEvent {
    HomeLoaded(Result<Vec<VideoItem>, String>),
    SearchLoaded {
        query: String,
        result: Result<Vec<VideoItem>, String>,
    },
    ChannelVideosLoaded {
        channel_id: String,
        result: Result<Vec<VideoItem>, String>,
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
}

pub struct RustTubeApp {
    rt: Runtime,
    http: Client,
    event_tx: mpsc::Sender<AsyncEvent>,
    event_rx: mpsc::Receiver<AsyncEvent>,
    storage: Storage,
    player: VideoPlayer,
    thumbnails: ThumbnailCache,

    route: AppRoute,
    sidebar_open: bool,
    search_query: String,
    focus_search_requested: bool,

    home_videos: Vec<VideoItem>,
    home_loading: bool,
    home_error: Option<String>,

    search_videos: Vec<VideoItem>,
    search_loading: bool,
    search_error: Option<String>,

    channel_videos: Vec<VideoItem>,
    channel_loading: bool,
    channel_error: Option<String>,

    subs_feed: Vec<VideoItem>,
    subs_loading: bool,
    subs_channel_input: String,
    subs_filter_channel_id: Option<String>,

    history_filter: String,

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
        theme::apply_youtube_dark_theme(&cc.egui_ctx);

        let rt = Runtime::new().expect("Impossible de créer le runtime Tokio");
        let http = youtube::build_http_client();
        let (event_tx, event_rx) = mpsc::channel(64);
        let storage = Storage::load();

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
            player,
            thumbnails,
            route: AppRoute::Home,
            sidebar_open: true,
            search_query: String::new(),
            focus_search_requested: false,
            home_videos: Vec::new(),
            home_loading: false,
            home_error: None,
            search_videos: Vec::new(),
            search_loading: false,
            search_error: None,
            channel_videos: Vec::new(),
            channel_loading: false,
            channel_error: None,
            subs_feed: Vec::new(),
            subs_loading: false,
            subs_channel_input: String::new(),
            subs_filter_channel_id: None,
            history_filter: String::new(),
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

        app.load_home();
        app.check_ytdlp_version();
        if !app.storage.subscriptions.is_empty() {
            app.refresh_subscriptions();
        }
        app
    }

    fn set_banner(&mut self, msg: impl Into<String>) {
        self.status_banner = Some((msg.into(), Instant::now()));
    }

    fn load_home(&mut self) {
        self.home_loading = true;
        self.home_error = None;
        let client = self.http.clone();
        let ytdlp = self.storage.settings.ytdlp_path.clone();
        let tx = self.event_tx.clone();
        self.rt.spawn(async move {
            let res = youtube::fetch_home_videos(&client, &ytdlp)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(AsyncEvent::HomeLoaded(res)).await;
        });
    }

    fn run_search(&mut self, query: String) {
        self.route = AppRoute::Search(query.clone());
        self.search_loading = true;
        self.search_error = None;
        self.search_videos.clear();
        let client = self.http.clone();
        let ytdlp = self.storage.settings.ytdlp_path.clone();
        let tx = self.event_tx.clone();
        self.rt.spawn(async move {
            let res = youtube::search_videos(&client, &query, &ytdlp)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(AsyncEvent::SearchLoaded { query, result: res }).await;
        });
    }

    fn open_channel(&mut self, channel_id: String, channel_name: String) {
        self.route = AppRoute::Channel {
            id: channel_id.clone(),
            name: channel_name,
        };
        self.channel_loading = true;
        self.channel_error = None;
        self.channel_videos.clear();
        let client = self.http.clone();
        let ytdlp = self.storage.settings.ytdlp_path.clone();
        let tx = self.event_tx.clone();
        self.rt.spawn(async move {
            let res = youtube::fetch_channel_videos(&client, &channel_id, &ytdlp)
                .await
                .map_err(|e| e.to_string());
            let _ = tx
                .send(AsyncEvent::ChannelVideosLoaded {
                    channel_id,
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

    fn open_video(&mut self, video: VideoItem, quality: QualityPreset, resume_override: Option<f64>) {
        // Sauvegarder la position de la vidéo précédente
        self.persist_current_history();

        let video_id = video.id.clone();
        let resume_secs = resume_override.or_else(|| self.storage.get_resume_position(&video_id));

        self.route = AppRoute::Watch(video_id.clone());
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

        self.storage.add_or_update_history(
            video,
            resume_secs.unwrap_or(0.0),
            0.0,
        );

        self.spawn_stream_resolve(video_id.clone(), quality, resume_secs);

        // Charger détails + vidéos similaires en parallèle
        let client = self.http.clone();
        let tx = self.event_tx.clone();
        let vid_details = video_id.clone();
        self.rt.spawn(async move {
            let res = youtube::fetch_video_details(&client, &vid_details)
                .await
                .map_err(|e| e.to_string());
            let _ = tx
                .send(AsyncEvent::VideoDetailsLoaded {
                    video_id: vid_details,
                    result: res,
                })
                .await;
        });

        // Charger segments SponsorBlock en parallèle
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
        self.stream_generation = self.stream_generation.wrapping_add(1);
        let gen = self.stream_generation;
        self.watch.loading_stream = true;
        self.watch.stream_error = None;

        let ytdlp = self.storage.settings.ytdlp_path.clone();
        let cookies = self.storage.settings.cookies_from_browser.clone();
        let tx = self.event_tx.clone();
        self.rt.spawn(async move {
            let res = youtube::resolve_stream(&video_id, quality, &ytdlp, cookies.as_deref())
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

    fn poll_events(&mut self, ctx: &egui::Context) {
        while let Ok(ev) = self.event_rx.try_recv() {
            match ev {
                AsyncEvent::HomeLoaded(res) => {
                    self.home_loading = false;
                    match res {
                        Ok(videos) => {
                            self.home_videos = videos;
                            self.home_error = None;
                        }
                        Err(e) => self.home_error = Some(e),
                    }
                }
                AsyncEvent::SearchLoaded { query, result } => {
                    if matches!(&self.route, AppRoute::Search(q) if q == &query) {
                        self.search_loading = false;
                        match result {
                            Ok(videos) => {
                                self.search_videos = videos;
                                self.search_error = None;
                            }
                            Err(e) => self.search_error = Some(e),
                        }
                    }
                }
                AsyncEvent::ChannelVideosLoaded { channel_id, result } => {
                    if matches!(&self.route, AppRoute::Channel { id, .. } if id == &channel_id) {
                        self.channel_loading = false;
                        match result {
                            Ok(videos) => {
                                self.channel_videos = videos;
                                self.channel_error = None;
                            }
                            Err(e) => self.channel_error = Some(e),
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
            }
            ctx.request_repaint();
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.wants_keyboard_input() {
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
            if i.key_pressed(egui::Key::ArrowLeft) {
                self.player.seek_relative(-5.0);
            }
            if i.key_pressed(egui::Key::ArrowRight) {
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
                    self.route = AppRoute::Home;
                    if self.home_videos.is_empty() && !self.home_loading {
                        self.load_home();
                    }
                }
                UiAction::NavigateSubscriptions => {
                    self.exit_fullscreen_if_needed(ctx);
                    self.route = AppRoute::Subscriptions;
                    if self.subs_feed.is_empty() && !self.storage.subscriptions.is_empty() && !self.subs_loading {
                        self.refresh_subscriptions();
                    }
                }
                UiAction::NavigateHistory => {
                    self.exit_fullscreen_if_needed(ctx);
                    self.route = AppRoute::History;
                }
                UiAction::NavigateSettings => {
                    self.exit_fullscreen_if_needed(ctx);
                    self.route = AppRoute::Settings;
                }
                UiAction::Search(q) => {
                    self.exit_fullscreen_if_needed(ctx);
                    self.run_search(q);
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
                    self.open_channel(id, name);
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
            }
        }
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

        // Actualisation périodique de l'affichage RAM (toutes les 2s)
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

        // Rafraîchissement fluide uniquement quand nécessaire (faible CPU au repos)
        if snapshot.has_media && !snapshot.paused {
            ctx.request_repaint_after(Duration::from_millis(120));
        } else if self.watch.loading_stream || self.home_loading || self.search_loading || self.subs_loading {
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
                // Bannière de notification temporaire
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
                                        RichText::new("Découvrir")
                                            .size(22.0)
                                            .strong()
                                            .color(theme::TEXT_PRIMARY),
                                    );
                                    if ui
                                        .add(
                                            egui::Button::new("🔄")
                                                .fill(theme::BG_CHIP)
                                                .corner_radius(CornerRadius::same(16)),
                                        )
                                        .on_hover_text("Actualiser")
                                        .clicked()
                                    {
                                        self.load_home();
                                    }
                                });
                                ui.add_space(12.0);
                                if self.home_loading {
                                    ui.label(
                                        RichText::new("⏳ Chargement des vidéos...")
                                            .color(theme::TEXT_SECONDARY),
                                    );
                                } else if let Some(err) = &self.home_error {
                                    ui.label(
                                        RichText::new(format!("Erreur de chargement : {err}"))
                                            .color(egui::Color32::from_rgb(255, 110, 110)),
                                    );
                                } else if self.home_videos.is_empty() {
                                    ui.label(
                                        RichText::new("Aucune vidéo à afficher. Essayez une recherche ci-dessus.")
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
                                        RichText::new("⏳ Recherche en cours...")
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
                                    let lbl = if is_sub {
                                        "Abonné ✓"
                                    } else {
                                        "S'abonner"
                                    };
                                    if ui
                                        .add(
                                            egui::Button::new(lbl)
                                                .fill(if is_sub {
                                                    theme::BG_CHIP
                                                } else {
                                                    theme::TEXT_PRIMARY
                                                })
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
                                        RichText::new("⏳ Chargement des vidéos de la chaîne...")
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

        self.handle_actions(ctx, actions);
    }

    fn on_exit(&mut self, gl: Option<&glow::Context>) {
        self.persist_current_history();
        self.storage.save_settings();
        self.player.destroy(gl);
    }
}
