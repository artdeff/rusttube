use anyhow::{anyhow, Context, Result};
use quick_xml::events::Event;
use quick_xml::Reader;
use reqwest::Client;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::process::Command;
use tokio::sync::Semaphore;

use crate::auth::GoogleAuth;
use crate::models::{
    QualityPreset, StreamInfo, Subscription, VideoDetails, VideoItem, VideoPage, HOME_CATEGORIES,
};
use crate::storage::extract_channel_id_from_url;

const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

pub fn build_http_client() -> Client {
    Client::builder()
        .user_agent(USER_AGENT)
        .timeout(Duration::from_secs(15))
        .build()
        .unwrap_or_else(|_| Client::new())
}

fn innertube_context() -> Value {
    json!({
        "client": {
            "clientName": "WEB",
            "clientVersion": "2.20261222.00.00",
            "hl": "fr",
            "gl": "FR"
        }
    })
}

#[cfg(target_os = "windows")]
fn hide_console(cmd: &mut Command) {
    cmd.creation_flags(0x0800_0000);
}

#[cfg(not(target_os = "windows"))]
fn hide_console(_cmd: &mut Command) {}

pub async fn check_ytdlp_version(ytdlp_path: &str) -> Result<String> {
    let bin = if ytdlp_path.trim().is_empty() {
        "yt-dlp"
    } else {
        ytdlp_path.trim()
    };
    let mut cmd = Command::new(bin);
    cmd.arg("--version");
    hide_console(&mut cmd);
    let output = cmd
        .output()
        .await
        .with_context(|| format!("Impossible d'exécuter '{bin}'"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(anyhow!("yt-dlp a retourné une erreur : {}", stderr.trim()));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

pub async fn search_videos_page(
    client: &Client,
    auth: Option<&GoogleAuth>,
    query: &str,
    continuation: Option<&str>,
    ytdlp_path: &str,
) -> Result<VideoPage> {
    let query = query.trim();
    if query.is_empty() && continuation.is_none() {
        return Ok(VideoPage {
            videos: Vec::new(),
            continuation: None,
        });
    }

    if let Ok(page) = innertube_search_page(client, auth, query, continuation).await {
        if !page.videos.is_empty() || continuation.is_some() {
            return Ok(page);
        }
    }

    if continuation.is_some() {
        return Ok(VideoPage {
            videos: Vec::new(),
            continuation: None,
        });
    }

    let videos = ytdlp_search(query, ytdlp_path, 40).await?;
    Ok(VideoPage {
        videos,
        continuation: None,
    })
}

async fn innertube_search_page(
    client: &Client,
    auth: Option<&GoogleAuth>,
    query: &str,
    continuation: Option<&str>,
) -> Result<VideoPage> {
    let body = if let Some(token) = continuation {
        json!({
            "context": innertube_context(),
            "continuation": token,
        })
    } else {
        json!({
            "context": innertube_context(),
            "query": query,
            "params": "EgIQAQ==" // videos only
        })
    };

    let req = client
        .post("https://www.youtube.com/youtubei/v1/search?prettyPrint=false")
        .header("Origin", "https://www.youtube.com")
        .header("Referer", "https://www.youtube.com/")
        .json(&body);
    let req = match auth {
        Some(a) => a.apply_auth_headers(req),
        None => req,
    };
    let resp = req.send().await?;

    if !resp.status().is_success() {
        anyhow::bail!("InnerTube search HTTP {}", resp.status());
    }
    let val: Value = resp.json().await?;
    Ok(VideoPage {
        videos: extract_videos_from_json(&val, 60),
        continuation: extract_continuation_token(&val),
    })
}

pub async fn fetch_home_page(
    client: &Client,
    auth: Option<&GoogleAuth>,
    category_idx: usize,
    continuation: Option<&str>,
    ytdlp_path: &str,
) -> Result<VideoPage> {
    let logged_in = auth.map(|a| a.is_logged_in()).unwrap_or(false);

    // Connecté + catégorie "Tout" : vrai fil d'accueil personnalisé YouTube
    if category_idx == 0 && logged_in {
        if let Ok(page) = innertube_browse_page(client, auth, "FEwhat_to_watch", None, continuation).await {
            if !page.videos.is_empty() || continuation.is_some() {
                return Ok(page);
            }
        }
    }

    let query = HOME_CATEGORIES
        .get(category_idx)
        .map(|(_, q)| *q)
        .filter(|q| !q.is_empty())
        .unwrap_or("youtube france nouvelles vidéos populaires");

    search_videos_page(client, auth, query, continuation, ytdlp_path).await
}

pub async fn fetch_channel_page(
    client: &Client,
    auth: Option<&GoogleAuth>,
    channel_id: &str,
    continuation: Option<&str>,
    ytdlp_path: &str,
) -> Result<VideoPage> {
    if let Ok(page) = innertube_browse_page(
        client,
        auth,
        channel_id,
        Some("EgZ2aWRlb3PyBgQKAjoA"),
        continuation,
    )
    .await
    {
        if !page.videos.is_empty() || continuation.is_some() {
            return Ok(page);
        }
    }

    if continuation.is_some() {
        return Ok(VideoPage {
            videos: Vec::new(),
            continuation: None,
        });
    }

    // Fallback RSS
    if let Ok(items) = fetch_channel_rss(client, channel_id, "").await {
        if !items.is_empty() {
            return Ok(VideoPage {
                videos: items,
                continuation: None,
            });
        }
    }

    let url = format!("https://www.youtube.com/channel/{channel_id}/videos");
    let videos = ytdlp_flat_playlist(&url, ytdlp_path, 40).await?;
    Ok(VideoPage {
        videos,
        continuation: None,
    })
}

async fn innertube_browse_page(
    client: &Client,
    auth: Option<&GoogleAuth>,
    browse_id: &str,
    params: Option<&str>,
    continuation: Option<&str>,
) -> Result<VideoPage> {
    let body = if let Some(token) = continuation {
        json!({
            "context": innertube_context(),
            "continuation": token,
        })
    } else {
        let mut b = json!({
            "context": innertube_context(),
            "browseId": browse_id,
        });
        if let Some(p) = params {
            b["params"] = json!(p);
        }
        b
    };

    let req = client
        .post("https://www.youtube.com/youtubei/v1/browse?prettyPrint=false")
        .header("Origin", "https://www.youtube.com")
        .header("Referer", "https://www.youtube.com/")
        .json(&body);
    let req = match auth {
        Some(a) => a.apply_auth_headers(req),
        None => req,
    };
    let resp = req.send().await?;

    if !resp.status().is_success() {
        anyhow::bail!("InnerTube browse HTTP {}", resp.status());
    }
    let val: Value = resp.json().await?;
    Ok(VideoPage {
        videos: extract_videos_from_json(&val, 60),
        continuation: extract_continuation_token(&val),
    })
}

pub async fn fetch_video_details(
    client: &Client,
    auth: Option<&GoogleAuth>,
    video_id: &str,
) -> Result<VideoDetails> {
    let body = json!({
        "context": innertube_context(),
        "videoId": video_id,
    });

    let req = client
        .post("https://www.youtube.com/youtubei/v1/next?prettyPrint=false")
        .header("Origin", "https://www.youtube.com")
        .header("Referer", format!("https://www.youtube.com/watch?v={video_id}"))
        .json(&body);
    let req = match auth {
        Some(a) => a.apply_auth_headers(req),
        None => req,
    };
    let resp = req.send().await?;

    if !resp.status().is_success() {
        anyhow::bail!("InnerTube next HTTP {}", resp.status());
    }
    let val: Value = resp.json().await?;

    let mut title = String::new();
    let mut views_text = String::new();
    let mut upload_date = String::new();
    let mut channel_name = String::new();
    let mut channel_id = String::new();
    let mut channel_avatar_url = String::new();
    let mut description = String::new();
    let mut like_count = None;

    if let Some(results) = val
        .pointer("/contents/twoColumnWatchNextResults/results/results/contents")
        .and_then(|v| v.as_array())
    {
        for entry in results {
            if let Some(primary) = entry.get("videoPrimaryInfoRenderer") {
                if title.is_empty() {
                    title = text_from_runs(primary.get("title"));
                }
                if views_text.is_empty() {
                    views_text = text_from_runs(
                        primary.pointer("/viewCount/videoViewCountRenderer/shortViewCount"),
                    );
                    if views_text.is_empty() {
                        views_text = text_from_runs(
                            primary.pointer("/viewCount/videoViewCountRenderer/viewCount"),
                        );
                    }
                }
                if upload_date.is_empty() {
                    upload_date = text_from_runs(primary.get("relativeDateText"));
                    if upload_date.is_empty() {
                        upload_date = text_from_runs(primary.get("dateText"));
                    }
                }
                if like_count.is_none() {
                    like_count = find_like_count(primary);
                }
            }
            if let Some(secondary) = entry.get("videoSecondaryInfoRenderer") {
                if channel_name.is_empty() {
                    if let Some(owner) = secondary.pointer("/owner/videoOwnerRenderer") {
                        channel_name = text_from_runs(owner.get("title"));
                        if let Some(id) = owner
                            .pointer("/title/runs/0/navigationEndpoint/browseEndpoint/browseId")
                            .and_then(|v| v.as_str())
                        {
                            channel_id = id.to_string();
                        }
                        if let Some(av) = owner
                            .pointer("/thumbnail/thumbnails")
                            .and_then(|v| v.as_array())
                            .and_then(|arr| arr.last())
                            .and_then(|t| t.get("url"))
                            .and_then(|u| u.as_str())
                        {
                            channel_avatar_url = av.to_string();
                        }
                    }
                }
                if description.is_empty() {
                    description = text_from_runs(secondary.get("attributedDescription"));
                    if description.is_empty() {
                        description = text_from_runs(secondary.get("description"));
                    }
                }
            }
        }
    }

    let mut related = extract_videos_from_json(&val, 40);
    related.retain(|v| v.id != video_id);

    Ok(VideoDetails {
        video: VideoItem {
            id: video_id.to_string(),
            title,
            channel_name,
            channel_id,
            duration_text: String::new(),
            duration_secs: None,
            views_text,
            published_text: upload_date.clone(),
            thumbnail_url: format!("https://i.ytimg.com/vi/{video_id}/mqdefault.jpg"),
            channel_avatar_url,
            description: description.clone(),
        },
        description,
        upload_date,
        like_count,
        related,
    })
}

fn find_like_count(val: &Value) -> Option<String> {
    match val {
        Value::Object(map) => {
            if let Some(t) = map.get("toggledText").or_else(|| map.get("defaultText")) {
                if let Some(a11y) = t
                    .pointer("/accessibility/accessibilityData/label")
                    .and_then(|v| v.as_str())
                {
                    if a11y.to_lowercase().contains("like") || a11y.to_lowercase().contains("j'aime") {
                        let simple = text_from_runs(Some(t));
                        if !simple.is_empty() {
                            return Some(simple);
                        }
                    }
                }
            }
            for (k, v) in map {
                if k == "likeButtonViewModel" || k == "segmentedLikeDislikeButtonViewModel" {
                    if let Some(s) = v
                        .pointer("/likeButtonViewModel/toggleButtonViewModel/toggleButtonViewModel/defaultButtonViewModel/buttonViewModel/title")
                        .and_then(|x| x.as_str())
                    {
                        if !s.is_empty() {
                            return Some(s.to_string());
                        }
                    }
                }
                if let Some(found) = find_like_count(v) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(arr) => arr.iter().find_map(find_like_count),
        _ => None,
    }
}

pub async fn resolve_stream(
    video_id: &str,
    quality: QualityPreset,
    ytdlp_path: &str,
    cookies_file: Option<&Path>,
    cookies_from_browser: Option<&str>,
) -> Result<StreamInfo> {
    let bin = if ytdlp_path.trim().is_empty() {
        "yt-dlp"
    } else {
        ytdlp_path.trim()
    };
    let url = format!("https://www.youtube.com/watch?v={video_id}");

    // Voie rapide (~2x plus rapide) : client visionos + sortie `-g` sans dump JSON complet
    if let Ok(fast) = resolve_stream_fast_visionos(
        bin,
        &url,
        quality,
        cookies_file,
        cookies_from_browser,
    )
    .await
    {
        return Ok(fast);
    }

    let mut cmd = Command::new(bin);
    cmd.args([
        "--no-playlist",
        "--no-warnings",
        "--dump-json",
        "-f",
        quality.ytdlp_format(),
    ]);
    if let Some(cf) = cookies_file.filter(|p| p.exists()) {
        cmd.args(["--cookies", &cf.to_string_lossy()]);
    } else if let Some(browser) = cookies_from_browser {
        let b = browser.trim();
        if !b.is_empty() {
            cmd.args(["--cookies-from-browser", b]);
        }
    }
    #[cfg(target_os = "windows")]
    cmd.args(["--compat-options", "no-certifi"]);
    cmd.arg(&url);
    if let Some(ca_path) = crate::certs::ensure_system_ca_bundle() {
        cmd.env("SSL_CERT_FILE", &ca_path);
        cmd.env("REQUESTS_CA_BUNDLE", &ca_path);
    }
    hide_console(&mut cmd);

    let output = cmd
        .output()
        .await
        .with_context(|| format!("Impossible d'exécuter '{bin}'. Vérifiez qu'il est installé."))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let msg = stderr
            .lines()
            .filter(|l| !l.trim().is_empty())
            .last()
            .unwrap_or("Erreur inconnue de yt-dlp");
        return Err(anyhow!("yt-dlp : {msg}"));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let json_line = stdout
        .lines()
        .find(|l| l.trim_start().starts_with('{'))
        .ok_or_else(|| anyhow!("Réponse JSON vide de yt-dlp"))?;
    let val: Value = serde_json::from_str(json_line)?;

    let (video_url, audio_url) = extract_stream_urls(&val)?;

    let title = val
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let channel_name = val
        .get("channel")
        .or_else(|| val.get("uploader"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let channel_id = val
        .get("channel_id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let duration_secs = val.get("duration").and_then(|v| v.as_f64());
    let description = val
        .get("description")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let upload_date = val
        .get("upload_date")
        .and_then(|v| v.as_str())
        .map(format_upload_date)
        .unwrap_or_default();
    let thumbnail_url = val
        .get("thumbnail")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    Ok(StreamInfo {
        video_url,
        audio_url,
        title,
        channel_name,
        channel_id,
        duration_secs,
        description,
        upload_date,
        thumbnail_url,
        audio_only: quality.is_audio_only(),
    })
}

fn extract_stream_urls(val: &Value) -> Result<(String, Option<String>)> {
    if let Some(req) = val.get("requested_formats").and_then(|v| v.as_array()) {
        let v_url = req
            .iter()
            .find(|f| f.get("vcodec").and_then(|c| c.as_str()).unwrap_or("none") != "none")
            .and_then(|f| f.get("url").and_then(|u| u.as_str()))
            .map(str::to_string);
        // Les formats audio HLS m3u8_native (ex. fmt=234/233) ont souvent acodec=null/vide
        let a_url = req
            .iter()
            .find(|f| f.get("vcodec").and_then(|c| c.as_str()).unwrap_or("none") == "none")
            .and_then(|f| f.get("url").and_then(|u| u.as_str()))
            .map(str::to_string)
            .filter(|u| Some(u.as_str()) != v_url.as_deref());

        match v_url {
            Some(v) => Ok((v, a_url)),
            None => {
                let first = req
                    .first()
                    .and_then(|f| f.get("url").and_then(|u| u.as_str()))
                    .map(str::to_string)
                    .ok_or_else(|| anyhow!("Aucun flux trouvé dans requested_formats"))?;
                Ok((first, None))
            }
        }
    } else {
        let direct = val
            .get("url")
            .and_then(|u| u.as_str())
            .map(str::to_string)
            .ok_or_else(|| anyhow!("Aucune URL de flux trouvée par yt-dlp"))?;
        Ok((direct, None))
    }
}

fn format_upload_date(raw: &str) -> String {
    if raw.len() == 8 {
        format!("{}/{}/{}", &raw[6..8], &raw[4..6], &raw[0..4])
    } else {
        raw.to_string()
    }
}

async fn resolve_stream_fast_visionos(
    bin: &str,
    url: &str,
    quality: QualityPreset,
    cookies_file: Option<&Path>,
    cookies_from_browser: Option<&str>,
) -> Result<StreamInfo> {
    let mut cmd = Command::new(bin);
    cmd.args([
        "--no-playlist",
        "--no-warnings",
        "--extractor-args",
        "youtube:player_client=visionos",
        "-g",
        "-f",
        quality.ytdlp_format(),
    ]);
    if let Some(cf) = cookies_file.filter(|p| p.exists()) {
        cmd.args(["--cookies", &cf.to_string_lossy()]);
    } else if let Some(browser) = cookies_from_browser {
        let b = browser.trim();
        if !b.is_empty() {
            cmd.args(["--cookies-from-browser", b]);
        }
    }
    #[cfg(target_os = "windows")]
    cmd.args(["--compat-options", "no-certifi"]);
    cmd.arg(url);
    if let Some(ca_path) = crate::certs::ensure_system_ca_bundle() {
        cmd.env("SSL_CERT_FILE", &ca_path);
        cmd.env("REQUESTS_CA_BUNDLE", &ca_path);
    }
    hide_console(&mut cmd);

    let output = cmd.output().await?;
    if !output.status.success() {
        anyhow::bail!("visionos fast-path failed");
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let urls: Vec<String> = stdout
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with("https://") || l.starts_with("http://"))
        .map(str::to_string)
        .collect();
    if urls.is_empty() {
        anyhow::bail!("visionos fast-path returned no URLs");
    }

    let video_url = urls[0].clone();
    let audio_url = urls.get(1).cloned();

    Ok(StreamInfo {
        video_url,
        audio_url,
        title: String::new(),
        channel_name: String::new(),
        channel_id: String::new(),
        duration_secs: None,
        description: String::new(),
        upload_date: String::new(),
        thumbnail_url: String::new(),
        audio_only: quality.is_audio_only(),
    })
}

async fn ytdlp_search(query: &str, ytdlp_path: &str, limit: usize) -> Result<Vec<VideoItem>> {
    let target = format!("ytsearch{limit}:{query}");
    ytdlp_flat_playlist(&target, ytdlp_path, limit).await
}

async fn ytdlp_flat_playlist(target: &str, ytdlp_path: &str, limit: usize) -> Result<Vec<VideoItem>> {
    let bin = if ytdlp_path.trim().is_empty() {
        "yt-dlp"
    } else {
        ytdlp_path.trim()
    };
    let mut cmd = Command::new(bin);
    #[cfg(target_os = "windows")]
    cmd.args(["--compat-options", "no-certifi"]);
    cmd.args([
        "--flat-playlist",
        "--dump-single-json",
        "--no-warnings",
        "--playlist-end",
        &limit.to_string(),
        target,
    ]);
    if let Some(ca_path) = crate::certs::ensure_system_ca_bundle() {
        cmd.env("SSL_CERT_FILE", &ca_path);
        cmd.env("REQUESTS_CA_BUNDLE", &ca_path);
    }
    hide_console(&mut cmd);

    let output = cmd.output().await?;
    if !output.status.success() {
        anyhow::bail!("yt-dlp flat-playlist a échoué");
    }
    let val: Value = serde_json::from_slice(&output.stdout)?;
    let mut items = Vec::new();
    if let Some(entries) = val.get("entries").and_then(|v| v.as_array()) {
        for e in entries {
            let id = match e.get("id").and_then(|v| v.as_str()) {
                Some(id) if !id.is_empty() => id.to_string(),
                _ => continue,
            };
            let title = e
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("Sans titre")
                .to_string();
            let channel_name = e
                .get("channel")
                .or_else(|| e.get("uploader"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let channel_id = e
                .get("channel_id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let duration_secs = e.get("duration").and_then(|v| v.as_f64());
            let duration_text = duration_secs.map(format_duration).unwrap_or_default();
            let views_text = e
                .get("view_count")
                .and_then(|v| v.as_u64())
                .map(format_views)
                .unwrap_or_default();
            let thumbnail_url = format!("https://i.ytimg.com/vi/{id}/mqdefault.jpg");

            items.push(VideoItem {
                id,
                title,
                channel_name,
                channel_id,
                duration_text,
                duration_secs,
                views_text,
                published_text: String::new(),
                thumbnail_url,
                channel_avatar_url: String::new(),
                description: String::new(),
            });
        }
    }
    Ok(items)
}

pub async fn fetch_subscriptions_feed(
    client: &Client,
    subscriptions: &[Subscription],
) -> Vec<VideoItem> {
    let sem = Arc::new(Semaphore::new(8));
    let mut handles = Vec::with_capacity(subscriptions.len());

    for sub in subscriptions {
        let client = client.clone();
        let sem = sem.clone();
        let channel_id = sub.channel_id.clone();
        let channel_name = sub.channel_name.clone();
        handles.push(tokio::spawn(async move {
            let _permit = sem.acquire_owned().await.ok()?;
            fetch_channel_rss(&client, &channel_id, &channel_name)
                .await
                .ok()
        }));
    }

    let mut all = Vec::new();
    for h in handles {
        if let Ok(Some(items)) = h.await {
            all.extend(items);
        }
    }

    all.sort_by(|a, b| b.published_text.cmp(&a.published_text));
    for item in &mut all {
        if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(&item.published_text) {
            item.published_text = dt.format("%d/%m/%Y").to_string();
        }
    }
    all.truncate(150);
    all
}

pub async fn fetch_channel_rss(
    client: &Client,
    channel_id: &str,
    fallback_name: &str,
) -> Result<Vec<VideoItem>> {
    let url = format!("https://www.youtube.com/feeds/videos.xml?channel_id={channel_id}");
    let xml = client
        .get(&url)
        .timeout(Duration::from_secs(10))
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    parse_youtube_rss(&xml, channel_id, fallback_name)
}

pub fn parse_youtube_rss(
    xml: &str,
    fallback_channel_id: &str,
    fallback_channel_name: &str,
) -> Result<Vec<VideoItem>> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut items = Vec::new();

    let mut feed_author = fallback_channel_name.to_string();
    let mut in_entry = false;
    let mut in_author = false;
    let mut current_tag = String::new();

    let mut video_id = String::new();
    let mut title = String::new();
    let mut author_name = String::new();
    let mut channel_id = String::new();
    let mut published = String::new();
    let mut thumbnail = String::new();
    let mut views_text = String::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_string();
                match name.as_str() {
                    "entry" => {
                        in_entry = true;
                        video_id.clear();
                        title.clear();
                        author_name.clear();
                        channel_id.clear();
                        published.clear();
                        thumbnail.clear();
                        views_text.clear();
                    }
                    "author" => in_author = true,
                    "media:statistics" => {
                        for attr in e.attributes().flatten() {
                            if attr.key.as_ref() == b"views" {
                                if let Ok(v) = attr.unescape_value() {
                                    if let Ok(n) = v.parse::<u64>() {
                                        views_text = format_views(n);
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
                current_tag = name;
            }
            Ok(Event::Empty(ref e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_string();
                if in_entry && name == "media:thumbnail" {
                    for attr in e.attributes().flatten() {
                        if attr.key.as_ref() == b"url" {
                            if let Ok(v) = attr.unescape_value() {
                                thumbnail = v.into_owned();
                            }
                        }
                    }
                } else if in_entry && name == "media:statistics" {
                    for attr in e.attributes().flatten() {
                        if attr.key.as_ref() == b"views" {
                            if let Ok(v) = attr.unescape_value() {
                                if let Ok(n) = v.parse::<u64>() {
                                    views_text = format_views(n);
                                }
                            }
                        }
                    }
                }
            }
            Ok(Event::Text(e)) => {
                let text = e.unescape().unwrap_or_default().into_owned();
                if in_entry {
                    match current_tag.as_str() {
                        "yt:videoId" => video_id = text,
                        "yt:channelId" => channel_id = text,
                        "title" => title = text,
                        "name" if in_author => author_name = text,
                        "published" => published = text,
                        _ => {}
                    }
                } else if current_tag == "name" && in_author && feed_author.is_empty() {
                    feed_author = text;
                }
            }
            Ok(Event::End(ref e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_string();
                if name == "author" {
                    in_author = false;
                } else if name == "entry" && in_entry {
                    in_entry = false;
                    if !video_id.is_empty() {
                        let cid = if channel_id.is_empty() {
                            fallback_channel_id.to_string()
                        } else {
                            channel_id.clone()
                        };
                        let cname = if author_name.is_empty() {
                            feed_author.clone()
                        } else {
                            author_name.clone()
                        };
                        let thumb = if thumbnail.is_empty() {
                            format!("https://i.ytimg.com/vi/{video_id}/mqdefault.jpg")
                        } else {
                            thumbnail.clone()
                        };
                        items.push(VideoItem {
                            id: video_id.clone(),
                            title: title.clone(),
                            channel_name: cname,
                            channel_id: cid,
                            duration_text: String::new(),
                            duration_secs: None,
                            views_text: views_text.clone(),
                            published_text: published.clone(),
                            thumbnail_url: thumb,
                            channel_avatar_url: String::new(),
                            description: String::new(),
                        });
                    }
                }
                current_tag.clear();
            }
            Ok(Event::Eof) => break,
            Err(err) => return Err(err.into()),
            _ => {}
        }
        buf.clear();
    }

    Ok(items)
}

pub async fn resolve_channel(client: &Client, input: &str) -> Result<(String, String)> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        anyhow::bail!("Veuillez saisir un identifiant, un @handle ou une URL YouTube.");
    }

    if trimmed.starts_with("UC") && trimmed.len() >= 20 && !trimmed.contains('/') {
        let name = fetch_channel_rss(client, trimmed, trimmed)
            .await
            .ok()
            .and_then(|v| v.first().map(|i| i.channel_name.clone()))
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| trimmed.to_string());
        return Ok((trimmed.to_string(), name));
    }

    if let Some(id) = extract_channel_id_from_url(trimmed) {
        let name = fetch_channel_rss(client, &id, &id)
            .await
            .ok()
            .and_then(|v| v.first().map(|i| i.channel_name.clone()))
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| id.clone());
        return Ok((id, name));
    }

    let url = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else if trimmed.starts_with('@') {
        format!("https://www.youtube.com/{trimmed}")
    } else {
        format!("https://www.youtube.com/@{trimmed}")
    };

    let html = client
        .get(&url)
        .header("Accept-Language", "fr-FR,fr;q=0.9,en;q=0.8")
        .send()
        .await?
        .text()
        .await?;

    let id = extract_between(&html, "\"externalId\":\"", "\"")
        .or_else(|| extract_between(&html, "channel_id=", "\""))
        .or_else(|| extract_between(&html, "https://www.youtube.com/channel/", "\""))
        .filter(|s| s.starts_with("UC") && s.len() >= 20)
        .ok_or_else(|| anyhow!("Impossible de résoudre l'identifiant de la chaîne depuis '{trimmed}'."))?;

    let name = extract_between(&html, "<meta property=\"og:title\" content=\"", "\"")
        .or_else(|| extract_between(&html, "<title>", " - YouTube</title>"))
        .map(|s| decode_html_entities(&s))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| trimmed.to_string());

    Ok((id, name))
}

fn extract_between(haystack: &str, start: &str, end: &str) -> Option<String> {
    let idx = haystack.find(start)?;
    let rest = &haystack[idx + start.len()..];
    let end_idx = rest.find(end)?;
    Some(rest[..end_idx].to_string())
}

fn decode_html_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}

pub fn extract_continuation_token(root: &Value) -> Option<String> {
    walk_continuation(root)
}

fn walk_continuation(val: &Value) -> Option<String> {
    match val {
        Value::Object(map) => {
            if let Some(cont) = map.get("continuationItemRenderer") {
                if let Some(tok) = cont
                    .pointer("/continuationEndpoint/continuationCommand/token")
                    .and_then(|v| v.as_str())
                {
                    if !tok.is_empty() {
                        return Some(tok.to_string());
                    }
                }
            }
            if let Some(tok) = map
                .get("continuationCommand")
                .and_then(|c| c.get("token"))
                .and_then(|v| v.as_str())
            {
                if !tok.is_empty() {
                    return Some(tok.to_string());
                }
            }
            for v in map.values() {
                if let Some(found) = walk_continuation(v) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(arr) => arr.iter().rev().find_map(walk_continuation),
        _ => None,
    }
}

pub fn extract_videos_from_json(root: &Value, max_items: usize) -> Vec<VideoItem> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    walk_videos(root, &mut out, &mut seen, max_items);
    out
}

fn walk_videos(val: &Value, out: &mut Vec<VideoItem>, seen: &mut HashSet<String>, max_items: usize) {
    if out.len() >= max_items {
        return;
    }
    match val {
        Value::Object(map) => {
            for key in ["videoRenderer", "compactVideoRenderer", "gridVideoRenderer"] {
                if let Some(renderer) = map.get(key) {
                    if let Some(item) = parse_video_renderer(renderer) {
                        if seen.insert(item.id.clone()) {
                            out.push(item);
                            if out.len() >= max_items {
                                return;
                            }
                        }
                    }
                }
            }
            if let Some(lockup) = map.get("lockupViewModel") {
                if let Some(item) = parse_lockup_view_model(lockup) {
                    if seen.insert(item.id.clone()) {
                        out.push(item);
                        if out.len() >= max_items {
                            return;
                        }
                    }
                }
            }
            for v in map.values() {
                walk_videos(v, out, seen, max_items);
                if out.len() >= max_items {
                    return;
                }
            }
        }
        Value::Array(arr) => {
            for item in arr {
                walk_videos(item, out, seen, max_items);
                if out.len() >= max_items {
                    return;
                }
            }
        }
        _ => {}
    }
}

fn parse_lockup_view_model(l: &Value) -> Option<VideoItem> {
    if let Some(ct) = l.get("contentType").and_then(|v| v.as_str()) {
        let up = ct.to_uppercase();
        if up.contains("PLAYLIST") || up.contains("CHANNEL") || up.contains("PODCAST") {
            return None;
        }
    }

    let id = l
        .get("contentId")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            l.pointer("/rendererContext/commandContext/onTap/innertubeCommand/watchEndpoint/videoId")
                .and_then(|v| v.as_str())
        })?
        .to_string();

    if id.len() != 11 {
        return None;
    }

    let title = l
        .pointer("/metadata/lockupMetadataViewModel/title/content")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if title.is_empty() {
        return None;
    }

    let thumbnail_url = l
        .pointer("/contentImage/thumbnailViewModel/image/sources")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.last())
        .and_then(|s| s.get("url"))
        .and_then(|u| u.as_str())
        .map(str::to_string)
        .unwrap_or_else(|| format!("https://i.ytimg.com/vi/{id}/mqdefault.jpg"));

    let duration_text = find_badge_text(l.pointer("/contentImage/thumbnailViewModel/overlays"))
        .unwrap_or_default();
    let duration_secs = parse_duration_text(&duration_text);

    let mut channel_name = String::new();
    let mut views_text = String::new();
    let mut published_text = String::new();

    if let Some(rows) = l
        .pointer("/metadata/lockupMetadataViewModel/metadata/contentMetadataViewModel/metadataRows")
        .and_then(|v| v.as_array())
    {
        if let Some(r0) = rows.first() {
            if let Some(parts) = r0.get("metadataParts").and_then(|v| v.as_array()) {
                if let Some(p0) = parts.first() {
                    channel_name = p0
                        .pointer("/text/content")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                }
            }
        }
        if let Some(r1) = rows.get(1) {
            if let Some(parts) = r1.get("metadataParts").and_then(|v| v.as_array()) {
                if let Some(p0) = parts.first() {
                    views_text = p0
                        .pointer("/text/content")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                }
                if let Some(p1) = parts.get(1) {
                    published_text = p1
                        .pointer("/text/content")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                }
            }
        }
    }

    let channel_id = l
        .pointer("/metadata/lockupMetadataViewModel/image/decoratedAvatarViewModel/rendererContext/commandContext/onTap/innertubeCommand/browseEndpoint/browseId")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    let channel_avatar_url = l
        .pointer("/metadata/lockupMetadataViewModel/image/decoratedAvatarViewModel/avatar/avatarViewModel/image/sources")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.last())
        .and_then(|s| s.get("url"))
        .and_then(|u| u.as_str())
        .unwrap_or("")
        .to_string();

    Some(VideoItem {
        id,
        title,
        channel_name,
        channel_id,
        duration_text,
        duration_secs,
        views_text,
        published_text,
        thumbnail_url,
        channel_avatar_url,
        description: String::new(),
    })
}

fn find_badge_text(val: Option<&Value>) -> Option<String> {
    let val = val?;
    match val {
        Value::Object(map) => {
            if let Some(badge) = map.get("thumbnailBadgeViewModel") {
                if let Some(t) = badge.get("text").and_then(|v| v.as_str()) {
                    if !t.is_empty() {
                        return Some(t.to_string());
                    }
                }
            }
            for v in map.values() {
                if let Some(found) = find_badge_text(Some(v)) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(arr) => arr.iter().find_map(|i| find_badge_text(Some(i))),
        _ => None,
    }
}

fn parse_video_renderer(r: &Value) -> Option<VideoItem> {
    let id = r.get("videoId")?.as_str()?.to_string();
    if id.is_empty() {
        return None;
    }
    let title = text_from_runs(r.get("title"));
    if title.is_empty() {
        return None;
    }

    let channel_obj = r
        .get("ownerText")
        .or_else(|| r.get("longBylineText"))
        .or_else(|| r.get("shortBylineText"));
    let channel_name = text_from_runs(channel_obj);
    let channel_id = channel_obj
        .and_then(|c| c.pointer("/runs/0/navigationEndpoint/browseEndpoint/browseId"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    let duration_text = text_from_runs(r.get("lengthText"));
    let duration_secs = parse_duration_text(&duration_text);

    let views_text = {
        let s = text_from_runs(r.get("shortViewCountText"));
        if !s.is_empty() {
            s
        } else {
            text_from_runs(r.get("viewCountText"))
        }
    };
    let published_text = text_from_runs(r.get("publishedTimeText"));
    let thumbnail_url = r
        .pointer("/thumbnail/thumbnails")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.last())
        .and_then(|t| t.get("url"))
        .and_then(|u| u.as_str())
        .map(str::to_string)
        .unwrap_or_else(|| format!("https://i.ytimg.com/vi/{id}/mqdefault.jpg"));

    let channel_avatar_url = r
        .pointer("/channelThumbnailSupportedRenderers/channelThumbnailWithLinkRenderer/thumbnail/thumbnails")
        .or_else(|| r.pointer("/channelThumbnail/thumbnails"))
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.last())
        .and_then(|t| t.get("url"))
        .and_then(|u| u.as_str())
        .unwrap_or("")
        .to_string();

    Some(VideoItem {
        id,
        title,
        channel_name,
        channel_id,
        duration_text,
        duration_secs,
        views_text,
        published_text,
        thumbnail_url,
        channel_avatar_url,
        description: String::new(),
    })
}

fn text_from_runs(val: Option<&Value>) -> String {
    let Some(val) = val else {
        return String::new();
    };
    if let Some(simple) = val.get("simpleText").and_then(|v| v.as_str()) {
        return simple.to_string();
    }
    if let Some(content) = val.get("content").and_then(|v| v.as_str()) {
        return content.to_string();
    }
    if let Some(runs) = val.get("runs").and_then(|v| v.as_array()) {
        let mut s = String::new();
        for run in runs {
            if let Some(t) = run.get("text").and_then(|v| v.as_str()) {
                s.push_str(t);
            }
        }
        return s;
    }
    String::new()
}

pub fn parse_duration_text(text: &str) -> Option<f64> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parts: Vec<f64> = trimmed
        .split(':')
        .map(|p| p.trim().parse::<f64>().ok())
        .collect::<Option<Vec<_>>>()?;
    match parts.as_slice() {
        [s] => Some(*s),
        [m, s] => Some(m * 60.0 + s),
        [h, m, s] => Some(h * 3600.0 + m * 60.0 + s),
        _ => None,
    }
}

pub fn format_duration(secs: f64) -> String {
    let total = secs.max(0.0).floor() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

pub fn format_views(views: u64) -> String {
    if views >= 1_000_000 {
        format!("{:.1} M vues", views as f64 / 1_000_000.0)
    } else if views >= 1_000 {
        format!("{:.0} k vues", views as f64 / 1_000.0)
    } else {
        format!("{views} vues")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_youtube_rss_feed() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns:yt="http://www.youtube.com/xml/schemas/2015" xmlns:media="http://search.yahoo.com/mrss/">
  <author><name>Rust Channel</name></author>
  <entry>
    <yt:videoId>dQw4w9WgXcQ</yt:videoId>
    <yt:channelId>UC_x5XG1OV2P6uZZ5FSM9Ttw</yt:channelId>
    <title>Vidéo test Rust</title>
    <author><name>Rust Channel</name></author>
    <published>2026-12-20T12:00:00+00:00</published>
    <media:group>
      <media:thumbnail url="https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg" />
      <media:community>
        <media:statistics views="42000" />
      </media:community>
    </media:group>
  </entry>
</feed>"#;

        let items = parse_youtube_rss(xml, "UC_fallback", "Fallback").unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, "dQw4w9WgXcQ");
        assert_eq!(items[0].title, "Vidéo test Rust");
        assert_eq!(items[0].channel_id, "UC_x5XG1OV2P6uZZ5FSM9Ttw");
        assert_eq!(items[0].views_text, "42 k vues");
    }

    #[test]
    fn parses_innertube_video_renderers() {
        let json: Value = serde_json::json!({
            "contents": {
                "items": [
                    {
                        "videoRenderer": {
                            "videoId": "abc123XYZ00",
                            "title": { "runs": [{ "text": "Découvrir egui en Rust" }] },
                            "ownerText": {
                                "runs": [{
                                    "text": "Ferris Dev",
                                    "navigationEndpoint": {
                                        "browseEndpoint": { "browseId": "UC1234567890123456789012" }
                                    }
                                }]
                            },
                            "lengthText": { "simpleText": "12:34" },
                            "shortViewCountText": { "simpleText": "15 k vues" },
                            "publishedTimeText": { "simpleText": "il y a 2 jours" },
                            "channelThumbnailSupportedRenderers": {
                                "channelThumbnailWithLinkRenderer": {
                                    "thumbnail": {
                                        "thumbnails": [{ "url": "https://yt3.ggpht.com/avatar_vr.jpg" }]
                                    }
                                }
                            }
                        }
                    }
                ]
            }
        });

        let items = extract_videos_from_json(&json, 10);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, "abc123XYZ00");
        assert_eq!(items[0].title, "Découvrir egui en Rust");
        assert_eq!(items[0].duration_secs, Some(754.0));
        assert_eq!(items[0].channel_id, "UC1234567890123456789012");
        assert_eq!(items[0].channel_avatar_url, "https://yt3.ggpht.com/avatar_vr.jpg");
    }

    #[test]
    fn parses_lockup_view_model_and_continuation() {
        let json: Value = serde_json::json!({
            "results": [
                {
                    "lockupViewModel": {
                        "contentId": "7eInvwz7m7U",
                        "contentType": "LOCKUP_CONTENT_TYPE_VIDEO",
                        "contentImage": {
                            "thumbnailViewModel": {
                                "image": {
                                    "sources": [
                                        { "url": "https://i.ytimg.com/vi/7eInvwz7m7U/hqdefault.jpg" }
                                    ]
                                },
                                "overlays": [
                                    {
                                        "thumbnailBottomOverlayViewModel": {
                                            "badges": [
                                                { "thumbnailBadgeViewModel": { "text": "4:33:15" } }
                                            ]
                                        }
                                    }
                                ]
                            }
                        },
                        "metadata": {
                            "lockupMetadataViewModel": {
                                "title": { "content": "RUST Full Course" },
                                "image": {
                                    "decoratedAvatarViewModel": {
                                        "avatar": {
                                            "avatarViewModel": {
                                                "image": {
                                                    "sources": [{ "url": "https://yt3.ggpht.com/avatar_lockup.jpg" }]
                                                }
                                            }
                                        },
                                        "rendererContext": {
                                            "commandContext": {
                                                "onTap": {
                                                    "innertubeCommand": {
                                                        "browseEndpoint": { "browseId": "UCabcdefghijklmnopqrstuv" }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                },
                                "metadata": {
                                    "contentMetadataViewModel": {
                                        "metadataRows": [
                                            { "metadataParts": [{ "text": { "content": "Cloud X Berry" } }] },
                                            { "metadataParts": [
                                                { "text": { "content": "62 k vues" } },
                                                { "text": { "content": "il y a 9 jours" } }
                                            ]}
                                        ]
                                    }
                                }
                            }
                        }
                    }
                },
                {
                    "continuationItemRenderer": {
                        "continuationEndpoint": {
                            "continuationCommand": { "token": "NEXT_PAGE_TOKEN_123" }
                        }
                    }
                }
            ]
        });

        let items = extract_videos_from_json(&json, 10);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, "7eInvwz7m7U");
        assert_eq!(items[0].title, "RUST Full Course");
        assert_eq!(items[0].channel_name, "Cloud X Berry");
        assert_eq!(items[0].channel_id, "UCabcdefghijklmnopqrstuv");
        assert_eq!(items[0].channel_avatar_url, "https://yt3.ggpht.com/avatar_lockup.jpg");
        assert_eq!(items[0].duration_text, "4:33:15");
        assert_eq!(items[0].views_text, "62 k vues");
        assert_eq!(items[0].published_text, "il y a 9 jours");
        assert_eq!(
            extract_continuation_token(&json).as_deref(),
            Some("NEXT_PAGE_TOKEN_123")
        );
    }

    #[test]
    fn extracts_m3u8_audio_with_null_acodec() {
        let json: Value = serde_json::json!({
            "requested_formats": [
                {
                    "format_id": "616",
                    "vcodec": "vp09.00.40.08",
                    "acodec": "none",
                    "url": "https://example.com/video.m3u8"
                },
                {
                    "format_id": "234",
                    "vcodec": "none",
                    "acodec": null,
                    "url": "https://example.com/audio.m3u8"
                }
            ]
        });
        let (v, a) = extract_stream_urls(&json).unwrap();
        assert_eq!(v, "https://example.com/video.m3u8");
        assert_eq!(a.as_deref(), Some("https://example.com/audio.m3u8"));
    }

    #[test]
    fn formats_durations() {
        assert_eq!(format_duration(65.0), "1:05");
        assert_eq!(format_duration(3661.0), "1:01:01");
        assert_eq!(parse_duration_text("1:02:03"), Some(3723.0));
    }
}
