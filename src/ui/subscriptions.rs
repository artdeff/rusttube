use eframe::egui::{self, CornerRadius, Frame, Margin, RichText, Vec2};

use crate::models::VideoItem;
use crate::storage::Storage;
use crate::thumbnails::ThumbnailCache;
use crate::ui::video_grid::show_video_grid;
use crate::ui::{draw_pill_button, theme, UiAction};

#[allow(clippy::too_many_arguments)]
pub fn show_subscriptions_page(
    ui: &mut egui::Ui,
    channel_input: &mut String,
    filter_channel_id: &mut Option<String>,
    feed: &[VideoItem],
    loading: bool,
    thumbnails: &mut ThumbnailCache,
    storage: &Storage,
    actions: &mut Vec<UiAction>,
) {
    ui.horizontal(|ui| {
        ui.heading(
            RichText::new("Abonnements")
                .size(22.0)
                .strong()
                .color(theme::TEXT_PRIMARY),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add(
                    egui::Button::new("🔄 Actualiser")
                        .fill(theme::BG_CHIP)
                        .corner_radius(CornerRadius::same(16)),
                )
                .clicked()
            {
                actions.push(UiAction::RefreshSubscriptions);
            }
            if ui
                .add(
                    egui::Button::new("⬇ Exporter OPML")
                        .fill(theme::BG_CHIP)
                        .corner_radius(CornerRadius::same(16)),
                )
                .clicked()
            {
                actions.push(UiAction::ExportSubscriptionsOpml);
            }
            if ui
                .add(
                    egui::Button::new("⬇ Exporter JSON")
                        .fill(theme::BG_CHIP)
                        .corner_radius(CornerRadius::same(16)),
                )
                .clicked()
            {
                actions.push(UiAction::ExportSubscriptionsJson);
            }
            if ui
                .add(
                    egui::Button::new("⬆ Importer (CSV/OPML/JSON)")
                        .fill(theme::BG_CHIP)
                        .corner_radius(CornerRadius::same(16)),
                )
                .clicked()
            {
                actions.push(UiAction::ImportSubscriptions);
            }
        });
    });

    ui.add_space(10.0);

    // Ajout manuel d'une chaîne
    Frame::NONE
        .fill(theme::BG_SURFACE)
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let edit = egui::TextEdit::singleline(channel_input)
                    .hint_text("Ajouter une chaîne (@handle, URL YouTube ou identifiant UC...)")
                    .desired_width((ui.available_width() - 130.0).max(200.0));
                let resp = ui.add(edit);
                let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if (enter
                    || ui
                        .add(
                            egui::Button::new(
                                RichText::new("+ S'abonner")
                                    .color(theme::BG_ROOT)
                                    .strong(),
                            )
                            .fill(theme::TEXT_PRIMARY)
                            .corner_radius(CornerRadius::same(16))
                            .min_size(Vec2::new(110.0, 30.0)),
                        )
                        .clicked())
                    && !channel_input.trim().is_empty()
                {
                    let val = channel_input.trim().to_string();
                    channel_input.clear();
                    actions.push(UiAction::AddChannelByInput(val));
                }
            });
        });

    ui.add_space(10.0);

    // Filtres par chaîne
    if !storage.subscriptions.is_empty() {
        egui::ScrollArea::horizontal()
            .id_salt("sub_filter_bar")
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if draw_pill_button(ui, "Toutes les chaînes", filter_channel_id.is_none()).clicked()
                    {
                        *filter_channel_id = None;
                    }
                    for sub in &storage.subscriptions {
                        let active = filter_channel_id.as_deref() == Some(&sub.channel_id);
                        if draw_pill_button(ui, &sub.channel_name, active).clicked() {
                            *filter_channel_id = Some(sub.channel_id.clone());
                        }
                    }
                });
            });
        ui.add_space(10.0);
    }

    if loading {
        ui.label(
            RichText::new("⏳ Chargement des flux RSS YouTube...")
                .size(14.0)
                .color(theme::TEXT_SECONDARY),
        );
        ui.add_space(8.0);
    }

    if storage.subscriptions.is_empty() {
        Frame::NONE
            .fill(theme::BG_SURFACE)
            .corner_radius(CornerRadius::same(12))
            .inner_margin(Margin::same(24))
            .show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new("Aucun abonnement local pour l'instant")
                            .size(16.0)
                            .strong()
                            .color(theme::TEXT_PRIMARY),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new("Ajoutez une chaîne ci-dessus ou importez vos abonnements depuis YouTube Takeout (CSV), FreeTube / NewPipe (JSON) ou OPML.\nAucun compte Google requis : tout fonctionne via les flux RSS officiels de YouTube.")
                            .size(13.0)
                            .color(theme::TEXT_SECONDARY),
                    );
                });
            });
        return;
    }

    let filtered: Vec<VideoItem> = match filter_channel_id {
        Some(cid) => feed
            .iter()
            .filter(|v| &v.channel_id == cid)
            .cloned()
            .collect(),
        None => feed.to_vec(),
    };

    if filtered.is_empty() && !loading {
        ui.label(
            RichText::new("Aucune vidéo trouvée dans le flux RSS. Cliquez sur Actualiser.")
                .size(13.5)
                .color(theme::TEXT_SECONDARY),
        );
    } else {
        show_video_grid(ui, &filtered, thumbnails, storage, actions);
    }
}
