use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use reqwest::Client;
use std::collections::{HashMap, HashSet};
use tokio::runtime::Handle;
use tokio::sync::mpsc;

const MAX_CACHED_TEXTURES: usize = 120;
const MAX_CACHED_AVATARS: usize = 120;
const MAX_THUMB_W: u32 = 360;
const MAX_THUMB_H: u32 = 202;
const AVATAR_SIZE: u32 = 48;

struct DecodedImage {
    url: String,
    is_avatar: bool,
    image: ColorImage,
}

struct LruCache<V> {
    entries: HashMap<String, (V, u64)>,
    tick: u64,
    max_entries: usize,
}

impl<V> LruCache<V> {
    fn new(max_entries: usize) -> Self {
        Self {
            entries: HashMap::new(),
            tick: 0,
            max_entries,
        }
    }

    fn next_tick(&mut self) -> u64 {
        self.tick = self.tick.wrapping_add(1);
        self.tick
    }

    fn get(&mut self, key: &str) -> Option<&V> {
        let t = self.next_tick();
        if let Some((_, last_used)) = self.entries.get_mut(key) {
            *last_used = t;
            return self.entries.get(key).map(|(v, _)| v);
        }
        None
    }

    fn insert(&mut self, key: String, value: V) {
        let t = self.next_tick();
        self.entries.insert(key, (value, t));
        while self.entries.len() > self.max_entries {
            if let Some(oldest_key) = self
                .entries
                .iter()
                .min_by_key(|(_, (_, last_used))| *last_used)
                .map(|(k, _)| k.clone())
            {
                self.entries.remove(&oldest_key);
            } else {
                break;
            }
        }
    }

    fn clear(&mut self) {
        self.entries.clear();
    }
}

pub struct ThumbnailCache {
    textures: LruCache<TextureHandle>,
    avatars: LruCache<TextureHandle>,
    in_flight: HashSet<String>,
    failed: HashSet<String>,
    tx: mpsc::Sender<DecodedImage>,
    rx: mpsc::Receiver<DecodedImage>,
    fail_tx: mpsc::Sender<String>,
    fail_rx: mpsc::Receiver<String>,
    client: Client,
    rt: Handle,
}

impl ThumbnailCache {
    pub fn new(client: Client, rt: Handle) -> Self {
        let (tx, rx) = mpsc::channel(32);
        let (fail_tx, fail_rx) = mpsc::channel(32);
        Self {
            textures: LruCache::new(MAX_CACHED_TEXTURES),
            avatars: LruCache::new(MAX_CACHED_AVATARS),
            in_flight: HashSet::new(),
            failed: HashSet::new(),
            tx,
            rx,
            fail_tx,
            fail_rx,
            client,
            rt,
        }
    }

    pub fn poll(&mut self, ctx: &egui::Context) {
        let mut uploaded = false;
        while let Ok(decoded) = self.rx.try_recv() {
            self.in_flight.remove(&decoded.url);
            let tex = ctx.load_texture(&decoded.url, decoded.image, TextureOptions::LINEAR);
            if decoded.is_avatar {
                self.avatars.insert(decoded.url, tex);
            } else {
                self.textures.insert(decoded.url, tex);
            }
            uploaded = true;
        }
        while let Ok(url) = self.fail_rx.try_recv() {
            self.in_flight.remove(&url);
            self.failed.insert(url);
        }
        if uploaded {
            ctx.request_repaint();
        }
    }

    pub fn get_or_load(&mut self, url: &str) -> Option<egui::TextureId> {
        if url.is_empty() {
            return None;
        }
        if let Some(tex) = self.textures.get(url) {
            return Some(tex.id());
        }
        self.spawn_fetch(url, false);
        None
    }

    pub fn get_or_load_avatar(&mut self, url: &str) -> Option<egui::TextureId> {
        if url.is_empty() {
            return None;
        }
        if let Some(tex) = self.avatars.get(url) {
            return Some(tex.id());
        }
        self.spawn_fetch(url, true);
        None
    }

    fn spawn_fetch(&mut self, url: &str, is_avatar: bool) {
        if self.in_flight.contains(url) || self.failed.contains(url) {
            return;
        }
        self.in_flight.insert(url.to_string());
        let url_owned = url.to_string();
        let client = self.client.clone();
        let tx = self.tx.clone();
        let fail_tx = self.fail_tx.clone();

        self.rt.spawn(async move {
            match fetch_and_decode(&client, &url_owned, is_avatar).await {
                Some(image) => {
                    let _ = tx
                        .send(DecodedImage {
                            url: url_owned,
                            is_avatar,
                            image,
                        })
                        .await;
                }
                None => {
                    let _ = fail_tx.send(url_owned).await;
                }
            }
        });
    }

    pub fn clear(&mut self) {
        self.textures.clear();
        self.avatars.clear();
        self.failed.clear();
    }
}

async fn fetch_and_decode(client: &Client, url: &str, is_avatar: bool) -> Option<ColorImage> {
    let bytes = client
        .get(url)
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?
        .bytes()
        .await
        .ok()?;
    tokio::task::spawn_blocking(move || {
        let img = image::load_from_memory(&bytes).ok()?;
        if is_avatar {
            let resized = img.resize_to_fill(
                AVATAR_SIZE,
                AVATAR_SIZE,
                image::imageops::FilterType::Triangle,
            );
            let mut rgba = resized.to_rgba8();
            let c = AVATAR_SIZE as f32 * 0.5;
            let r = c - 0.5;
            for (x, y, px) in rgba.enumerate_pixels_mut() {
                let dx = x as f32 + 0.5 - c;
                let dy = y as f32 + 0.5 - c;
                let dist = (dx * dx + dy * dy).sqrt();
                if dist > r + 0.5 {
                    px.0[3] = 0;
                } else if dist > r - 0.5 {
                    let alpha = (r + 0.5 - dist).clamp(0.0, 1.0);
                    px.0[3] = (px.0[3] as f32 * alpha) as u8;
                }
            }
            let size = [rgba.width() as usize, rgba.height() as usize];
            Some(ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
        } else {
            let resized = if img.width() > MAX_THUMB_W || img.height() > MAX_THUMB_H {
                img.thumbnail(MAX_THUMB_W, MAX_THUMB_H)
            } else {
                img
            };
            let rgba = resized.to_rgba8();
            let size = [rgba.width() as usize, rgba.height() as usize];
            Some(ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
        }
    })
    .await
    .ok()
    .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lru_evicts_least_recently_used_not_visible_entries() {
        let mut cache: LruCache<u32> = LruCache::new(3);
        cache.insert("a".into(), 1);
        cache.insert("b".into(), 2);
        cache.insert("c".into(), 3);
        // "a" redevient récemment utilisé (visible)
        assert_eq!(cache.get("a"), Some(&1));
        // L'ajout de "d" doit évincer "b" (le moins récemment utilisé), pas "a"
        cache.insert("d".into(), 4);
        assert_eq!(cache.get("a"), Some(&1));
        assert_eq!(cache.get("b"), None);
        assert_eq!(cache.get("c"), Some(&3));
        assert_eq!(cache.get("d"), Some(&4));
    }
}
