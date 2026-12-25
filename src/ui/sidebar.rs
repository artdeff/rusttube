use eframe::egui::{self, CornerRadius, Frame, Margin, RichText, Stroke, Vec2};

use crate::models::{AppRoute, Subscription};
use crate::ui::{draw_avatar, theme, truncate_text, UiAction};

pub fn show_sidebar(
    ctx: &egui::Context,
    current_route: &AppRoute,
    subscriptions: &[Subscription],
    actions: &mut Vec<UiAction>,
) {
    let frame = Frame::NONE
        .fill(theme::BG_ROOT)
        .inner_margin(Margin::symmetric(8, 8))
        .stroke(Stroke::new(1.0_f32, theme::BG_SURFACE));

    egui::SidePanel::left("rusttube_sidebar")
        .resizable(false)
        .exact_width(220.0)
        .frame(frame)
        .show(ctx, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if nav_item(ui, "🏠", "Accueil", matches!(current_route, AppRoute::Home)) {
                        actions.push(UiAction::NavigateHome);
                    }
                    if nav_item(
                        ui,
                        "📺",
                        "Abonnements",
                        matches!(current_route, AppRoute::Subscriptions),
                    ) {
                        actions.push(UiAction::NavigateSubscriptions);
                    }
                    if nav_item(
                        ui,
                        "🕒",
                        "Historique",
                        matches!(current_route, AppRoute::History),
                    ) {
                        actions.push(UiAction::NavigateHistory);
                    }

                    ui.add_space(6.0);
                    ui.separator();
                    ui.add_space(6.0);

                    ui.horizontal(|ui| {
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(format!("ABONNEMENTS ({})", subscriptions.len()))
                                .size(11.0)
                                .color(theme::TEXT_SECONDARY)
                                .strong(),
                        );
                    });
                    ui.add_space(4.0);

                    if subscriptions.is_empty() {
                        ui.horizontal(|ui| {
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new("Aucune chaîne suivie.\nAjoutez-en dans Abonnements.")
                                    .size(12.0)
                                    .color(theme::TEXT_MUTED),
                            );
                        });
                    } else {
                        for sub in subscriptions {
                            let active = matches!(
                                current_route,
                                AppRoute::Channel { id, .. } if id == &sub.channel_id
                            );
                            if channel_item(ui, &sub.channel_name, active) {
                                actions.push(UiAction::OpenChannel {
                                    id: sub.channel_id.clone(),
                                    name: sub.channel_name.clone(),
                                });
                            }
                        }
                    }

                    ui.add_space(8.0);
                    ui.separator();
                    ui.add_space(6.0);

                    if nav_item(
                        ui,
                        "⚙",
                        "Paramètres",
                        matches!(current_route, AppRoute::Settings),
                    ) {
                        actions.push(UiAction::NavigateSettings);
                    }
                });
        });
}

fn nav_item(ui: &mut egui::Ui, icon: &str, label: &str, active: bool) -> bool {
    let desired = Vec2::new(ui.available_width(), 38.0);
    let (rect, resp) = ui.allocate_exact_size(desired, egui::Sense::click());
    let bg = if active {
        theme::BG_CHIP
    } else if resp.hovered() {
        theme::BG_ELEVATED
    } else {
        egui::Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, CornerRadius::same(10), bg);
    if active {
        let bar = egui::Rect::from_min_size(
            egui::pos2(rect.left() + 2.0, rect.top() + 9.0),
            Vec2::new(3.0, rect.height() - 18.0),
        );
        ui.painter().rect_filled(bar, CornerRadius::same(2), theme::YT_RED);
    }
    ui.painter().text(
        egui::pos2(rect.left() + 14.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        icon,
        egui::FontId::proportional(15.0),
        theme::TEXT_PRIMARY,
    );
    ui.painter().text(
        egui::pos2(rect.left() + 44.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(14.0),
        if active {
            theme::TEXT_PRIMARY
        } else {
            theme::TEXT_PRIMARY
        },
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

fn channel_item(ui: &mut egui::Ui, name: &str, active: bool) -> bool {
    let desired = Vec2::new(ui.available_width(), 34.0);
    let (rect, resp) = ui.allocate_exact_size(desired, egui::Sense::click());
    let bg = if active {
        theme::BG_CHIP
    } else if resp.hovered() {
        theme::BG_ELEVATED
    } else {
        egui::Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, CornerRadius::same(10), bg);

    let avatar_rect = egui::Rect::from_center_size(
        egui::pos2(rect.left() + 22.0, rect.center().y),
        Vec2::splat(22.0),
    );
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(avatar_rect), |ui| {
        draw_avatar(ui, name, 22.0);
    });

    ui.painter().text(
        egui::pos2(rect.left() + 42.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        truncate_text(name, 20),
        egui::FontId::proportional(13.0),
        theme::TEXT_PRIMARY,
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}
