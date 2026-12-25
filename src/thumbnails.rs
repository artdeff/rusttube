use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use reqwest::Client;
use std::collections::{HashMap, HashSet, VecDeque};
use tokio::runtime::Handle;
use tokio::sync::mpsc;

const MAX_CACHED_TEXTURES: usize = 48;
const MAX_CACHED_AVATARS: usize = 80;
const MAX_THUMB_W: u32 = 360;
const MAX_THUMB_H: u32 = 202;
const AVATAR_SIZE: u32 = 48;

struct DecodedImage {
    url: String,
    is_avatar: bool,
    image: ColorImage,
}

pub struct ThumbnailCache {
    textures: HashMap<String, TextureHandle>,
    order: VecDeque<String>,
    avatars: HashMap<String, TextureHandle>,
    avatar_order: VecDeque<String>,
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
            textures: HashMap::new(),
            order: VecDeque::new(),
            avatars: HashMap::new(),
            avatar_order: VecDeque::new(),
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
                self.insert_avatar(decoded.url, tex);
            } else {
                self.insert_thumb(decoded.url, tex);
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
        self.order.clear();
        self.avatars.clear();
        self.avatar_order.clear();
        self.failed.clear();
    }

    fn insert_thumb(&mut self, url: String, handle: TextureHandle) {
        if self.textures.contains_key(&url) {
            self.order.retain(|u| u != &url);
        }
        self.order.push_back(url.clone());
        self.textures.insert(url, handle);

        while self.order.len() > MAX_CACHED_TEXTURES {
            if let Some(oldest) = self.order.pop_front() {
                self.textures.remove(&oldest);
            }
        }
    }

    fn insert_avatar(&mut self, url: String, handle: TextureHandle) {
        if self.avatars.contains_key(&url) {
            self.avatar_order.retain(|u| u != &url);
        }
        self.avatar_order.push_back(url.clone());
        self.avatars.insert(url, handle);

        while self.avatar_order.len() > MAX_CACHED_AVATARS {
            if let Some(oldest) = self.avatar_order.pop_front() {
                self.avatars.remove(&oldest);
            }
        }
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
