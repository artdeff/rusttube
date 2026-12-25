use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Stroke, Visuals};
use std::sync::Arc;

pub const BG_ROOT: Color32 = Color32::from_rgb(15, 15, 15);        // #0F0F0F
pub const BG_SURFACE: Color32 = Color32::from_rgb(24, 24, 24);     // #181818
pub const BG_ELEVATED: Color32 = Color32::from_rgb(33, 33, 33);    // #212121
pub const BG_CHIP: Color32 = Color32::from_rgb(39, 39, 39);        // #272727
pub const BG_HOVER: Color32 = Color32::from_rgb(56, 56, 56);       // #383838
pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(56, 56, 56);  // #383838
pub const YT_RED: Color32 = Color32::from_rgb(255, 0, 0);          // #FF0000
pub const YT_BLUE: Color32 = Color32::from_rgb(62, 166, 255);      // #3EA6FF
pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(241, 241, 241); // #F1F1F1
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(170, 170, 170); // #AAAAAA
pub const TEXT_MUTED: Color32 = Color32::from_rgb(113, 113, 113);  // #717171
pub const GREEN_OK: Color32 = Color32::from_rgb(43, 166, 64);

pub fn configure_fonts(ctx: &egui::Context) {
    #[cfg(target_os = "windows")]
    {
        let mut fonts = FontDefinitions::default();
        let candidates = [
            ("segoe_ui", "C:\\Windows\\Fonts\\segoeui.ttf"),
            ("segoe_sym", "C:\\Windows\\Fonts\\seguisym.ttf"),
            ("segoe_emoji", "C:\\Windows\\Fonts\\seguiemj.ttf"),
            ("yu_gothic", "C:\\Windows\\Fonts\\YuGothR.ttc"),
            ("malgun", "C:\\Windows\\Fonts\\malgun.ttf"),
        ];

        let mut loaded_primary = false;
        for (name, path) in candidates {
            if let Ok(bytes) = std::fs::read(path) {
                fonts
                    .font_data
                    .insert(name.to_owned(), Arc::new(FontData::from_owned(bytes)));
                if let Some(fam) = fonts.families.get_mut(&FontFamily::Proportional) {
                    if name == "segoe_ui" && !loaded_primary {
                        fam.insert(0, name.to_owned());
                        loaded_primary = true;
                    } else {
                        fam.push(name.to_owned());
                    }
                }
                if let Some(fam) = fonts.families.get_mut(&FontFamily::Monospace) {
                    if name != "segoe_ui" {
                        fam.push(name.to_owned());
                    }
                }
            }
        }
        ctx.set_fonts(fonts);
    }
    #[cfg(not(target_os = "windows"))]
    let _ = ctx;
}

pub fn apply_youtube_dark_theme(ctx: &egui::Context) {
    let mut visuals = Visuals::dark();
    visuals.override_text_color = Some(TEXT_PRIMARY);
    visuals.window_fill = BG_ELEVATED;
    visuals.panel_fill = BG_ROOT;
    visuals.faint_bg_color = BG_SURFACE;
    visuals.extreme_bg_color = BG_ROOT;
    visuals.code_bg_color = BG_ELEVATED;
    visuals.hyperlink_color = YT_BLUE;
    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(255, 0, 0, 90);
    visuals.selection.stroke = Stroke::new(1.0_f32, YT_RED);

    visuals.widgets.noninteractive.bg_fill = BG_ROOT;
    visuals.widgets.noninteractive.weak_bg_fill = BG_ROOT;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(8);

    visuals.widgets.inactive.bg_fill = BG_CHIP;
    visuals.widgets.inactive.weak_bg_fill = BG_CHIP;
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.inactive.bg_stroke = Stroke::NONE;
    visuals.widgets.inactive.corner_radius = CornerRadius::same(8);

    visuals.widgets.hovered.bg_fill = BG_HOVER;
    visuals.widgets.hovered.weak_bg_fill = BG_HOVER;
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.hovered.bg_stroke = Stroke::NONE;
    visuals.widgets.hovered.corner_radius = CornerRadius::same(8);

    visuals.widgets.active.bg_fill = Color32::from_rgb(72, 72, 72);
    visuals.widgets.active.weak_bg_fill = Color32::from_rgb(72, 72, 72);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.active.bg_stroke = Stroke::NONE;
    visuals.widgets.active.corner_radius = CornerRadius::same(8);

    visuals.widgets.open.bg_fill = BG_HOVER;
    visuals.widgets.open.weak_bg_fill = BG_HOVER;
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.open.corner_radius = CornerRadius::same(8);

    visuals.popup_shadow = egui::epaint::Shadow {
        offset: [0, 6],
        blur: 16,
        spread: 0,
        color: Color32::from_black_alpha(170),
    };
    visuals.window_corner_radius = CornerRadius::same(12);
    visuals.menu_corner_radius = CornerRadius::same(10);

    ctx.set_theme(egui::Theme::Dark);
    ctx.set_visuals_of(egui::Theme::Dark, visuals.clone());
    ctx.set_visuals_of(egui::Theme::Light, visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(10.0, 6.0);
    style.spacing.scroll.bar_width = 7.0;
    ctx.set_style(style);
}
