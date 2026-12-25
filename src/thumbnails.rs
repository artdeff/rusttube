use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use reqwest::Client;
use std::collections::{HashMap, HashSet, VecDeque};
use tokio::runtime::Handle;
use tokio::sync::mpsc;

const MAX_CACHED_TEXTURES: usize = 150;
const MAX_THUMB_W: u32 = 360;
const MAX_THUMB_H: u32 = 202;

struct DecodedThumb {
    url: String,
    image: ColorImage,
}

pub struct ThumbnailCache {
    textures: HashMap<String, TextureHandle>,
    order: VecDeque<String>,
    in_flight: HashSet<String>,
    failed: HashSet<String>,
    tx: mpsc::Sender<DecodedThumb>,
    rx: mpsc::Receiver<DecodedThumb>,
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
            let tex = ctx.load_texture(
                &decoded.url,
                decoded.image,
                TextureOptions::LINEAR,
            );
            self.insert(decoded.url, tex);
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
        if self.in_flight.contains(url) || self.failed.contains(url) {
            return None;
        }

        self.in_flight.insert(url.to_string());
        let url_owned = url.to_string();
        let client = self.client.clone();
        let tx = self.tx.clone();
        let fail_tx = self.fail_tx.clone();

        self.rt.spawn(async move {
            match fetch_and_decode(&client, &url_owned).await {
                Some(image) => {
                    let _ = tx.send(DecodedThumb { url: url_owned, image }).await;
                }
                None => {
                    let _ = fail_tx.send(url_owned).await;
                }
            }
        });

        None
    }

    pub fn clear(&mut self) {
        self.textures.clear();
        self.order.clear();
        self.failed.clear();
    }

    fn insert(&mut self, url: String, handle: TextureHandle) {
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
}

async fn fetch_and_decode(client: &Client, url: &str) -> Option<ColorImage> {
    let bytes = client.get(url).send().await.ok()?.error_for_status().ok()?.bytes().await.ok()?;
    tokio::task::spawn_blocking(move || {
        let img = image::load_from_memory(&bytes).ok()?;
        let resized = if img.width() > MAX_THUMB_W || img.height() > MAX_THUMB_H {
            img.thumbnail(MAX_THUMB_W, MAX_THUMB_H)
        } else {
            img
        };
        let rgba = resized.to_rgba8();
        let size = [rgba.width() as usize, rgba.height() as usize];
        Some(ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
    })
    .await
    .ok()
    .flatten()
}
