use eframe::egui::{self, Color32, CornerRadius, Frame, Margin, RichText, Stroke, Vec2};
use std::time::{Duration, Instant};

use crate::models::{QualityPreset, SponsorSegment, VideoDetails, VideoItem};
use crate::player::{PlayerSnapshot, VideoPlayer};
use crate::sponsorblock;
use crate::storage::Storage;
use crate::thumbnails::ThumbnailCache;
use crate::ui::video_grid::show_compact_video_row;
use crate::ui::{draw_avatar_image, format_time, theme, UiAction};

pub struct WatchViewState {
    pub current_video: Option<VideoItem>,
    pub details: Option<VideoDetails>,
    pub loading_stream: bool,
    pub stream_error: Option<String>,
    pub current_quality: QualityPreset,
    pub description_expanded: bool,
    pub theater_mode: bool,
    pub is_fullscreen: bool,
    pub sponsor_segments: Vec<SponsorSegment>,
    pub skip_toast: Option<(String, Instant)>,
    pub last_mouse_move: Instant,
    pub last_pointer_pos: Option<egui::Pos2>,
    pub seeking_drag: bool,
    pub seeking_preview_secs: f64,
}

impl Default for WatchViewState {
    fn default() -> Self {
        Self {
            current_video: None,
            details: None,
            loading_stream: false,
            stream_error: None,
            current_quality: QualityPreset::P1080,
            description_expanded: false,
            theater_mode: false,
            is_fullscreen: false,
            sponsor_segments: Vec::new(),
            skip_toast: None,
            last_mouse_move: Instant::now(),
            last_pointer_pos: None,
            seeking_drag: false,
            seeking_preview_secs: 0.0,
        }
    }
}

pub fn show_watch_page(
    ui: &mut egui::Ui,
    watch: &mut WatchViewState,
    player: &mut VideoPlayer,
    snapshot: &PlayerSnapshot,
    thumbnails: &mut ThumbnailCache,
    storage: &mut Storage,
    actions: &mut Vec<UiAction>,
) {
    // Suivre mouvement souris pour auto-hide des contrôles
    if let Some(pos) = ui.input(|i| i.pointer.hover_pos()) {
        if watch.last_pointer_pos != Some(pos) {
            watch.last_pointer_pos = Some(pos);
            watch.last_mouse_move = Instant::now();
        }
    }

    if watch.is_fullscreen {
        let rect = ui.max_rect();
        render_player_surface(ui, rect, watch, player, snapshot, thumbnails, storage, actions);
        return;
    }

    let total_w = ui.available_width();
    let use_side_column = !watch.theater_mode && total_w >= 980.0;

    if use_side_column {
        let side_w = 340.0;
        let main_w = (total_w - side_w - 20.0).max(480.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 20.0;
            ui.allocate_ui_with_layout(
                Vec2::new(main_w, ui.available_height()),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    ui.set_width(main_w);
                    let player_h = (main_w * 9.0 / 16.0).clamp(270.0, 620.0);
                    let (rect, _) =
                        ui.allocate_exact_size(Vec2::new(main_w, player_h), egui::Sense::hover());
                    render_player_surface(
                        ui, rect, watch, player, snapshot, thumbnails, storage, actions,
                    );
                    ui.add_space(12.0);
                    render_video_info(ui, watch, thumbnails, storage, actions);
                },
            );

            ui.allocate_ui_with_layout(
                Vec2::new(side_w, ui.available_height()),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    ui.set_width(side_w);
                    render_related_column(ui, watch, thumbnails, storage, actions);
                },
            );
        });
    } else {
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let w = ui.available_width();
                let max_h = if watch.theater_mode { 620.0 } else { 520.0 };
                let player_h = (w * 9.0 / 16.0).clamp(260.0, max_h);
                let (rect, _) = ui.allocate_exact_size(Vec2::new(w, player_h), egui::Sense::hover());
                render_player_surface(
                    ui, rect, watch, player, snapshot, thumbnails, storage, actions,
                );
                ui.add_space(12.0);
                render_video_info(ui, watch, thumbnails, storage, actions);
                ui.add_space(18.0);
                ui.separator();
                ui.add_space(10.0);
                render_related_column(ui, watch, thumbnails, storage, actions);
            });
    }
}

#[allow(clippy::too_many_arguments)]
fn render_player_surface(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    watch: &mut WatchViewState,
    player: &mut VideoPlayer,
    snapshot: &PlayerSnapshot,
    thumbnails: &mut ThumbnailCache,
    storage: &mut Storage,
    actions: &mut Vec<UiAction>,
) {
    let interact = ui.interact(
        rect,
        ui.id().with("video_surface"),
        egui::Sense::click(),
    );

    // Rendu vidéo libmpv ou mode audio seul / erreur
    if !player.is_available() {
        ui.painter().rect_filled(rect, CornerRadius::same(10), Color32::BLACK);
        let msg = player
            .available_error
            .as_deref()
            .unwrap_or("libmpv-2.dll introuvable.");
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            format!("Lecteur vidéo indisponible\n{msg}"),
            egui::FontId::proportional(14.0),
            theme::TEXT_SECONDARY,
        );
    } else if snapshot.is_audio_only {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(10), theme::BG_SURFACE);
        if let Some(video) = &watch.current_video {
            if let Some(tid) = thumbnails.get_or_load(&video.effective_thumbnail_url()) {
                let art_h = (rect.height() * 0.62).clamp(120.0, 280.0);
                let art_w = art_h * 16.0 / 9.0;
                let art_rect = egui::Rect::from_center_size(
                    egui::pos2(rect.center().x, rect.center().y - 18.0),
                    Vec2::new(art_w, art_h),
                );
                ui.painter().image(
                    tid,
                    art_rect,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
                ui.painter().text(
                    egui::pos2(rect.center().x, art_rect.bottom() + 20.0),
                    egui::Align2::CENTER_CENTER,
                    "Mode Audio seul (économie maximale CPU / bande passante)",
                    egui::FontId::proportional(13.0),
                    theme::TEXT_SECONDARY,
                );
            }
        }
    } else {
        ui.painter().rect_filled(rect, CornerRadius::ZERO, Color32::BLACK);
        player.paint_video(ui, rect);
    }

    // Barre overlay inférieure (calculée avant le test de visibilité / clic)
    let bar_h = 66.0;
    let bar_rect = egui::Rect::from_min_max(
        egui::pos2(rect.left(), rect.bottom() - bar_h),
        rect.right_bottom(),
    );

    let hover_pos = ui.input(|i| i.pointer.hover_pos());
    let pointer_in = hover_pos.map(|p| rect.contains(p)).unwrap_or(false);
    let pointer_in_bar = hover_pos.map(|p| bar_rect.contains(p)).unwrap_or(false);
    let popup_open = ui.memory(|m| m.any_popup_open());
    let show_controls = snapshot.paused
        || !snapshot.has_media
        || watch.loading_stream
        || watch.seeking_drag
        || snapshot.is_audio_only
        || popup_open
        || pointer_in_bar
        || (pointer_in && watch.last_mouse_move.elapsed() < Duration::from_millis(2800));

    // Clic simple play/pause, double-clic plein écran (en ignorant les clics dans la barre de contrôles)
    let click_in_bar = show_controls
        && interact
            .interact_pointer_pos()
            .map(|p| bar_rect.contains(p))
            .unwrap_or(false);
    if !click_in_bar {
        if interact.double_clicked() {
            actions.push(UiAction::ToggleFullscreen);
        } else if interact.clicked() && player.is_available() && snapshot.has_media {
            player.toggle_pause();
        }
    }

    // Indicateur de chargement / erreur flux
    if watch.loading_stream {
        ui.painter().rect_filled(
            rect,
            CornerRadius::ZERO,
            Color32::from_black_alpha(150),
        );
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "⏳ Chargement du flux vidéo via yt-dlp...",
            egui::FontId::proportional(15.0),
            theme::TEXT_PRIMARY,
        );
    } else if let Some(err) = &watch.stream_error {
        let box_rect = egui::Rect::from_center_size(
            rect.center(),
            Vec2::new((rect.width() * 0.8).min(520.0), 110.0),
        );
        ui.painter().rect_filled(
            box_rect,
            CornerRadius::same(10),
            Color32::from_rgba_unmultiplied(24, 24, 24, 235),
        );
        ui.painter().text(
            box_rect.center(),
            egui::Align2::CENTER_CENTER,
            format!("Erreur : {err}"),
            egui::FontId::proportional(13.0),
            Color32::from_rgb(255, 110, 110),
        );
    } else if let Some(err) = &snapshot.last_error {
        let warn_rect = egui::Rect::from_min_size(
            egui::pos2(rect.left() + 12.0, rect.top() + 12.0),
            Vec2::new((rect.width() - 24.0).min(520.0), 32.0),
        );
        ui.painter().rect_filled(
            warn_rect,
            CornerRadius::same(6),
            Color32::from_rgba_unmultiplied(150, 20, 20, 220),
        );
        ui.painter().text(
            warn_rect.center(),
            egui::Align2::CENTER_CENTER,
            err,
            egui::FontId::proportional(12.0),
            Color32::WHITE,
        );
    }

    // Toast SponsorBlock (auto-skip)
    if let Some((label, at)) = &watch.skip_toast {
        if at.elapsed() < Duration::from_secs(6) {
            let toast_rect = egui::Rect::from_min_size(
                egui::pos2(rect.left() + 16.0, rect.bottom() - 108.0),
                Vec2::new(260.0, 38.0),
            );
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(toast_rect), |ui| {
                Frame::NONE
                    .fill(Color32::from_rgba_unmultiplied(20, 20, 20, 230))
                    .stroke(Stroke::new(1.0_f32, theme::GREEN_OK))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("⏭ {label} ignoré"))
                                    .size(12.5)
                                    .color(theme::TEXT_PRIMARY),
                            );
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Annuler").size(12.0).color(theme::TEXT_PRIMARY),
                                    )
                                    .fill(theme::BG_CHIP)
                                    .corner_radius(CornerRadius::same(5)),
                                )
                                .clicked()
                            {
                                actions.push(UiAction::UndoSponsorSkip);
                            }
                        });
                    });
            });
        }
    }

    if !show_controls {
        return;
    }

    ui.painter()
        .rect_filled(bar_rect, CornerRadius::ZERO, Color32::from_black_alpha(190));

    // 1. Barre de progression + SponsorBlock
    let seek_rect = egui::Rect::from_min_max(
        egui::pos2(bar_rect.left() + 14.0, bar_rect.top() + 8.0),
        egui::pos2(bar_rect.right() - 14.0, bar_rect.top() + 24.0),
    );
    let duration = if snapshot.duration_secs > 0.0 {
        snapshot.duration_secs
    } else {
        watch
            .current_video
            .as_ref()
            .and_then(|v| v.duration_secs)
            .unwrap_or(0.0)
    };

    let seek_resp = ui.interact(
        seek_rect,
        ui.id().with("seek_bar"),
        egui::Sense::click_and_drag(),
    );
    let track_h = if seek_resp.hovered() || watch.seeking_drag {
        6.0
    } else {
        4.0
    };
    let track_rect = egui::Rect::from_center_size(
        seek_rect.center(),
        Vec2::new(seek_rect.width(), track_h),
    );

    ui.painter().rect_filled(
        track_rect,
        CornerRadius::same(2),
        Color32::from_white_alpha(75),
    );

    if duration > 0.0 {
        // Cache tampon
        if snapshot.cache_end_secs > 0.0 {
            let cf = (snapshot.cache_end_secs / duration).clamp(0.0, 1.0) as f32;
            let cache_rect = egui::Rect::from_min_max(
                track_rect.min,
                egui::pos2(track_rect.left() + track_rect.width() * cf, track_rect.bottom()),
            );
            ui.painter().rect_filled(
                cache_rect,
                CornerRadius::same(2),
                Color32::from_white_alpha(120),
            );
        }

        // Marqueurs SponsorBlock colorés
        if storage.settings.sponsorblock_enabled {
            for seg in &watch.sponsor_segments {
                let s = (seg.start_secs / duration).clamp(0.0, 1.0) as f32;
                let e = (seg.end_secs / duration).clamp(0.0, 1.0) as f32;
                if e > s {
                    let seg_rect = egui::Rect::from_min_max(
                        egui::pos2(track_rect.left() + track_rect.width() * s, track_rect.top()),
                        egui::pos2(track_rect.left() + track_rect.width() * e, track_rect.bottom()),
                    );
                    ui.painter().rect_filled(
                        seg_rect,
                        CornerRadius::ZERO,
                        sponsorblock::category_color(&seg.category),
                    );
                }
            }
        }

        // Progression courante
        let current_pos = if watch.seeking_drag {
            watch.seeking_preview_secs
        } else {
            snapshot.position_secs
        };
        let pf = (current_pos / duration).clamp(0.0, 1.0) as f32;
        let prog_rect = egui::Rect::from_min_max(
            track_rect.min,
            egui::pos2(track_rect.left() + track_rect.width() * pf, track_rect.bottom()),
        );
        ui.painter()
            .rect_filled(prog_rect, CornerRadius::same(2), theme::YT_RED);

        if seek_resp.hovered() || watch.seeking_drag {
            let knob_x = track_rect.left() + track_rect.width() * pf;
            ui.painter().circle_filled(
                egui::pos2(knob_x, track_rect.center().y),
                7.0,
                theme::YT_RED,
            );
        }

        // Interaction scrub + tooltip temps
        if let Some(pointer) = seek_resp.hover_pos() {
            let ratio = ((pointer.x - track_rect.left()) / track_rect.width()).clamp(0.0, 1.0);
            let hover_secs = ratio as f64 * duration;
            if seek_resp.hovered() {
                let mut tip = format_time(hover_secs);
                if storage.settings.sponsorblock_enabled {
                    if let Some(seg) = watch
                        .sponsor_segments
                        .iter()
                        .find(|s| hover_secs >= s.start_secs && hover_secs <= s.end_secs)
                    {
                        tip = format!("{} • {}", tip, sponsorblock::category_label(&seg.category));
                    }
                }
                seek_resp.clone().on_hover_text(tip);
            }
            if seek_resp.dragged() {
                watch.seeking_drag = true;
                watch.seeking_preview_secs = hover_secs;
            }
            if seek_resp.clicked() {
                player.seek_absolute(hover_secs);
            }
        }
        if seek_resp.drag_stopped() && watch.seeking_drag {
            watch.seeking_drag = false;
            player.seek_absolute(watch.seeking_preview_secs);
        }
    }

    // 2. Boutons de contrôle
    let ctrl_rect = egui::Rect::from_min_max(
        egui::pos2(bar_rect.left() + 12.0, bar_rect.top() + 26.0),
        egui::pos2(bar_rect.right() - 12.0, bar_rect.bottom() - 6.0),
    );

    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(ctrl_rect), |ui| {
        ui.horizontal_centered(|ui| {
            // Play / Pause
            let pp_icon = if snapshot.paused { "▶" } else { "⏸" };
            if ctrl_btn(ui, pp_icon, "Lecture / Pause (Espace)").clicked() {
                player.toggle_pause();
            }

            // Vidéo suivante
            if ctrl_btn(ui, "⏭", "Vidéo suivante").clicked() {
                actions.push(UiAction::PlayNext);
            }

            // Mute + Volume
            let vol_icon = if snapshot.muted || snapshot.volume <= 0.1 {
                "🔇"
            } else if snapshot.volume < 50.0 {
                "🔉"
            } else {
                "🔊"
            };
            if ctrl_btn(ui, vol_icon, "Muet (M)").clicked() {
                player.set_mute(!snapshot.muted);
            }

            let mut vol = if snapshot.muted {
                0.0
            } else {
                snapshot.volume as f32
            };
            ui.spacing_mut().slider_width = 76.0;
            if ui
                .add(egui::Slider::new(&mut vol, 0.0..=100.0).show_value(false))
                .changed()
            {
                player.set_mute(false);
                player.set_volume(vol as f64);
                storage.settings.volume = vol as f64;
                storage.save_settings();
            }

            // Temps
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!(
                    "{} / {}",
                    format_time(snapshot.position_secs),
                    format_time(duration)
                ))
                .size(12.5)
                .color(theme::TEXT_PRIMARY),
            );

            // Contrôles de droite
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // Plein écran
                let fs_icon = if watch.is_fullscreen { "🗗" } else { "⛶" };
                if ctrl_btn(ui, fs_icon, "Plein écran (F)").clicked() {
                    actions.push(UiAction::ToggleFullscreen);
                }

                // Mode théâtre
                if !watch.is_fullscreen
                    && ctrl_btn(ui, "▭", "Mode théâtre (T)").clicked()
                {
                    actions.push(UiAction::ToggleTheater);
                }

                // Qualité
                egui::ComboBox::from_id_salt("watch_quality_combo")
                    .selected_text(
                        RichText::new(watch.current_quality.short_label())
                            .size(12.0)
                            .color(theme::TEXT_PRIMARY),
                    )
                    .width(82.0)
                    .show_ui(ui, |ui| {
                        for preset in QualityPreset::ALL {
                            if ui
                                .selectable_value(&mut watch.current_quality, *preset, preset.label())
                                .clicked()
                            {
                                actions.push(UiAction::ChangeQuality(*preset));
                            }
                        }
                    });

                // Vitesse
                let mut speed = snapshot.speed;
                egui::ComboBox::from_id_salt("watch_speed_combo")
                    .selected_text(
                        RichText::new(format!("{speed:.2}x").replace(".00", ""))
                            .size(12.0)
                            .color(theme::TEXT_PRIMARY),
                    )
                    .width(62.0)
                    .show_ui(ui, |ui| {
                        for sp in [0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0] {
                            let lbl = format!("{sp}x");
                            if ui.selectable_value(&mut speed, sp, lbl).clicked() {
                                player.set_speed(sp);
                            }
                        }
                    });

                // Toggle SponsorBlock
                let sb_color = if storage.settings.sponsorblock_enabled {
                    theme::GREEN_OK
                } else {
                    theme::TEXT_MUTED
                };
                if ui
                    .add(
                        egui::Button::new(RichText::new("SB").size(11.5).strong().color(sb_color))
                            .fill(Color32::TRANSPARENT)
                            .corner_radius(CornerRadius::same(5)),
                    )
                    .on_hover_text("Activer/désactiver SponsorBlock")
                    .clicked()
                {
                    storage.settings.sponsorblock_enabled = !storage.settings.sponsorblock_enabled;
                    storage.save_settings();
                }
            });
        });
    });
}

fn ctrl_btn(ui: &mut egui::Ui, icon: &str, tooltip: &str) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(icon).size(15.0).color(Color32::WHITE))
            .fill(Color32::TRANSPARENT)
            .corner_radius(CornerRadius::same(6))
            .min_size(Vec2::new(28.0, 26.0)),
    )
    .on_hover_text(tooltip)
}

fn render_video_info(
    ui: &mut egui::Ui,
    watch: &mut WatchViewState,
    thumbnails: &mut ThumbnailCache,
    storage: &Storage,
    actions: &mut Vec<UiAction>,
) {
    let Some(video) = watch.current_video.clone() else {
        return;
    };

    let title = watch
        .details
        .as_ref()
        .filter(|d| !d.video.title.is_empty())
        .map(|d| d.video.title.as_str())
        .unwrap_or(&video.title);
    ui.label(
        RichText::new(title)
            .size(19.5)
            .strong()
            .color(theme::TEXT_PRIMARY),
    );
    ui.add_space(6.0);

    let channel_id = watch
        .details
        .as_ref()
        .filter(|d| !d.video.channel_id.is_empty())
        .map(|d| d.video.channel_id.as_str())
        .unwrap_or(&video.channel_id);
    let channel_name = watch
        .details
        .as_ref()
        .filter(|d| !d.video.channel_name.is_empty())
        .map(|d| d.video.channel_name.as_str())
        .unwrap_or(&video.channel_name);
    let channel_avatar = watch
        .details
        .as_ref()
        .filter(|d| !d.video.channel_avatar_url.is_empty())
        .map(|d| d.video.channel_avatar_url.as_str())
        .unwrap_or(&video.channel_avatar_url);
    let is_sub = storage.is_subscribed(channel_id);

    ui.horizontal(|ui| {
        if !channel_name.is_empty() || !channel_avatar.is_empty() {
            let av = draw_avatar_image(ui, channel_name, channel_avatar, 38.0, thumbnails);
            if !channel_id.is_empty()
                && av.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
            {
                actions.push(UiAction::OpenChannel {
                    id: channel_id.to_string(),
                    name: channel_name.to_string(),
                });
            }
            ui.vertical(|ui| {
                let ch_resp = ui.add(
                    egui::Label::new(
                        RichText::new(channel_name)
                            .size(14.5)
                            .strong()
                            .color(theme::TEXT_PRIMARY),
                    )
                    .sense(egui::Sense::click()),
                );
                if !channel_id.is_empty()
                    && ch_resp
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                {
                    actions.push(UiAction::OpenChannel {
                        id: channel_id.to_string(),
                        name: channel_name.to_string(),
                    });
                }
            });
            ui.add_space(10.0);
        }

        if !channel_id.is_empty() {
            let (lbl, bg, fg) = if is_sub {
                ("Abonné ✓", theme::BG_CHIP, theme::TEXT_PRIMARY)
            } else {
                ("S'abonner", theme::TEXT_PRIMARY, theme::BG_ROOT)
            };
            if ui
                .add(
                    egui::Button::new(RichText::new(lbl).color(fg).strong().size(13.0))
                        .fill(bg)
                        .corner_radius(CornerRadius::same(18))
                        .min_size(Vec2::new(104.0, 34.0)),
                )
                .clicked()
            {
                actions.push(UiAction::ToggleSubscribe {
                    channel_id: channel_id.to_string(),
                    channel_name: channel_name.to_string(),
                });
            }
        }

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add(
                    egui::Button::new(
                        RichText::new("Copier lien")
                            .size(12.5)
                            .color(theme::TEXT_PRIMARY),
                    )
                    .fill(theme::BG_CHIP)
                    .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(18)),
                )
                .clicked()
            {
                actions.push(UiAction::CopyUrl(video.watch_url()));
            }
            if let Some(likes) = watch.details.as_ref().and_then(|d| d.like_count.as_deref()) {
                Frame::NONE
                    .fill(theme::BG_CHIP)
                    .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(18))
                    .inner_margin(Margin::symmetric(12, 6))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(format!("👍 {likes}"))
                                .size(12.5)
                                .color(theme::TEXT_PRIMARY),
                        );
                    });
            }
            let audio_lbl = if watch.current_quality.is_audio_only() {
                "Vidéo"
            } else {
                "Audio seul"
            };
            if ui
                .add(
                    egui::Button::new(
                        RichText::new(audio_lbl)
                            .size(12.5)
                            .color(theme::TEXT_PRIMARY),
                    )
                    .fill(theme::BG_CHIP)
                    .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(18)),
                )
                .clicked()
            {
                let next_q = if watch.current_quality.is_audio_only() {
                    storage.settings.default_quality
                } else {
                    QualityPreset::AudioOnly
                };
                watch.current_quality = next_q;
                actions.push(UiAction::ChangeQuality(next_q));
            }
        });
    });

    ui.add_space(10.0);

    // Boîte description pliable
    let views = watch
        .details
        .as_ref()
        .filter(|d| !d.video.views_text.is_empty())
        .map(|d| d.video.views_text.as_str())
        .unwrap_or(&video.views_text);
    let date = watch
        .details
        .as_ref()
        .filter(|d| !d.upload_date.is_empty())
        .map(|d| d.upload_date.as_str())
        .unwrap_or(&video.published_text);
    let desc = watch
        .details
        .as_ref()
        .filter(|d| !d.description.is_empty())
        .map(|d| d.description.as_str())
        .unwrap_or(&video.description);

    Frame::NONE
        .fill(theme::BG_CHIP)
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let mut header = String::new();
            if !views.is_empty() {
                header.push_str(views);
            }
            if !date.is_empty() {
                if !header.is_empty() {
                    header.push_str("  •  ");
                }
                header.push_str(date);
            }
            if !watch.sponsor_segments.is_empty() {
                if !header.is_empty() {
                    header.push_str("  •  ");
                }
                header.push_str(&format!(
                    "SponsorBlock : {} segment(s)",
                    watch.sponsor_segments.len()
                ));
            }
            if !header.is_empty() {
                ui.label(
                    RichText::new(header)
                        .size(13.0)
                        .strong()
                        .color(theme::TEXT_PRIMARY),
                );
                ui.add_space(4.0);
            }

            if !desc.is_empty() {
                let shown = if watch.description_expanded {
                    desc.to_string()
                } else {
                    desc.lines().take(3).collect::<Vec<_>>().join("\n")
                };
                ui.label(
                    RichText::new(shown)
                        .size(13.0)
                        .color(theme::TEXT_PRIMARY),
                );
                if desc.lines().count() > 3 || desc.len() > 220 {
                    let toggle_lbl = if watch.description_expanded {
                        "Afficher moins"
                    } else {
                        "…plus"
                    };
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(toggle_lbl)
                                    .strong()
                                    .size(12.5)
                                    .color(theme::TEXT_PRIMARY),
                            )
                            .fill(Color32::TRANSPARENT),
                        )
                        .clicked()
                    {
                        watch.description_expanded = !watch.description_expanded;
                    }
                }
            }
        });
}

fn render_related_column(
    ui: &mut egui::Ui,
    watch: &WatchViewState,
    thumbnails: &mut ThumbnailCache,
    storage: &Storage,
    actions: &mut Vec<UiAction>,
) {
    ui.label(
        RichText::new("À suivre")
            .size(15.0)
            .strong()
            .color(theme::TEXT_PRIMARY),
    );
    ui.add_space(8.0);

    let related = watch
        .details
        .as_ref()
        .map(|d| d.related.as_slice())
        .unwrap_or(&[]);

    if related.is_empty() {
        ui.label(
            RichText::new("Aucune suggestion chargée.")
                .size(12.5)
                .color(theme::TEXT_MUTED),
        );
        return;
    }

    egui::ScrollArea::vertical()
        .id_salt("related_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for item in related {
                let prog = storage.get_progress_fraction(&item.id);
                show_compact_video_row(ui, item, thumbnails, prog, actions);
                ui.add_space(8.0);
            }
        });
}

/// Mini-lecteur flottant en bas à droite lorsqu'on navigue hors de la page de lecture.
pub fn show_mini_player(
    ctx: &egui::Context,
    watch: &WatchViewState,
    player: &mut VideoPlayer,
    snapshot: &PlayerSnapshot,
    thumbnails: &mut ThumbnailCache,
    actions: &mut Vec<UiAction>,
) {
    let Some(video) = &watch.current_video else {
        return;
    };
    if !snapshot.has_media && !watch.loading_stream {
        return;
    }

    let mini_w = 340.0;
    let video_h = 191.0;

    egui::Area::new(egui::Id::new("rusttube_miniplayer"))
        .anchor(egui::Align2::RIGHT_BOTTOM, Vec2::new(-18.0, -18.0))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            let card = Frame::NONE
                .fill(theme::BG_ELEVATED)
                .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                .corner_radius(CornerRadius::same(12))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 8],
                    blur: 24,
                    spread: 2,
                    color: Color32::from_black_alpha(190),
                })
                .inner_margin(Margin::ZERO);

            card.show(ui, |ui| {
                ui.set_width(mini_w);
                ui.spacing_mut().item_spacing = Vec2::ZERO;

                // Surface vidéo 16:9
                let (vrect, vresp) =
                    ui.allocate_exact_size(Vec2::new(mini_w, video_h), egui::Sense::click());
                if snapshot.is_audio_only || !player.is_available() {
                    if let Some(tid) = thumbnails.get_or_load(&video.effective_thumbnail_url()) {
                        ui.painter().image(
                            tid,
                            vrect,
                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    } else {
                        ui.painter()
                            .rect_filled(vrect, CornerRadius::ZERO, Color32::BLACK);
                    }
                } else {
                    ui.painter()
                        .rect_filled(vrect, CornerRadius::ZERO, Color32::BLACK);
                    player.paint_video(ui, vrect);
                }

                // Barre de progression fine en bas de la miniature vidéo
                let duration = if snapshot.duration_secs > 0.0 {
                    snapshot.duration_secs
                } else {
                    video.duration_secs.unwrap_or(0.0)
                };
                if duration > 0.0 {
                    let frac = (snapshot.position_secs / duration).clamp(0.0, 1.0) as f32;
                    let bg = egui::Rect::from_min_max(
                        egui::pos2(vrect.left(), vrect.bottom() - 3.0),
                        vrect.right_bottom(),
                    );
                    ui.painter()
                        .rect_filled(bg, CornerRadius::ZERO, Color32::from_white_alpha(80));
                    let fg = egui::Rect::from_min_max(
                        bg.min,
                        egui::pos2(bg.left() + bg.width() * frac, bg.bottom()),
                    );
                    ui.painter()
                        .rect_filled(fg, CornerRadius::ZERO, theme::YT_RED);
                }

                if vresp
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text("Agrandir le lecteur")
                    .clicked()
                {
                    actions.push(UiAction::RestoreWatch);
                }

                // Barre de titre & contrôles
                Frame::NONE
                    .fill(theme::BG_ELEVATED)
                    .inner_margin(Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let info_w = mini_w - 118.0;
                            ui.allocate_ui_with_layout(
                                Vec2::new(info_w, 34.0),
                                egui::Layout::top_down(egui::Align::LEFT),
                                |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(crate::ui::truncate_text(&video.title, 30))
                                                .size(12.5)
                                                .strong()
                                                .color(theme::TEXT_PRIMARY),
                                        )
                                        .truncate(),
                                    );
                                    if !video.channel_name.is_empty() {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(crate::ui::truncate_text(
                                                    &video.channel_name,
                                                    28,
                                                ))
                                                .size(11.0)
                                                .color(theme::TEXT_SECONDARY),
                                            )
                                            .truncate(),
                                        );
                                    }
                                },
                            );

                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ctrl_btn(ui, "✕", "Fermer le mini-lecteur").clicked() {
                                        actions.push(UiAction::CloseMiniPlayer);
                                    }
                                    if ctrl_btn(ui, "⤢", "Revenir au grand lecteur").clicked() {
                                        actions.push(UiAction::RestoreWatch);
                                    }
                                    let pp = if snapshot.paused { "▶" } else { "⏸" };
                                    if ctrl_btn(ui, pp, "Lecture / Pause").clicked() {
                                        player.toggle_pause();
                                    }
                                },
                            );
                        });
                    });
            });
        });
}
