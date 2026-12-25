use eframe::egui::{self, CornerRadius, Frame, Margin, RichText};

use crate::models::{QualityPreset, ALL_SPONSORBLOCK_CATEGORIES};
use crate::player::VideoPlayer;
use crate::storage::Storage;
use crate::ui::{process_ram_mb, theme, UiAction};

pub fn show_settings_page(
    ui: &mut egui::Ui,
    storage: &mut Storage,
    player: &VideoPlayer,
    ytdlp_status: &str,
    actions: &mut Vec<UiAction>,
) {
    ui.heading(
        RichText::new("Paramètres")
            .size(22.0)
            .strong()
            .color(theme::TEXT_PRIMARY),
    );
    ui.add_space(12.0);

    let mut changed = false;

    // Lecture vidéo
    section_card(ui, "Lecture vidéo", |ui| {
        ui.horizontal(|ui| {
            ui.label("Qualité par défaut :");
            egui::ComboBox::from_id_salt("settings_quality")
                .selected_text(storage.settings.default_quality.label())
                .show_ui(ui, |ui| {
                    for preset in QualityPreset::ALL {
                        if ui
                            .selectable_value(
                                &mut storage.settings.default_quality,
                                *preset,
                                preset.label(),
                            )
                            .clicked()
                        {
                            changed = true;
                        }
                    }
                });
        });

        if ui
            .checkbox(
                &mut storage.settings.hwdec_enabled,
                "Activer le décodage matériel GPU (hwdec=auto-safe — recommandé pour économiser le CPU)",
            )
            .changed()
        {
            player.set_hwdec(storage.settings.hwdec_enabled);
            changed = true;
        }

        if ui
            .checkbox(
                &mut storage.settings.autoplay_next,
                "Lire automatiquement la vidéo suivante",
            )
            .changed()
        {
            changed = true;
        }
    });

    ui.add_space(12.0);

    // SponsorBlock
    section_card(ui, "SponsorBlock", |ui| {
        if ui
            .checkbox(
                &mut storage.settings.sponsorblock_enabled,
                "Sauter automatiquement les segments SponsorBlock",
            )
            .changed()
        {
            changed = true;
        }

        ui.add_space(4.0);
        ui.label(
            RichText::new("Catégories à sauter :")
                .size(12.5)
                .color(theme::TEXT_SECONDARY),
        );
        ui.horizontal_wrapped(|ui| {
            for (cat_id, label) in ALL_SPONSORBLOCK_CATEGORIES {
                let mut enabled = storage
                    .settings
                    .sponsorblock_categories
                    .iter()
                    .any(|c| c == cat_id);
                if ui.checkbox(&mut enabled, *label).changed() {
                    if enabled {
                        if !storage
                            .settings
                            .sponsorblock_categories
                            .iter()
                            .any(|c| c == cat_id)
                        {
                            storage
                                .settings
                                .sponsorblock_categories
                                .push((*cat_id).to_string());
                        }
                    } else {
                        storage
                            .settings
                            .sponsorblock_categories
                            .retain(|c| c != cat_id);
                    }
                    changed = true;
                }
            }
        });
    });

    ui.add_space(12.0);

    // Outils externes
    section_card(ui, "Outils externes (yt-dlp & libmpv)", |ui| {
        ui.horizontal(|ui| {
            ui.label("Chemin yt-dlp :");
            if ui
                .add(
                    egui::TextEdit::singleline(&mut storage.settings.ytdlp_path)
                        .desired_width(280.0),
                )
                .changed()
            {
                changed = true;
            }
            if ui.button("Tester yt-dlp").clicked() {
                actions.push(UiAction::CheckYtdlpVersion);
            }
        });
        ui.label(
            RichText::new(format!("État yt-dlp : {ytdlp_status}"))
                .size(12.0)
                .color(theme::TEXT_SECONDARY),
        );

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label("Chemin libmpv-2.dll (optionnel) :");
            if ui
                .add(
                    egui::TextEdit::singleline(&mut storage.settings.libmpv_path)
                        .hint_text("Détection automatique (./libs ou PATH)")
                        .desired_width(280.0),
                )
                .changed()
            {
                changed = true;
            }
        });
        let mpv_status = if player.is_available() {
            format!("OK — API v{} ({})", player.mpv_api_version, player.loaded_lib_path)
        } else {
            player
                .available_error
                .clone()
                .unwrap_or_else(|| "Indisponible".to_string())
        };
        ui.label(
            RichText::new(format!("État libmpv : {mpv_status}"))
                .size(12.0)
                .color(if player.is_available() {
                    theme::GREEN_OK
                } else {
                    egui::Color32::from_rgb(255, 110, 110)
                }),
        );

        ui.add_space(6.0);
        let mut cookies = storage
            .settings
            .cookies_from_browser
            .clone()
            .unwrap_or_default();
        ui.horizontal(|ui| {
            ui.label("Cookies navigateur (optionnel, ex: firefox, chrome, edge) :");
            if ui
                .add(
                    egui::TextEdit::singleline(&mut cookies)
                        .hint_text("Désactivé")
                        .desired_width(140.0),
                )
                .changed()
            {
                storage.settings.cookies_from_browser = if cookies.trim().is_empty() {
                    None
                } else {
                    Some(cookies.trim().to_string())
                };
                changed = true;
            }
        });
    });

    ui.add_space(12.0);

    // Système & Cache
    section_card(ui, "Système & données locales", |ui| {
        if let Some(ram) = process_ram_mb() {
            ui.label(format!("Consommation RAM actuelle : {:.1} Mo", ram));
        }
        ui.label(
            RichText::new(format!("Dossier des données : {}", storage.data_dir.display()))
                .size(12.0)
                .color(theme::TEXT_SECONDARY),
        );
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.button("Vider le cache des miniatures").clicked() {
                actions.push(UiAction::ClearThumbnailCache);
            }
            if ui.button("Sauvegarder maintenant").clicked() {
                actions.push(UiAction::SaveSettings);
            }
        });
    });

    if changed {
        storage.save_settings();
    }
}

fn section_card(ui: &mut egui::Ui, title: &str, add_contents: impl FnOnce(&mut egui::Ui)) {
    Frame::NONE
        .fill(theme::BG_SURFACE)
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(title)
                    .size(15.5)
                    .strong()
                    .color(theme::TEXT_PRIMARY),
            );
            ui.add_space(8.0);
            add_contents(ui);
        });
}
