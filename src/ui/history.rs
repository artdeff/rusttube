use eframe::egui::{self, CornerRadius, Frame, Margin, RichText, Vec2};

use crate::storage::Storage;
use crate::thumbnails::ThumbnailCache;
use crate::ui::{format_time, theme, truncate_text, UiAction};

pub fn show_history_page(
    ui: &mut egui::Ui,
    filter: &mut String,
    thumbnails: &mut ThumbnailCache,
    storage: &Storage,
    actions: &mut Vec<UiAction>,
) {
    ui.horizontal(|ui| {
        ui.heading(
            RichText::new("Historique")
                .size(22.0)
                .strong()
                .color(theme::TEXT_PRIMARY),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if !storage.history.is_empty()
                && ui
                    .add(
                        egui::Button::new("🗑 Tout effacer")
                            .fill(theme::BG_CHIP)
                            .corner_radius(CornerRadius::same(16)),
                    )
                    .clicked()
            {
                actions.push(UiAction::ClearHistory);
            }
            ui.add(
                egui::TextEdit::singleline(filter)
                    .hint_text("Filtrer l'historique...")
                    .desired_width(240.0),
            );
        });
    });
    ui.add_space(12.0);

    let f_lower = filter.trim().to_lowercase();
    let entries: Vec<_> = storage
        .history
        .iter()
        .filter(|e| {
            f_lower.is_empty()
                || e.video.title.to_lowercase().contains(&f_lower)
                || e.video.channel_name.to_lowercase().contains(&f_lower)
        })
        .collect();

    if entries.is_empty() {
        Frame::NONE
            .fill(theme::BG_SURFACE)
            .corner_radius(CornerRadius::same(12))
            .inner_margin(Margin::same(24))
            .show(ui, |ui| {
                ui.label(
                    RichText::new("Votre historique local est vide.")
                        .size(14.0)
                        .color(theme::TEXT_SECONDARY),
                );
            });
        return;
    }

    for entry in entries {
        Frame::NONE
            .fill(theme::BG_SURFACE)
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::same(10))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (rect, resp) =
                        ui.allocate_exact_size(Vec2::new(176.0, 99.0), egui::Sense::click());
                    if let Some(tid) = thumbnails.get_or_load(&entry.video.effective_thumbnail_url()) {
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
                    let frac = entry.progress_fraction();
                    if frac > 0.02 {
                        let bg = egui::Rect::from_min_max(
                            egui::pos2(rect.left(), rect.bottom() - 4.0),
                            rect.right_bottom(),
                        );
                        ui.painter().rect_filled(
                            bg,
                            CornerRadius::ZERO,
                            egui::Color32::from_black_alpha(170),
                        );
                        let fg = egui::Rect::from_min_max(
                            bg.min,
                            egui::pos2(bg.left() + bg.width() * frac, bg.bottom()),
                        );
                        ui.painter()
                            .rect_filled(fg, CornerRadius::ZERO, theme::YT_RED);
                    }

                    let thumb_clicked = resp
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked();

                    let mut title_clicked = false;
                    ui.vertical(|ui| {
                        let t_resp = ui.add(
                            egui::Label::new(
                                RichText::new(truncate_text(&entry.video.title, 90))
                                    .size(15.0)
                                    .strong()
                                    .color(theme::TEXT_PRIMARY),
                            )
                            .sense(egui::Sense::click()),
                        );
                        if t_resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            title_clicked = true;
                        }
                        if !entry.video.channel_name.is_empty() {
                            ui.label(
                                RichText::new(&entry.video.channel_name)
                                    .size(12.5)
                                    .color(theme::TEXT_SECONDARY),
                            );
                        }
                        let info = format!(
                            "Vu le {}  •  Position {} / {}",
                            entry.watched_at.format("%d/%m/%Y %H:%M"),
                            format_time(entry.position_secs),
                            format_time(entry.duration_secs)
                        );
                        ui.label(RichText::new(info).size(12.0).color(theme::TEXT_MUTED));
                    });

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new("✕")
                                    .fill(theme::BG_CHIP)
                                    .corner_radius(CornerRadius::same(16)),
                            )
                            .on_hover_text("Retirer de l'historique")
                            .clicked()
                        {
                            actions.push(UiAction::RemoveHistory(entry.video.id.clone()));
                        }
                        if ui
                            .add(
                                egui::Button::new("▶ Reprendre")
                                    .fill(theme::BG_CHIP)
                                    .corner_radius(CornerRadius::same(16)),
                            )
                            .clicked()
                        {
                            actions.push(UiAction::OpenVideo {
                                video: entry.video.clone(),
                                audio_only: false,
                            });
                        }
                    });

                    if thumb_clicked || title_clicked {
                        actions.push(UiAction::OpenVideo {
                            video: entry.video.clone(),
                            audio_only: false,
                        });
                    }
                });
            });
        ui.add_space(8.0);
    }
}
