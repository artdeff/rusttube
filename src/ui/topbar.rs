use eframe::egui::{self, CornerRadius, Frame, Margin, RichText, Stroke, Vec2};

use crate::ui::{draw_yt_logo, process_ram_mb, theme, UiAction};

pub fn show_topbar(
    ctx: &egui::Context,
    search_query: &mut String,
    sidebar_open: &mut bool,
    focus_search_requested: &mut bool,
    ram_mb_cached: f64,
    actions: &mut Vec<UiAction>,
) {
    let frame = Frame::NONE
        .fill(theme::BG_ROOT)
        .inner_margin(Margin::symmetric(12, 8))
        .stroke(Stroke::new(1.0_f32, theme::BG_SURFACE));

    egui::TopBottomPanel::top("rusttube_topbar")
        .exact_height(56.0)
        .frame(frame)
        .show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                // Menu hamburger
                let menu_btn = egui::Button::new(
                    RichText::new("☰").size(18.0).color(theme::TEXT_PRIMARY),
                )
                .fill(egui::Color32::TRANSPARENT)
                .corner_radius(CornerRadius::same(20))
                .min_size(Vec2::splat(36.0));
                if ui.add(menu_btn).on_hover_text("Afficher/masquer le menu").clicked() {
                    *sidebar_open = !*sidebar_open;
                }

                ui.add_space(6.0);

                // Logo RustTube
                let (logo_rect, logo_resp) =
                    ui.allocate_exact_size(Vec2::new(124.0, 32.0), egui::Sense::click());
                draw_yt_logo(ui, logo_rect);
                ui.painter().text(
                    egui::pos2(logo_rect.left() + 34.0, logo_rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    "RustTube",
                    egui::FontId::proportional(19.0),
                    theme::TEXT_PRIMARY,
                );
                if logo_resp
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    actions.push(UiAction::NavigateHome);
                }

                // Barre de recherche centrée
                let avail = ui.available_width();
                let right_reserved = 165.0;
                let search_width = (avail - right_reserved).clamp(180.0, 560.0);
                let side_pad = ((avail - right_reserved - search_width) * 0.5).max(8.0);
                ui.add_space(side_pad);

                let search_frame = Frame::NONE
                    .fill(theme::BG_ROOT)
                    .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(20))
                    .inner_margin(Margin::symmetric(12, 4));

                let mut trigger_search = false;
                search_frame.show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let edit = egui::TextEdit::singleline(search_query)
                            .hint_text("Rechercher sur YouTube... (/)")
                            .desired_width((search_width - 66.0).max(80.0))
                            .frame(false)
                            .font(egui::FontId::proportional(14.5));
                        let resp = ui.add(edit);

                        if *focus_search_requested {
                            resp.request_focus();
                            *focus_search_requested = false;
                        }

                        if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            trigger_search = true;
                        }

                        if !search_query.is_empty()
                            && ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("✕").size(12.0).color(theme::TEXT_SECONDARY),
                                    )
                                    .fill(egui::Color32::TRANSPARENT),
                                )
                                .clicked()
                        {
                            search_query.clear();
                        }

                        let btn = egui::Button::new(
                            RichText::new("🔍").size(14.0).color(theme::TEXT_PRIMARY),
                        )
                        .fill(theme::BG_CHIP)
                        .corner_radius(CornerRadius::same(16))
                        .min_size(Vec2::new(36.0, 26.0));
                        if ui.add(btn).on_hover_text("Rechercher").clicked() {
                            trigger_search = true;
                        }
                    });
                });

                if trigger_search && !search_query.trim().is_empty() {
                    actions.push(UiAction::Search(search_query.trim().to_string()));
                }

                // Droite : badge RAM + bouton Paramètres
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let gear_btn = egui::Button::new(
                        RichText::new("⚙").size(17.0).color(theme::TEXT_PRIMARY),
                    )
                    .fill(egui::Color32::TRANSPARENT)
                    .corner_radius(CornerRadius::same(18))
                    .min_size(Vec2::splat(34.0));
                    if ui.add(gear_btn).on_hover_text("Paramètres").clicked() {
                        actions.push(UiAction::NavigateSettings);
                    }

                    let ram_val = if ram_mb_cached > 0.0 {
                        ram_mb_cached
                    } else {
                        process_ram_mb().unwrap_or(0.0)
                    };
                    if ram_val > 0.0 {
                        let color = if ram_val < 180.0 {
                            theme::GREEN_OK
                        } else if ram_val < 350.0 {
                            egui::Color32::from_rgb(245, 190, 50)
                        } else {
                            theme::TEXT_SECONDARY
                        };
                        Frame::NONE
                            .fill(theme::BG_SURFACE)
                            .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(Margin::symmetric(8, 4))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(format!("RAM {:.0} Mo", ram_val))
                                        .size(11.5)
                                        .color(color),
                                );
                            })
                            .response
                            .on_hover_text("Mémoire vive consommée par RustTube");
                    }
                });
            });
        });
}
