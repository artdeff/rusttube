use anyhow::Result;
use eframe::egui::Color32;
use reqwest::Client;
use serde::Deserialize;
use std::collections::HashSet;
use std::time::Duration;

use crate::models::SponsorSegment;

#[derive(Debug, Deserialize)]
struct ApiSegment {
    #[serde(rename = "UUID")]
    uuid: String,
    segment: [f64; 2],
    category: String,
    #[serde(rename = "actionType", default = "default_action")]
    action_type: String,
}

fn default_action() -> String {
    "skip".to_string()
}

pub async fn fetch_segments(
    client: &Client,
    video_id: &str,
    categories: &[String],
) -> Result<Vec<SponsorSegment>> {
    if video_id.is_empty() || categories.is_empty() {
        return Ok(Vec::new());
    }

    let cats_json = serde_json::to_string(categories)?;
    let url = format!(
        "https://sponsor.ajay.app/api/skipSegments?videoID={}&categories={}",
        urlencoding::encode(video_id),
        urlencoding::encode(&cats_json)
    );

    let resp = client
        .get(&url)
        .timeout(Duration::from_secs(5))
        .send()
        .await?;

    if resp.status().as_u16() == 404 {
        return Ok(Vec::new());
    }

    if !resp.status().is_success() {
        anyhow::bail!("SponsorBlock HTTP {}", resp.status());
    }

    let raw: Vec<ApiSegment> = resp.json().await?;
    let mut segments: Vec<SponsorSegment> = raw
        .into_iter()
        .filter(|s| s.action_type == "skip" && s.segment[1] > s.segment[0])
        .map(|s| SponsorSegment {
            uuid: s.uuid,
            start_secs: s.segment[0],
            end_secs: s.segment[1],
            category: s.category,
            action_type: s.action_type,
        })
        .collect();

    segments.sort_by(|a, b| {
        a.start_secs
            .partial_cmp(&b.start_secs)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    Ok(segments)
}

pub fn find_active_segment<'a>(
    segments: &'a [SponsorSegment],
    position_secs: f64,
    skipped_uuids: &HashSet<String>,
) -> Option<&'a SponsorSegment> {
    segments.iter().find(|seg| {
        !skipped_uuids.contains(&seg.uuid)
            && position_secs >= seg.start_secs
            && position_secs < seg.end_secs - 0.35
    })
}

pub fn category_label(category: &str) -> &'static str {
    match category {
        "sponsor" => "Sponsor",
        "selfpromo" => "Auto-promo",
        "interaction" => "Rappel",
        "intro" => "Intro",
        "outro" => "Outro",
        "preview" => "Aperçu",
        "music_offtopic" => "Hors musique",
        "filler" => "Remplissage",
        _ => "Segment",
    }
}

pub fn category_color(category: &str) -> Color32 {
    match category {
        "sponsor" => Color32::from_rgb(0, 212, 0),
        "selfpromo" => Color32::from_rgb(255, 255, 0),
        "interaction" => Color32::from_rgb(204, 0, 255),
        "intro" => Color32::from_rgb(0, 255, 255),
        "outro" => Color32::from_rgb(2, 2, 237),
        "preview" => Color32::from_rgb(0, 143, 214),
        "music_offtopic" => Color32::from_rgb(255, 153, 0),
        "filler" => Color32::from_rgb(115, 0, 255),
        _ => Color32::from_rgb(0, 212, 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_and_respects_skipped_segments() {
        let segs = vec![
            SponsorSegment {
                uuid: "a".into(),
                start_secs: 10.0,
                end_secs: 25.0,
                category: "sponsor".into(),
                action_type: "skip".into(),
            },
            SponsorSegment {
                uuid: "b".into(),
                start_secs: 60.0,
                end_secs: 70.0,
                category: "outro".into(),
                action_type: "skip".into(),
            },
        ];

        let mut skipped = HashSet::new();
        assert!(find_active_segment(&segs, 5.0, &skipped).is_none());
        assert_eq!(find_active_segment(&segs, 12.0, &skipped).unwrap().uuid, "a");
        assert!(find_active_segment(&segs, 24.9, &skipped).is_none());

        skipped.insert("a".into());
        assert!(find_active_segment(&segs, 12.0, &skipped).is_none());
        assert_eq!(find_active_segment(&segs, 61.0, &skipped).unwrap().uuid, "b");
    }
}
