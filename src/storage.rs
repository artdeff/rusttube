use anyhow::{Context, Result};
use chrono::Utc;
use directories::ProjectDirs;
use quick_xml::events::Event;
use quick_xml::Reader;
use serde::Serialize;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::models::{AppSettings, HistoryEntry, Subscription, VideoItem};

const MAX_HISTORY_ENTRIES: usize = 500;

pub struct Storage {
    pub data_dir: PathBuf,
    subscriptions_path: PathBuf,
    history_path: PathBuf,
    settings_path: PathBuf,
    pub subscriptions: Vec<Subscription>,
    pub history: Vec<HistoryEntry>,
    pub settings: AppSettings,
}

impl Storage {
    pub fn load() -> Self {
        let data_dir = ProjectDirs::from("com", "rusttube", "RustTube")
            .map(|p| p.data_dir().to_path_buf())
            .unwrap_or_else(|| PathBuf::from("data"));

        let _ = fs::create_dir_all(&data_dir);

        let subscriptions_path = data_dir.join("subscriptions.json");
        let history_path = data_dir.join("history.json");
        let settings_path = data_dir.join("settings.json");

        let subscriptions = read_json(&subscriptions_path).unwrap_or_default();
        let history = read_json(&history_path).unwrap_or_default();
        let settings = read_json(&settings_path).unwrap_or_default();

        Self {
            data_dir,
            subscriptions_path,
            history_path,
            settings_path,
            subscriptions,
            history,
            settings,
        }
    }

    pub fn save_settings(&self) {
        if let Err(err) = write_json_atomic(&self.settings_path, &self.settings) {
            tracing::warn!("Impossible de sauvegarder settings.json: {err}");
        }
    }

    pub fn save_subscriptions(&self) {
        if let Err(err) = write_json_atomic(&self.subscriptions_path, &self.subscriptions) {
            tracing::warn!("Impossible de sauvegarder subscriptions.json: {err}");
        }
    }

    pub fn save_history(&self) {
        if let Err(err) = write_json_atomic(&self.history_path, &self.history) {
            tracing::warn!("Impossible de sauvegarder history.json: {err}");
        }
    }

    pub fn is_subscribed(&self, channel_id: &str) -> bool {
        !channel_id.is_empty()
            && self
                .subscriptions
                .iter()
                .any(|s| s.channel_id == channel_id)
    }

    pub fn add_subscription(&mut self, channel_id: String, channel_name: String) -> bool {
        if channel_id.is_empty() || self.is_subscribed(&channel_id) {
            return false;
        }
        let sub = Subscription {
            channel_url: format!("https://www.youtube.com/channel/{channel_id}"),
            channel_id,
            channel_name,
            added_at: Utc::now(),
        };
        self.subscriptions.push(sub);
        self.subscriptions
            .sort_by(|a, b| a.channel_name.to_lowercase().cmp(&b.channel_name.to_lowercase()));
        self.save_subscriptions();
        true
    }

    pub fn remove_subscription(&mut self, channel_id: &str) -> bool {
        let before = self.subscriptions.len();
        self.subscriptions.retain(|s| s.channel_id != channel_id);
        let changed = self.subscriptions.len() != before;
        if changed {
            self.save_subscriptions();
        }
        changed
    }

    pub fn add_or_update_history(&mut self, video: VideoItem, position_secs: f64, duration_secs: f64) {
        if video.id.is_empty() {
            return;
        }
        let effective_duration = if duration_secs > 0.0 {
            duration_secs
        } else {
            video.duration_secs.unwrap_or(0.0)
        };
        if let Some(pos) = self.history.iter().position(|e| e.video.id == video.id) {
            let mut entry = self.history.remove(pos);
            entry.watched_at = Utc::now();
            if position_secs >= 0.0 {
                entry.position_secs = position_secs;
            }
            if effective_duration > 0.0 {
                entry.duration_secs = effective_duration;
            }
            if !video.title.is_empty() {
                entry.video.title = video.title;
            }
            if !video.channel_name.is_empty() {
                entry.video.channel_name = video.channel_name;
            }
            if !video.channel_id.is_empty() {
                entry.video.channel_id = video.channel_id;
            }
            if !video.thumbnail_url.is_empty() {
                entry.video.thumbnail_url = video.thumbnail_url;
            }
            self.history.insert(0, entry);
        } else {
            self.history.insert(
                0,
                HistoryEntry {
                    video,
                    watched_at: Utc::now(),
                    position_secs: position_secs.max(0.0),
                    duration_secs: effective_duration,
                },
            );
        }
        if self.history.len() > MAX_HISTORY_ENTRIES {
            self.history.truncate(MAX_HISTORY_ENTRIES);
        }
        self.save_history();
    }

    pub fn remove_history_entry(&mut self, video_id: &str) {
        let before = self.history.len();
        self.history.retain(|e| e.video.id != video_id);
        if self.history.len() != before {
            self.save_history();
        }
    }

    pub fn clear_history(&mut self) {
        self.history.clear();
        self.save_history();
    }

    pub fn get_resume_position(&self, video_id: &str) -> Option<f64> {
        let entry = self.history.iter().find(|e| e.video.id == video_id)?;
        if entry.position_secs > 5.0
            && (entry.duration_secs <= 0.0 || entry.position_secs < entry.duration_secs - 10.0)
        {
            Some(entry.position_secs)
        } else {
            None
        }
    }

    pub fn get_progress_fraction(&self, video_id: &str) -> Option<f32> {
        let entry = self.history.iter().find(|e| e.video.id == video_id)?;
        let f = entry.progress_fraction();
        if f > 0.02 { Some(f) } else { None }
    }

    pub fn import_subscriptions_from_file(&mut self, path: &Path) -> Result<usize> {
        let content = fs::read_to_string(path)
            .with_context(|| format!("Impossible de lire {}", path.display()))?;
        let parsed = parse_subscriptions_auto(&content)?;
        let existing: HashSet<String> = self
            .subscriptions
            .iter()
            .map(|s| s.channel_id.clone())
            .collect();
        let mut added = 0;
        for sub in parsed {
            if !existing.contains(&sub.channel_id)
                && !self
                    .subscriptions
                    .iter()
                    .any(|s| s.channel_id == sub.channel_id)
            {
                self.subscriptions.push(sub);
                added += 1;
            }
        }
        if added > 0 {
            self.subscriptions
                .sort_by(|a, b| a.channel_name.to_lowercase().cmp(&b.channel_name.to_lowercase()));
            self.save_subscriptions();
        }
        Ok(added)
    }

    pub fn export_subscriptions_opml(&self, path: &Path) -> Result<()> {
        let xml = build_opml(&self.subscriptions);
        fs::write(path, xml).with_context(|| format!("Impossible d'écrire {}", path.display()))
    }

    pub fn export_subscriptions_json(&self, path: &Path) -> Result<()> {
        write_json_atomic(path, &self.subscriptions)
    }
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    let raw = fs::read_to_string(path)?;
    Ok(serde_json::from_str(&raw)?)
}

fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let tmp = path.with_extension("json.tmp");
    let data = serde_json::to_string_pretty(value)?;
    fs::write(&tmp, data)?;
    if path.exists() {
        let _ = fs::remove_file(path);
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

pub fn parse_subscriptions_auto(content: &str) -> Result<Vec<Subscription>> {
    let trimmed = content.trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    if trimmed.starts_with('[') || trimmed.starts_with('{') {
        parse_subscriptions_json(trimmed)
    } else if trimmed.starts_with('<') {
        parse_subscriptions_opml(trimmed)
    } else {
        parse_subscriptions_csv(trimmed)
    }
}

pub fn parse_subscriptions_csv(content: &str) -> Result<Vec<Subscription>> {
    let mut out = Vec::new();
    for (idx, line) in content.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let cols = split_csv_line(line);
        if idx == 0 && cols.first().map(|s| s.to_lowercase()).as_deref() == Some("channel id") {
            continue;
        }
        if cols.len() >= 3 {
            let id = cols[0].trim();
            let url = cols[1].trim();
            let name = cols[2].trim();
            if id.starts_with("UC") && id.len() >= 10 {
                out.push(Subscription {
                    channel_id: id.to_string(),
                    channel_name: if name.is_empty() {
                        id.to_string()
                    } else {
                        name.to_string()
                    },
                    channel_url: if url.is_empty() {
                        format!("https://www.youtube.com/channel/{id}")
                    } else {
                        url.to_string()
                    },
                    added_at: Utc::now(),
                });
            }
        }
    }
    Ok(out)
}

fn split_csv_line(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => {
                if in_quotes && chars.peek() == Some(&'"') {
                    chars.next();
                    current.push('"');
                } else {
                    in_quotes = !in_quotes;
                }
            }
            ',' if !in_quotes => {
                fields.push(std::mem::take(&mut current));
            }
            _ => current.push(ch),
        }
    }
    fields.push(current);
    fields
}

pub fn parse_subscriptions_opml(content: &str) -> Result<Vec<Subscription>> {
    let mut reader = Reader::from_str(content);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut out = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Empty(ref e)) | Ok(Event::Start(ref e))
                if e.name().as_ref().eq_ignore_ascii_case(b"outline") =>
            {
                let mut xml_url = String::new();
                let mut title = String::new();
                let mut text = String::new();
                for attr in e.attributes().flatten() {
                    let key = attr.key.as_ref();
                    let val = attr.unescape_value().unwrap_or_default().into_owned();
                    if key.eq_ignore_ascii_case(b"xmlUrl") {
                        xml_url = val;
                    } else if key.eq_ignore_ascii_case(b"title") {
                        title = val;
                    } else if key.eq_ignore_ascii_case(b"text") {
                        text = val;
                    }
                }
                if let Some(channel_id) = extract_channel_id_from_url(&xml_url) {
                    let name = if !title.is_empty() {
                        title
                    } else if !text.is_empty() {
                        text
                    } else {
                        channel_id.clone()
                    };
                    out.push(Subscription {
                        channel_url: format!("https://www.youtube.com/channel/{channel_id}"),
                        channel_id,
                        channel_name: name,
                        added_at: Utc::now(),
                    });
                }
            }
            Ok(Event::Eof) => break,
            Err(err) => return Err(err.into()),
            _ => {}
        }
        buf.clear();
    }

    Ok(out)
}

pub fn parse_subscriptions_json(content: &str) -> Result<Vec<Subscription>> {
    let value: serde_json::Value = serde_json::from_str(content)?;
    let mut out = Vec::new();

    if let Some(arr) = value.as_array() {
        for item in arr {
            if let Some(sub) = json_item_to_sub(item) {
                out.push(sub);
            }
        }
    } else if let Some(arr) = value.get("subscriptions").and_then(|v| v.as_array()) {
        // FreeTube & NewPipe export formats
        for item in arr {
            if let Some(sub) = json_item_to_sub(item) {
                out.push(sub);
            }
        }
    }

    Ok(out)
}

fn json_item_to_sub(item: &serde_json::Value) -> Option<Subscription> {
    let channel_id = item
        .get("channel_id")
        .or_else(|| item.get("id"))
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .or_else(|| {
            item.get("url")
                .or_else(|| item.get("channel_url"))
                .and_then(|v| v.as_str())
                .and_then(extract_channel_id_from_url)
        })?;

    if channel_id.is_empty() {
        return None;
    }

    let channel_name = item
        .get("channel_name")
        .or_else(|| item.get("name"))
        .or_else(|| item.get("title"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(&channel_id)
        .to_string();

    let channel_url = item
        .get("channel_url")
        .or_else(|| item.get("url"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("https://www.youtube.com/channel/{channel_id}"));

    Some(Subscription {
        channel_id,
        channel_name,
        channel_url,
        added_at: Utc::now(),
    })
}

pub fn extract_channel_id_from_url(url: &str) -> Option<String> {
    if let Some(idx) = url.find("channel_id=") {
        let rest = &url[idx + "channel_id=".len()..];
        let id: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .collect();
        if id.starts_with("UC") && id.len() >= 10 {
            return Some(id);
        }
    }
    if let Some(idx) = url.find("/channel/") {
        let rest = &url[idx + "/channel/".len()..];
        let id: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .collect();
        if id.starts_with("UC") && id.len() >= 10 {
            return Some(id);
        }
    }
    None
}

pub fn build_opml(subscriptions: &[Subscription]) -> String {
    let mut xml = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<opml version=\"1.1\">\n  <body>\n    <outline text=\"YouTube Subscriptions\" title=\"YouTube Subscriptions\">\n",
    );
    for sub in subscriptions {
        let name = escape_xml(&sub.channel_name);
        let url = escape_xml(&sub.rss_url());
        xml.push_str(&format!(
            "      <outline text=\"{name}\" title=\"{name}\" type=\"rss\" xmlUrl=\"{url}\" />\n"
        ));
    }
    xml.push_str("    </outline>\n  </body>\n</opml>\n");
    xml
}

fn escape_xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_takeout_csv() {
        let csv = "\
Channel Id,Channel Url,Channel Title
UC_x5XG1OV2P6uZZ5FSM9Ttw,http://www.youtube.com/channel/UC_x5XG1OV2P6uZZ5FSM9Ttw,Google for Developers
UCBJycsmduvYEL83R_U4JriQ,http://www.youtube.com/channel/UCBJycsmduvYEL83R_U4JriQ,\"MKBHD, Tech\"
";
        let subs = parse_subscriptions_auto(csv).unwrap();
        assert_eq!(subs.len(), 2);
        assert_eq!(subs[0].channel_id, "UC_x5XG1OV2P6uZZ5FSM9Ttw");
        assert_eq!(subs[1].channel_name, "MKBHD, Tech");
    }

    #[test]
    fn roundtrip_opml() {
        let subs = vec![
            Subscription {
                channel_id: "UC_x5XG1OV2P6uZZ5FSM9Ttw".into(),
                channel_name: "Dev & Code".into(),
                channel_url: "https://www.youtube.com/channel/UC_x5XG1OV2P6uZZ5FSM9Ttw".into(),
                added_at: Utc::now(),
            },
        ];
        let opml = build_opml(&subs);
        let parsed = parse_subscriptions_auto(&opml).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].channel_id, "UC_x5XG1OV2P6uZZ5FSM9Ttw");
        assert_eq!(parsed[0].channel_name, "Dev & Code");
    }

    #[test]
    fn parses_newpipe_and_freetube_json() {
        let newpipe = r#"{
            "subscriptions": [
                { "url": "https://www.youtube.com/channel/UC_x5XG1OV2P6uZZ5FSM9Ttw", "name": "Google Dev" }
            ]
        }"#;
        let subs = parse_subscriptions_auto(newpipe).unwrap();
        assert_eq!(subs.len(), 1);
        assert_eq!(subs[0].channel_id, "UC_x5XG1OV2P6uZZ5FSM9Ttw");
        assert_eq!(subs[0].channel_name, "Google Dev");

        let freetube = r#"[
            { "id": "UCBJycsmduvYEL83R_U4JriQ", "name": "MKBHD" }
        ]"#;
        let subs2 = parse_subscriptions_auto(freetube).unwrap();
        assert_eq!(subs2.len(), 1);
        assert_eq!(subs2[0].channel_id, "UCBJycsmduvYEL83R_U4JriQ");
    }
}
