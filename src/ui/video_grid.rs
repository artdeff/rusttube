use eframe::egui::{self, CornerRadius, Frame, RichText, Stroke, Vec2};

use crate::models::VideoItem;
use crate::storage::Storage;
use crate::thumbnails::ThumbnailCache;
use crate::ui::{draw_avatar_image, theme, truncate_text, UiAction};

pub fn show_video_grid(
    ui: &mut egui::Ui,
    videos: &[VideoItem],
    thumbnails: &mut ThumbnailCache,
    storage: &Storage,
    actions: &mut Vec<UiAction>,
) {
    let avail_w = ui.available_width();
    let min_card_w = 260.0;
    let gap = 16.0;
    let cols = ((avail_w + gap) / (min_card_w + gap)).floor().clamp(1.0, 5.0) as usize;
    let card_w = ((avail_w - gap * (cols.saturating_sub(1) as f32)) / cols as f32).max(200.0);

    for row in videos.chunks(cols) {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for video in row {
                let progress = storage.get_progress_fraction(&video.id);
                let is_sub = storage.is_subscribed(&video.channel_id);
                show_video_card(ui, video, card_w, thumbnails, progress, is_sub, actions);
            }
        });
        ui.add_space(18.0);
    }
}

pub fn show_video_card(
    ui: &mut egui::Ui,
    video: &VideoItem,
    width: f32,
    thumbnails: &mut ThumbnailCache,
    progress: Option<f32>,
    is_subscribed: bool,
    actions: &mut Vec<UiAction>,
) {
    let thumb_h = (width * 9.0 / 16.0).round();

    ui.allocate_ui_with_layout(
        Vec2::new(width, thumb_h + 88.0),
        egui::Layout::top_down(egui::Align::LEFT),
        |ui| {
            ui.set_width(width);
            let (thumb_rect, thumb_resp) =
                ui.allocate_exact_size(Vec2::new(width, thumb_h), egui::Sense::click());
            let is_visible = ui.clip_rect().expand(350.0).intersects(thumb_rect);

            let tex_id = if is_visible {
                thumbnails.get_or_load(&video.effective_thumbnail_url())
            } else {
                None
            };
            if let Some(tid) = tex_id {
                ui.painter().image(
                    tid,
                    thumb_rect,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    egui::Color32::WHITE,
                );
            } else {
                ui.painter()
                    .rect_filled(thumb_rect, CornerRadius::same(10), theme::BG_ELEVATED);
                ui.painter().text(
                    thumb_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "▶",
                    egui::FontId::proportional(24.0),
                    theme::TEXT_MUTED,
                );
            }

            if thumb_resp.hovered() {
                ui.painter().rect_stroke(
                    thumb_rect,
                    CornerRadius::same(10),
                    Stroke::new(1.5_f32, theme::TEXT_SECONDARY),
                    egui::StrokeKind::Inside,
                );
            }

            // Badge durée
            if !video.duration_text.is_empty() {
                let text_galley = ui.painter().layout_no_wrap(
                    video.duration_text.clone(),
                    egui::FontId::proportional(11.5),
                    egui::Color32::WHITE,
                );
                let pad = Vec2::new(6.0, 2.0);
                let badge_size = text_galley.size() + pad * 2.0;
                let badge_rect = egui::Rect::from_min_size(
                    egui::pos2(
                        thumb_rect.right() - badge_size.x - 6.0,
                        thumb_rect.bottom() - badge_size.y - 6.0 - if progress.is_some() { 3.0 } else { 0.0 },
                    ),
                    badge_size,
                );
                ui.painter().rect_filled(
                    badge_rect,
                    CornerRadius::same(4),
                    egui::Color32::from_black_alpha(210),
                );
                ui.painter().galley(
                    badge_rect.min + pad,
                    text_galley,
                    egui::Color32::WHITE,
                );
            }

            // Barre rouge de reprise (historique)
            if let Some(frac) = progress {
                let bar_bg = egui::Rect::from_min_max(
                    egui::pos2(thumb_rect.left(), thumb_rect.bottom() - 4.0),
                    thumb_rect.right_bottom(),
                );
                ui.painter()
                    .rect_filled(bar_bg, CornerRadius::ZERO, egui::Color32::from_black_alpha(160));
                let bar_fg = egui::Rect::from_min_max(
                    bar_bg.min,
                    egui::pos2(bar_bg.left() + bar_bg.width() * frac, bar_bg.bottom()),
                );
                ui.painter().rect_filled(bar_fg, CornerRadius::ZERO, theme::YT_RED);
            }

            let thumb_resp = thumb_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            let open_clicked = thumb_resp.clicked();

            thumb_resp.context_menu(|ui| {
                if ui.button("▶ Lire la vidéo").clicked() {
                    actions.push(UiAction::OpenVideo {
                        video: video.clone(),
                        audio_only: false,
                    });
                    ui.close_menu();
                }
                if ui.button("🎧 Écouter en audio seul").clicked() {
                    actions.push(UiAction::OpenVideo {
                        video: video.clone(),
                        audio_only: true,
                    });
                    ui.close_menu();
                }
                if !video.channel_id.is_empty() {
                    let sub_lbl = if is_subscribed {
                        "Se désabonner"
                    } else {
                        "S'abonner à la chaîne"
                    };
                    if ui.button(sub_lbl).clicked() {
                        actions.push(UiAction::ToggleSubscribe {
                            channel_id: video.channel_id.clone(),
                            channel_name: video.channel_name.clone(),
                        });
                        ui.close_menu();
                    }
                }
                if ui.button("📋 Copier le lien YouTube").clicked() {
                    actions.push(UiAction::CopyUrl(video.watch_url()));
                    ui.close_menu();
                }
            });

            ui.add_space(6.0);
            let mut open_from_title = false;
            ui.horizontal_top(|ui| {
                if !video.channel_name.is_empty() || !video.channel_avatar_url.is_empty() {
                    let avatar_url = if is_visible {
                        video.channel_avatar_url.as_str()
                    } else {
                        ""
                    };
                    let av = draw_avatar_image(
                        ui,
                        &video.channel_name,
                        avatar_url,
                        32.0,
                        thumbnails,
                    );
                    if !video.channel_id.is_empty()
                        && av.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
                    {
                        actions.push(UiAction::OpenChannel {
                            id: video.channel_id.clone(),
                            name: video.channel_name.clone(),
                        });
                    }
                }
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let title_resp = ui.add(
                        egui::Label::new(
                            RichText::new(truncate_text(&video.title, 62))
                                .size(13.8)
                                .strong()
                                .color(theme::TEXT_PRIMARY),
                        )
                        .wrap()
                        .sense(egui::Sense::click()),
                    );
                    if title_resp
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(&video.title)
                        .clicked()
                    {
                        open_from_title = true;
                    }

                    if !video.channel_name.is_empty() {
                        let ch_resp = ui.add(
                            egui::Label::new(
                                RichText::new(&video.channel_name)
                                    .size(12.2)
                                    .color(theme::TEXT_SECONDARY),
                            )
                            .sense(egui::Sense::click()),
                        );
                        if !video.channel_id.is_empty()
                            && ch_resp
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                        {
                            actions.push(UiAction::OpenChannel {
                                id: video.channel_id.clone(),
                                name: video.channel_name.clone(),
                            });
                        }
                    }

                    let meta = match (video.views_text.is_empty(), video.published_text.is_empty()) {
                        (false, false) => format!("{} • {}", video.views_text, video.published_text),
                        (false, true) => video.views_text.clone(),
                        (true, false) => video.published_text.clone(),
                        (true, true) => String::new(),
                    };
                    if !meta.is_empty() {
                        ui.label(RichText::new(meta).size(11.8).color(theme::TEXT_SECONDARY));
                    }
                });
            });

            if open_clicked || open_from_title {
                actions.push(UiAction::OpenVideo {
                    video: video.clone(),
                    audio_only: false,
                });
            }
        },
    );
}

pub fn show_compact_video_row(
    ui: &mut egui::Ui,
    video: &VideoItem,
    thumbnails: &mut ThumbnailCache,
    progress: Option<f32>,
    actions: &mut Vec<UiAction>,
) {
    let thumb_w = 152.0;
    let thumb_h = 86.0;

    Frame::NONE
        .fill(egui::Color32::TRANSPARENT)
        .show(ui, |ui| {
            let row_resp = ui.horizontal_top(|ui| {
                let (rect, resp) =
                    ui.allocate_exact_size(Vec2::new(thumb_w, thumb_h), egui::Sense::click());
                let is_visible = ui.clip_rect().expand(350.0).intersects(rect);
                let tex_id = if is_visible {
                    thumbnails.get_or_load(&video.effective_thumbnail_url())
                } else {
                    None
                };
                if let Some(tid) = tex_id {
                    ui.painter().image(
                        tid,
                        rect,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        egui::Color32::WHITE,
                    );
                } else {
                    ui.painter()
                        .rect_filled(rect, CornerRadius::same(8), theme::BG_ELEVATED);
                }
                if !video.duration_text.is_empty() {
                    let g = ui.painter().layout_no_wrap(
                        video.duration_text.clone(),
                        egui::FontId::proportional(10.5),
                        egui::Color32::WHITE,
                    );
                    let pad = Vec2::new(5.0, 1.5);
                    let br = egui::Rect::from_min_size(
                        egui::pos2(rect.right() - g.size().x - pad.x * 2.0 - 4.0, rect.bottom() - g.size().y - pad.y * 2.0 - 4.0),
                        g.size() + pad * 2.0,
                    );
                    ui.painter().rect_filled(br, CornerRadius::same(3), egui::Color32::from_black_alpha(210));
                    ui.painter().galley(br.min + pad, g, egui::Color32::WHITE);
                }
                if let Some(frac) = progress {
                    let bg = egui::Rect::from_min_max(
                        egui::pos2(rect.left(), rect.bottom() - 3.0),
                        rect.right_bottom(),
                    );
                    ui.painter().rect_filled(bg, CornerRadius::ZERO, egui::Color32::from_black_alpha(160));
                    let fg = egui::Rect::from_min_max(
                        bg.min,
                        egui::pos2(bg.left() + bg.width() * frac, bg.bottom()),
                    );
                    ui.painter().rect_filled(fg, CornerRadius::ZERO, theme::YT_RED);
                }

                let mut title_clicked = false;
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    let t_resp = ui.add(
                        egui::Label::new(
                            RichText::new(truncate_text(&video.title, 54))
                                .size(12.8)
                                .strong()
                                .color(theme::TEXT_PRIMARY),
                        )
                        .wrap()
                        .sense(egui::Sense::click()),
                    );
                    if t_resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        title_clicked = true;
                    }
                    if !video.channel_name.is_empty() {
                        ui.label(
                            RichText::new(&video.channel_name)
                                .size(11.5)
                                .color(theme::TEXT_SECONDARY),
                        );
                    }
                    if !video.views_text.is_empty() {
                        ui.label(
                            RichText::new(&video.views_text)
                                .size(11.2)
                                .color(theme::TEXT_MUTED),
                        );
                    }
                });

                resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() || title_clicked
            });

            if row_resp.inner {
                actions.push(UiAction::OpenVideo {
                    video: video.clone(),
                    audio_only: false,
                });
            }
        });
}
