use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct VideoItem {
    pub id: String,
    pub title: String,
    pub channel_name: String,
    pub channel_id: String,
    pub duration_text: String,
    pub duration_secs: Option<f64>,
    pub views_text: String,
    pub published_text: String,
    pub thumbnail_url: String,
    #[serde(default)]
    pub channel_avatar_url: String,
    pub description: String,
}

impl VideoItem {
    pub fn watch_url(&self) -> String {
        format!("https://www.youtube.com/watch?v={}", self.id)
    }

    pub fn effective_thumbnail_url(&self) -> String {
        if !self.thumbnail_url.is_empty() {
            self.thumbnail_url.clone()
        } else {
            format!("https://i.ytimg.com/vi/{}/mqdefault.jpg", self.id)
        }
    }
}

#[derive(Debug, Clone)]
pub struct VideoPage {
    pub videos: Vec<VideoItem>,
    pub continuation: Option<String>,
}

pub const HOME_CATEGORIES: &[(&str, &str)] = &[
    ("Tout", ""),
    ("Gaming", "gaming jeux video fr"),
    ("Musique", "musique clips officiels"),
    ("Tech & Dev", "technologie informatique programmation"),
    ("Science", "science vulgarisation documentaire"),
    ("Cinéma", "cinéma bandes annonces critiques"),
    ("Humour", "humour comédie youtube fr"),
    ("Sport", "sport résumé match"),
    ("Actualités", "actualités france monde"),
    ("Podcasts", "podcast interview france"),
];

#[derive(Debug, Clone)]
pub struct VideoDetails {
    pub video: VideoItem,
    pub description: String,
    pub upload_date: String,
    pub like_count: Option<String>,
    pub related: Vec<VideoItem>,
}

#[derive(Debug, Clone)]
pub struct StreamInfo {
    pub video_url: String,
    pub audio_url: Option<String>,
    pub title: String,
    pub channel_name: String,
    pub channel_id: String,
    pub duration_secs: Option<f64>,
    pub description: String,
    pub upload_date: String,
    pub thumbnail_url: String,
    pub audio_only: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum QualityPreset {
    Best,
    P2160,
    P1440,
    #[default]
    P1080,
    P720,
    P480,
    P360,
    AudioOnly,
}

impl QualityPreset {
    pub const ALL: &'static [QualityPreset] = &[
        QualityPreset::Best,
        QualityPreset::P2160,
        QualityPreset::P1440,
        QualityPreset::P1080,
        QualityPreset::P720,
        QualityPreset::P480,
        QualityPreset::P360,
        QualityPreset::AudioOnly,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            QualityPreset::Best => "Auto (Meilleure)",
            QualityPreset::P2160 => "2160p (4K)",
            QualityPreset::P1440 => "1440p (2K)",
            QualityPreset::P1080 => "1080p HD",
            QualityPreset::P720 => "720p HD",
            QualityPreset::P480 => "480p",
            QualityPreset::P360 => "360p",
            QualityPreset::AudioOnly => "Audio seul",
        }
    }

    pub fn short_label(&self) -> &'static str {
        match self {
            QualityPreset::Best => "Auto",
            QualityPreset::P2160 => "4K",
            QualityPreset::P1440 => "1440p",
            QualityPreset::P1080 => "1080p",
            QualityPreset::P720 => "720p",
            QualityPreset::P480 => "480p",
            QualityPreset::P360 => "360p",
            QualityPreset::AudioOnly => "Audio",
        }
    }

    pub fn is_audio_only(&self) -> bool {
        matches!(self, QualityPreset::AudioOnly)
    }

    pub fn ytdlp_format(&self) -> &'static str {
        match self {
            QualityPreset::Best => "bv*[protocol=m3u8_native]+ba[protocol=m3u8_native]/b[protocol=m3u8_native]/bv*+ba/b",
            QualityPreset::P2160 => "bv*[height<=2160][protocol=m3u8_native]+ba[protocol=m3u8_native]/b[height<=2160][protocol=m3u8_native]/bv*[height<=2160]+ba/b[height<=2160]/b",
            QualityPreset::P1440 => "bv*[height<=1440][protocol=m3u8_native]+ba[protocol=m3u8_native]/b[height<=1440][protocol=m3u8_native]/bv*[height<=1440]+ba/b[height<=1440]/b",
            QualityPreset::P1080 => "bv*[height<=1080][protocol=m3u8_native]+ba[protocol=m3u8_native]/b[height<=1080][protocol=m3u8_native]/bv*[height<=1080]+ba/b[height<=1080]/b",
            QualityPreset::P720 => "bv*[height<=720][protocol=m3u8_native]+ba[protocol=m3u8_native]/b[height<=720][protocol=m3u8_native]/bv*[height<=720]+ba/b[height<=720]/b",
            QualityPreset::P480 => "bv*[height<=480][protocol=m3u8_native]+ba[protocol=m3u8_native]/b[height<=480][protocol=m3u8_native]/bv*[height<=480]+ba/b[height<=480]/b",
            QualityPreset::P360 => "bv*[height<=360][protocol=m3u8_native]+ba[protocol=m3u8_native]/18/b[height<=360]/b",
            QualityPreset::AudioOnly => "ba[protocol=m3u8_native]/bestaudio/best",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Subscription {
    pub channel_id: String,
    pub channel_name: String,
    pub channel_url: String,
    pub added_at: DateTime<Utc>,
}

impl Subscription {
    pub fn rss_url(&self) -> String {
        format!(
            "https://www.youtube.com/feeds/videos.xml?channel_id={}",
            self.channel_id
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub video: VideoItem,
    pub watched_at: DateTime<Utc>,
    pub position_secs: f64,
    pub duration_secs: f64,
}

impl HistoryEntry {
    pub fn progress_fraction(&self) -> f32 {
        if self.duration_secs <= 0.0 {
            0.0
        } else {
            (self.position_secs / self.duration_secs).clamp(0.0, 1.0) as f32
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SponsorSegment {
    pub uuid: String,
    pub start_secs: f64,
    pub end_secs: f64,
    pub category: String,
    pub action_type: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub default_quality: QualityPreset,
    pub hwdec_enabled: bool,
    pub sponsorblock_enabled: bool,
    pub sponsorblock_categories: Vec<String>,
    pub autoplay_next: bool,
    pub volume: f64,
    pub ytdlp_path: String,
    pub libmpv_path: String,
    pub cookies_from_browser: Option<String>,
    pub google_auth_user: u8,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            default_quality: QualityPreset::P1080,
            hwdec_enabled: true,
            sponsorblock_enabled: true,
            sponsorblock_categories: vec![
                "sponsor".to_string(),
                "selfpromo".to_string(),
                "interaction".to_string(),
                "intro".to_string(),
                "outro".to_string(),
            ],
            autoplay_next: true,
            volume: 85.0,
            ytdlp_path: "yt-dlp".to_string(),
            libmpv_path: String::new(),
            cookies_from_browser: None,
            google_auth_user: 0,
        }
    }
}

pub const ALL_SPONSORBLOCK_CATEGORIES: &[(&str, &str)] = &[
    ("sponsor", "Sponsor"),
    ("selfpromo", "Auto-promotion"),
    ("interaction", "Rappels (like/abo)"),
    ("intro", "Introduction"),
    ("outro", "Outro / Générique"),
    ("preview", "Aperçu / Récapitulatif"),
    ("music_offtopic", "Passage hors musique"),
    ("filler", "Remplissage / Digression"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppRoute {
    Home,
    Search(String),
    Subscriptions,
    History,
    Watch(String),
    Channel { id: String, name: String },
    Settings,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quality_preset_formats_are_valid() {
        assert_eq!(
            QualityPreset::AudioOnly.ytdlp_format(),
            "ba[protocol=m3u8_native]/bestaudio/best"
        );
        assert!(QualityPreset::P1080.ytdlp_format().contains("height<=1080"));
        assert!(QualityPreset::P1080.ytdlp_format().contains("m3u8_native"));
        assert!(QualityPreset::P720.ytdlp_format().contains("height<=720"));
        assert!(QualityPreset::P360.ytdlp_format().contains("height<=360"));
        assert!(!QualityPreset::P1080.is_audio_only());
        assert!(QualityPreset::AudioOnly.is_audio_only());
    }
}
