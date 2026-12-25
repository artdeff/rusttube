pub mod history;
pub mod settings;
pub mod sidebar;
pub mod subscriptions;
pub mod theme;
pub mod topbar;
pub mod video_grid;
pub mod watch;

use eframe::egui::{self, Color32, CornerRadius, FontId, Pos2, Sense, Stroke, Vec2};

use crate::models::{QualityPreset, VideoItem};
use crate::youtube::format_duration;

pub enum UiAction {
    NavigateHome,
    NavigateSubscriptions,
    NavigateHistory,
    NavigateSettings,
    Search(String),
    OpenVideo { video: VideoItem, audio_only: bool },
    OpenChannel { id: String, name: String },
    ToggleSubscribe { channel_id: String, channel_name: String },
    AddChannelByInput(String),
    RefreshSubscriptions,
    ImportSubscriptions,
    ExportSubscriptionsOpml,
    ExportSubscriptionsJson,
    RemoveHistory(String),
    ClearHistory,
    ChangeQuality(QualityPreset),
    SaveSettings,
    CheckYtdlpVersion,
    ToggleFullscreen,
    ToggleTheater,
    PlayNext,
    UndoSponsorSkip,
    ClearThumbnailCache,
    CopyUrl(String),
    RestoreWatch,
    CloseMiniPlayer,
    OpenLoginModal,
    LoginFromBrowser(String),
    LoginFromCookiesFile,
    SyncGoogleSubscriptions,
    LogoutGoogle,
    LoadMoreHome,
    LoadMoreSearch,
    LoadMoreChannel,
    SelectHomeCategory(usize),
    OpenExternalUrl(String),
    NavigateBack,
    NavigateForward,
    SetAuthUser(u8),
}

pub fn format_time(secs: f64) -> String {
    format_duration(secs)
}

pub fn channel_color(name: &str) -> Color32 {
    let palette = [
        Color32::from_rgb(229, 57, 53),
        Color32::from_rgb(142, 36, 170),
        Color32::from_rgb(57, 73, 171),
        Color32::from_rgb(3, 155, 229),
        Color32::from_rgb(0, 137, 123),
        Color32::from_rgb(67, 160, 71),
        Color32::from_rgb(244, 81, 30),
        Color32::from_rgb(109, 76, 65),
        Color32::from_rgb(84, 110, 122),
    ];
    let hash = name
        .bytes()
        .fold(0usize, |acc, b| acc.wrapping_mul(31).wrapping_add(b as usize));
    palette[hash % palette.len()]
}

pub fn draw_avatar(ui: &mut egui::Ui, name: &str, size: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let bg = channel_color(name);
    let initial = name
        .trim()
        .chars()
        .next()
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_else(|| "?".to_string());
    let painter = ui.painter();
    painter.circle_filled(rect.center(), size * 0.5, bg);
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        initial,
        FontId::proportional(size * 0.48),
        Color32::WHITE,
    );
    resp
}

pub fn draw_avatar_image(
    ui: &mut egui::Ui,
    name: &str,
    avatar_url: &str,
    size: f32,
    thumbnails: &mut crate::thumbnails::ThumbnailCache,
) -> egui::Response {
    if !avatar_url.is_empty() {
        if let Some(tid) = thumbnails.get_or_load_avatar(avatar_url) {
            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
            ui.painter().image(
                tid,
                rect,
                egui::Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
            return resp;
        }
    }
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let bg = channel_color(name);
    let initial = name
        .trim()
        .chars()
        .next()
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_else(|| "?".to_string());
    let painter = ui.painter();
    painter.circle_filled(rect.center(), size * 0.5, bg);
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        initial,
        FontId::proportional(size * 0.48),
        Color32::WHITE,
    );
    resp
}

pub fn draw_pill_button(ui: &mut egui::Ui, label: &str, active: bool) -> egui::Response {
    let bg = if active {
        theme::TEXT_PRIMARY
    } else {
        theme::BG_CHIP
    };
    let fg = if active {
        theme::BG_ROOT
    } else {
        theme::TEXT_PRIMARY
    };
    let btn = egui::Button::new(egui::RichText::new(label).color(fg).size(13.0))
        .fill(bg)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(8));
    ui.add(btn)
}

pub fn draw_yt_logo(ui: &mut egui::Ui, rect: egui::Rect) {
    let painter = ui.painter();
    let badge = egui::Rect::from_center_size(
        Pos2::new(rect.left() + 14.0, rect.center().y),
        Vec2::new(28.0, 20.0),
    );
    painter.rect_filled(badge, CornerRadius::same(5), theme::YT_RED);
    let c = badge.center();
    let tri = vec![
        Pos2::new(c.x - 3.5, c.y - 5.0),
        Pos2::new(c.x - 3.5, c.y + 5.0),
        Pos2::new(c.x + 5.5, c.y),
    ];
    painter.add(egui::Shape::convex_polygon(tri, Color32::WHITE, Stroke::NONE));
}

pub fn process_ram_mb() -> Option<f64> {
    #[cfg(target_os = "windows")]
    {
        use std::mem;
        use windows_sys::Win32::System::ProcessStatus::{
            GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
        };
        use windows_sys::Win32::System::Threading::GetCurrentProcess;

        unsafe {
            let mut counters: PROCESS_MEMORY_COUNTERS = mem::zeroed();
            counters.cb = mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
            let ok = GetProcessMemoryInfo(
                GetCurrentProcess(),
                &mut counters,
                counters.cb,
            );
            if ok != 0 {
                return Some(counters.WorkingSetSize as f64 / (1024.0 * 1024.0));
            }
        }
        None
    }
    #[cfg(target_os = "linux")]
    {
        let content = std::fs::read_to_string("/proc/self/statm").ok()?;
        let rss_pages: u64 = content.split_whitespace().nth(1)?.parse().ok()?;
        Some((rss_pages * 4096) as f64 / (1024.0 * 1024.0))
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        None
    }
}

pub fn truncate_text(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_string()
    } else {
        let mut s: String = text.chars().take(max_chars.saturating_sub(1)).collect();
        s.push('…');
        s
    }
}
