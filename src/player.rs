use anyhow::{anyhow, Result};
use eframe::egui::{self, PaintCallback};
use eframe::egui_glow;
use eframe::glow::{self, HasContext};
use std::ffi::{c_int, c_void};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use crate::models::StreamInfo;
use crate::mpv_ffi::{
    gl_get_proc_address, MpvEventEndFile, MpvHandle, MpvLib, MpvOpenglFbo, MpvOpenglInitParams,
    MpvRenderContext, MpvRenderParam, MPV_END_FILE_REASON_EOF, MPV_END_FILE_REASON_ERROR,
    MPV_EVENT_END_FILE, MPV_EVENT_FILE_LOADED, MPV_EVENT_NONE, MPV_RENDER_API_TYPE_OPENGL,
    MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME, MPV_RENDER_PARAM_FLIP_Y, MPV_RENDER_PARAM_INVALID,
    MPV_RENDER_PARAM_OPENGL_FBO, MPV_RENDER_PARAM_OPENGL_INIT_PARAMS, MPV_RENDER_UPDATE_FRAME,
};

#[derive(Debug, Clone, Default)]
pub struct PlayerSnapshot {
    pub has_media: bool,
    pub is_audio_only: bool,
    pub paused: bool,
    pub position_secs: f64,
    pub duration_secs: f64,
    pub cache_end_secs: f64,
    pub volume: f64,
    pub muted: bool,
    pub speed: f64,
    pub eof_reached: bool,
    pub last_error: Option<String>,
}

struct UpdateCallbackCtx {
    needs_render: Arc<AtomicBool>,
    egui_ctx: egui::Context,
}

unsafe extern "C" fn on_mpv_render_update(cb_ctx: *mut c_void) {
    if cb_ctx.is_null() {
        return;
    }
    let ctx = &*(cb_ctx as *const UpdateCallbackCtx);
    ctx.needs_render.store(true, Ordering::Release);
    ctx.egui_ctx.request_repaint();
}

pub struct MpvGlState {
    lib: Arc<MpvLib>,
    handle: *mut MpvHandle,
    render_ctx: *mut MpvRenderContext,
    cb_ctx: *mut UpdateCallbackCtx,
    needs_render: Arc<AtomicBool>,
    egui_ctx: egui::Context,
    fbo: Option<glow::Framebuffer>,
    texture: Option<glow::Texture>,
    fbo_w: i32,
    fbo_h: i32,
    pub init_error: Option<String>,
}

// Accès strictement protégé par Mutex et exécuté uniquement sur le thread UI/GL.
unsafe impl Send for MpvGlState {}

impl MpvGlState {
    fn ensure_init(&mut self, gl: &glow::Context, w: i32, h: i32) -> bool {
        if self.init_error.is_some() {
            return false;
        }
        if self.render_ctx.is_null() {
            let mut api_type = MPV_RENDER_API_TYPE_OPENGL.to_vec();
            let mut gl_init = MpvOpenglInitParams {
                get_proc_address: Some(gl_get_proc_address),
                get_proc_address_ctx: std::ptr::null_mut(),
            };
            let mut params = [
                MpvRenderParam {
                    type_: crate::mpv_ffi::MPV_RENDER_PARAM_API_TYPE,
                    data: api_type.as_mut_ptr().cast(),
                },
                MpvRenderParam {
                    type_: MPV_RENDER_PARAM_OPENGL_INIT_PARAMS,
                    data: (&mut gl_init as *mut MpvOpenglInitParams).cast(),
                },
                MpvRenderParam {
                    type_: MPV_RENDER_PARAM_INVALID,
                    data: std::ptr::null_mut(),
                },
            ];

            let mut render_ctx: *mut MpvRenderContext = std::ptr::null_mut();
            let ret = unsafe {
                (self.lib.render_context_create)(&mut render_ctx, self.handle, params.as_mut_ptr())
            };
            if ret < 0 || render_ctx.is_null() {
                self.init_error = Some(format!(
                    "Échec mpv_render_context_create : {}",
                    self.lib.err_str(ret)
                ));
                return false;
            }
            self.render_ctx = render_ctx;

            let boxed = Box::new(UpdateCallbackCtx {
                needs_render: self.needs_render.clone(),
                egui_ctx: self.egui_ctx.clone(),
            });
            let raw_cb = Box::into_raw(boxed);
            self.cb_ctx = raw_cb;
            unsafe {
                (self.lib.render_context_set_update_callback)(
                    self.render_ctx,
                    Some(on_mpv_render_update),
                    raw_cb.cast(),
                );
            }
        }

        self.ensure_fbo(gl, w.max(1), h.max(1))
    }

    fn ensure_fbo(&mut self, gl: &glow::Context, w: i32, h: i32) -> bool {
        if self.fbo.is_some() && self.texture.is_some() && self.fbo_w == w && self.fbo_h == h {
            return true;
        }
        unsafe {
            if let Some(old_fbo) = self.fbo.take() {
                gl.delete_framebuffer(old_fbo);
            }
            if let Some(old_tex) = self.texture.take() {
                gl.delete_texture(old_tex);
            }

            let tex = match gl.create_texture() {
                Ok(t) => t,
                Err(e) => {
                    self.init_error = Some(format!("GL create_texture: {e}"));
                    return false;
                }
            };
            gl.bind_texture(glow::TEXTURE_2D, Some(tex));
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MIN_FILTER,
                glow::LINEAR as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MAG_FILTER,
                glow::LINEAR as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_S,
                glow::CLAMP_TO_EDGE as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_T,
                glow::CLAMP_TO_EDGE as i32,
            );
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                w,
                h,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(None),
            );
            gl.bind_texture(glow::TEXTURE_2D, None);

            let fbo = match gl.create_framebuffer() {
                Ok(f) => f,
                Err(e) => {
                    gl.delete_texture(tex);
                    self.init_error = Some(format!("GL create_framebuffer: {e}"));
                    return false;
                }
            };
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(tex),
                0,
            );
            let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            if status != glow::FRAMEBUFFER_COMPLETE {
                gl.delete_framebuffer(fbo);
                gl.delete_texture(tex);
                self.init_error = Some(format!("FBO incomplet : 0x{status:x}"));
                return false;
            }

            self.texture = Some(tex);
            self.fbo = Some(fbo);
            self.fbo_w = w;
            self.fbo_h = h;
            true
        }
    }

    fn render_and_blit(&mut self, info: &egui::PaintCallbackInfo, painter: &egui_glow::Painter) {
        let gl = painter.gl();
        let vp = info.viewport_in_pixels();
        let clip = info.clip_rect_in_pixels();
        let w = vp.width_px.max(1);
        let h = vp.height_px.max(1);
        let size_changed = self.fbo_w != w || self.fbo_h != h;

        if !self.ensure_init(gl, w, h) {
            return;
        }

        let want_update = self.needs_render.swap(false, Ordering::AcqRel) || size_changed;
        let flags = if !self.render_ctx.is_null() {
            unsafe { (self.lib.render_context_update)(self.render_ctx) }
        } else {
            0
        };

        let target_fbo = self.fbo.expect("FBO initialized");
        let target_fbo_id = target_fbo.0.get() as c_int;

        if want_update || (flags & MPV_RENDER_UPDATE_FRAME) != 0 {
            let mut mpv_fbo = MpvOpenglFbo {
                fbo: target_fbo_id,
                w,
                h,
                internal_format: glow::RGBA8 as c_int,
            };
            let mut flip_y: c_int = 1;
            let mut block: c_int = 0;
            let mut params = [
                MpvRenderParam {
                    type_: MPV_RENDER_PARAM_OPENGL_FBO,
                    data: (&mut mpv_fbo as *mut MpvOpenglFbo).cast(),
                },
                MpvRenderParam {
                    type_: MPV_RENDER_PARAM_FLIP_Y,
                    data: (&mut flip_y as *mut c_int).cast(),
                },
                MpvRenderParam {
                    type_: MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME,
                    data: (&mut block as *mut c_int).cast(),
                },
                MpvRenderParam {
                    type_: MPV_RENDER_PARAM_INVALID,
                    data: std::ptr::null_mut(),
                },
            ];
            unsafe {
                let _ = (self.lib.render_context_render)(self.render_ctx, params.as_mut_ptr());
                (self.lib.render_context_report_swap)(self.render_ctx);
            }
        }

        let dst_fbo = painter.intermediate_fbo();
        unsafe {
            let was_srgb = gl.is_enabled(glow::FRAMEBUFFER_SRGB);
            let was_scissor = gl.is_enabled(glow::SCISSOR_TEST);

            gl.disable(glow::FRAMEBUFFER_SRGB);
            gl.enable(glow::SCISSOR_TEST);
            gl.scissor(clip.left_px, clip.from_bottom_px, clip.width_px, clip.height_px);

            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(target_fbo));
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, dst_fbo);
            gl.blit_framebuffer(
                0,
                0,
                self.fbo_w,
                self.fbo_h,
                vp.left_px,
                vp.from_bottom_px,
                vp.left_px + vp.width_px,
                vp.from_bottom_px + vp.height_px,
                glow::COLOR_BUFFER_BIT,
                glow::LINEAR,
            );

            gl.bind_framebuffer(glow::FRAMEBUFFER, dst_fbo);
            gl.active_texture(glow::TEXTURE0);
            if !was_scissor {
                gl.disable(glow::SCISSOR_TEST);
            }
            if was_srgb {
                gl.enable(glow::FRAMEBUFFER_SRGB);
            }
        }
    }

    pub fn destroy(&mut self, gl: Option<&glow::Context>) {
        if !self.render_ctx.is_null() {
            unsafe {
                (self.lib.render_context_set_update_callback)(
                    self.render_ctx,
                    None,
                    std::ptr::null_mut(),
                );
                (self.lib.render_context_free)(self.render_ctx);
            }
            self.render_ctx = std::ptr::null_mut();
        }
        if !self.cb_ctx.is_null() {
            unsafe {
                drop(Box::from_raw(self.cb_ctx));
            }
            self.cb_ctx = std::ptr::null_mut();
        }
        if let Some(gl) = gl {
            unsafe {
                if let Some(fbo) = self.fbo.take() {
                    gl.delete_framebuffer(fbo);
                }
                if let Some(tex) = self.texture.take() {
                    gl.delete_texture(tex);
                }
            }
        }
    }
}

pub struct VideoPlayer {
    lib: Option<Arc<MpvLib>>,
    handle: *mut MpvHandle,
    gl_state: Option<Arc<Mutex<MpvGlState>>>,
    pub available_error: Option<String>,
    pub loaded_lib_path: String,
    pub mpv_api_version: String,
    has_media: bool,
    is_audio_only: bool,
    last_error: Option<String>,
    current_speed: f64,
    pending_audio_url: Option<String>,
    pending_seek_secs: Option<f64>,
}

unsafe impl Send for VideoPlayer {}

impl VideoPlayer {
    pub fn new(
        egui_ctx: egui::Context,
        custom_libmpv_path: Option<&str>,
        hwdec_enabled: bool,
        initial_volume: f64,
    ) -> Self {
        match Self::try_init(egui_ctx, custom_libmpv_path, hwdec_enabled, initial_volume) {
            Ok(player) => player,
            Err(err) => Self {
                lib: None,
                handle: std::ptr::null_mut(),
                gl_state: None,
                available_error: Some(err.to_string()),
                loaded_lib_path: String::new(),
                mpv_api_version: String::new(),
                has_media: false,
                is_audio_only: false,
                last_error: Some(err.to_string()),
                current_speed: 1.0,
                pending_audio_url: None,
                pending_seek_secs: None,
            },
        }
    }

    fn try_init(
        egui_ctx: egui::Context,
        custom_libmpv_path: Option<&str>,
        hwdec_enabled: bool,
        initial_volume: f64,
    ) -> Result<Self> {
        let lib = Arc::new(MpvLib::load(custom_libmpv_path)?);
        let api_version = lib.api_version_string();
        let loaded_path = lib.loaded_path.clone();

        let handle = unsafe { (lib.create)() };
        if handle.is_null() {
            return Err(anyhow!("mpv_create() a retourné NULL"));
        }

        // Options optimisées faible consommation CPU & RAM
        let hwdec = if hwdec_enabled { "auto-safe" } else { "no" };
        let _ = lib.set_opt(handle, "vo", "libmpv");
        let _ = lib.set_opt(handle, "hwdec", hwdec);
        let _ = lib.set_opt(handle, "cache", "yes");
        let _ = lib.set_opt(handle, "demuxer-max-bytes", "12MiB");
        let _ = lib.set_opt(handle, "demuxer-max-back-bytes", "4MiB");
        let _ = lib.set_opt(handle, "cache-secs", "12");
        let _ = lib.set_opt(handle, "vd-lavc-threads", "2");
        let _ = lib.set_opt(handle, "audio-display", "no");
        let _ = lib.set_opt(handle, "ytdl", "no");
        let _ = lib.set_opt(handle, "keep-open", "yes");
        let _ = lib.set_opt(handle, "video-sync", "audio");
        let _ = lib.set_opt(handle, "terminal", "no");
        let _ = lib.set_opt(handle, "osc", "no");
        let _ = lib.set_opt(handle, "osd-level", "0");
        if let Some(ca_path) = crate::certs::ensure_system_ca_bundle() {
            let _ = lib.set_opt(handle, "tls-ca-file", &ca_path.to_string_lossy());
        }

        let init_ret = unsafe { (lib.initialize)(handle) };
        if init_ret < 0 {
            let err_msg = lib.err_str(init_ret);
            unsafe { (lib.terminate_destroy)(handle) };
            return Err(anyhow!("mpv_initialize() : {err_msg}"));
        }

        let _ = lib.set_prop_double(handle, "volume", initial_volume.clamp(0.0, 150.0));

        let gl_state = Arc::new(Mutex::new(MpvGlState {
            lib: lib.clone(),
            handle,
            render_ctx: std::ptr::null_mut(),
            cb_ctx: std::ptr::null_mut(),
            needs_render: Arc::new(AtomicBool::new(false)),
            egui_ctx,
            fbo: None,
            texture: None,
            fbo_w: 0,
            fbo_h: 0,
            init_error: None,
        }));

        Ok(Self {
            lib: Some(lib),
            handle,
            gl_state: Some(gl_state),
            available_error: None,
            loaded_lib_path: loaded_path,
            mpv_api_version: api_version,
            has_media: false,
            is_audio_only: false,
            last_error: None,
            current_speed: 1.0,
            pending_audio_url: None,
            pending_seek_secs: None,
        })
    }

    pub fn is_available(&self) -> bool {
        self.lib.is_some() && !self.handle.is_null()
    }

    pub fn set_hwdec(&self, enabled: bool) {
        if let Some(lib) = &self.lib {
            let val = if enabled { "auto-safe" } else { "no" };
            let _ = lib.set_prop_str(self.handle, "hwdec", val);
        }
    }

    pub fn load_stream(&mut self, stream: &StreamInfo, start_at_secs: Option<f64>) {
        let Some(lib) = &self.lib else {
            self.last_error = self.available_error.clone();
            return;
        };

        self.last_error = None;
        self.is_audio_only = stream.audio_only;
        self.pending_audio_url = stream.audio_url.clone();
        self.pending_seek_secs = start_at_secs.filter(|s| *s > 2.0);

        let _ = lib.set_prop_str(self.handle, "audio-files", "");
        let _ = lib.set_prop_str(
            self.handle,
            "vid",
            if stream.audio_only { "no" } else { "auto" },
        );
        let _ = lib.set_prop_str(self.handle, "aid", "auto");

        if let Err(e) = lib.command_strings_async(self.handle, &["loadfile", &stream.video_url, "replace"]) {
            self.last_error = Some(e.to_string());
            self.pending_audio_url = None;
            return;
        }

        let _ = lib.set_prop_flag(self.handle, "pause", false);
        let _ = lib.set_prop_double(self.handle, "speed", self.current_speed);
        self.has_media = true;
    }

    pub fn toggle_pause(&self) {
        if let Some(lib) = &self.lib {
            let paused = lib.get_prop_flag(self.handle, "pause").unwrap_or(false);
            let _ = lib.set_prop_flag(self.handle, "pause", !paused);
        }
    }

    #[allow(dead_code)]
    pub fn set_pause(&self, paused: bool) {
        if let Some(lib) = &self.lib {
            let _ = lib.set_prop_flag(self.handle, "pause", paused);
        }
    }

    pub fn seek_absolute(&self, secs: f64) {
        if let Some(lib) = &self.lib {
            let s = format!("{:.2}", secs.max(0.0));
            let _ = lib.command_strings_async(self.handle, &["seek", &s, "absolute"]);
        }
    }

    pub fn seek_relative(&self, delta: f64) {
        if let Some(lib) = &self.lib {
            let s = format!("{delta:.2}");
            let _ = lib.command_strings_async(self.handle, &["seek", &s, "relative"]);
        }
    }

    pub fn set_volume(&self, volume: f64) {
        if let Some(lib) = &self.lib {
            let _ = lib.set_prop_double(self.handle, "volume", volume.clamp(0.0, 150.0));
        }
    }

    pub fn set_mute(&self, muted: bool) {
        if let Some(lib) = &self.lib {
            let _ = lib.set_prop_flag(self.handle, "mute", muted);
        }
    }

    pub fn set_speed(&mut self, speed: f64) {
        let clamped = speed.clamp(0.25, 3.0);
        self.current_speed = clamped;
        if let Some(lib) = &self.lib {
            let _ = lib.set_prop_double(self.handle, "speed", clamped);
        }
    }

    #[allow(dead_code)]
    pub fn stop(&mut self) {
        if let Some(lib) = &self.lib {
            let _ = lib.command_strings_async(self.handle, &["stop"]);
        }
        self.has_media = false;
        self.is_audio_only = false;
        self.pending_audio_url = None;
        self.pending_seek_secs = None;
    }

    pub fn poll_state(&mut self) -> PlayerSnapshot {
        let Some(lib) = &self.lib else {
            return PlayerSnapshot {
                last_error: self.available_error.clone(),
                ..Default::default()
            };
        };

        let mut eof_reached = false;
        let mut file_loaded = false;
        loop {
            let ev_ptr = unsafe { (lib.wait_event)(self.handle, 0.0) };
            if ev_ptr.is_null() {
                break;
            }
            let ev = unsafe { &*ev_ptr };
            if ev.event_id == MPV_EVENT_NONE {
                break;
            }
            if ev.event_id == MPV_EVENT_FILE_LOADED {
                file_loaded = true;
            } else if ev.event_id == MPV_EVENT_END_FILE && !ev.data.is_null() {
                let end = unsafe { &*(ev.data as *const MpvEventEndFile) };
                if end.reason == MPV_END_FILE_REASON_EOF {
                    eof_reached = true;
                } else if end.reason == MPV_END_FILE_REASON_ERROR {
                    self.last_error = Some(format!(
                        "Erreur de lecture mpv : {}",
                        lib.err_str(end.error)
                    ));
                }
            }
        }

        if file_loaded {
            if let Some(audio_url) = self.pending_audio_url.take() {
                let _ = lib.command_strings_async(self.handle, &["audio-add", &audio_url, "select"]);
            }
            if let Some(start) = self.pending_seek_secs.take() {
                let s = format!("{:.2}", start.max(0.0));
                let _ = lib.command_strings_async(self.handle, &["seek", &s, "absolute"]);
            }
            let _ = lib.set_prop_double(self.handle, "speed", self.current_speed);
            let _ = lib.set_prop_flag(self.handle, "pause", false);
        }

        let paused = lib.get_prop_flag(self.handle, "pause").unwrap_or(false);
        let position_secs = lib.get_prop_double(self.handle, "time-pos").unwrap_or(0.0);
        let duration_secs = lib.get_prop_double(self.handle, "duration").unwrap_or(0.0);
        let cache_end_secs = lib
            .get_prop_double(self.handle, "demuxer-cache-time")
            .unwrap_or(0.0);
        let volume = lib.get_prop_double(self.handle, "volume").unwrap_or(85.0);
        let muted = lib.get_prop_flag(self.handle, "mute").unwrap_or(false);
        let speed = lib
            .get_prop_double(self.handle, "speed")
            .unwrap_or(self.current_speed);
        if !eof_reached {
            eof_reached = lib.get_prop_flag(self.handle, "eof-reached").unwrap_or(false);
        }

        if let Some(gl_state) = &self.gl_state {
            if let Ok(st) = gl_state.lock() {
                if let Some(err) = &st.init_error {
                    self.last_error = Some(err.clone());
                }
            }
        }

        PlayerSnapshot {
            has_media: self.has_media,
            is_audio_only: self.is_audio_only,
            paused,
            position_secs,
            duration_secs,
            cache_end_secs,
            volume,
            muted,
            speed,
            eof_reached,
            last_error: self.last_error.clone(),
        }
    }

    pub fn paint_video(&self, ui: &mut egui::Ui, rect: egui::Rect) {
        let Some(gl_state) = &self.gl_state else {
            ui.painter().rect_filled(rect, 0.0, egui::Color32::BLACK);
            return;
        };
        let state = gl_state.clone();
        let callback = PaintCallback {
            rect,
            callback: Arc::new(egui_glow::CallbackFn::new(move |info, painter| {
                if let Ok(mut st) = state.lock() {
                    st.render_and_blit(&info, painter);
                }
            })),
        };
        ui.painter().add(callback);
    }

    pub fn destroy(&mut self, gl: Option<&glow::Context>) {
        if let Some(gl_state) = self.gl_state.take() {
            if let Ok(mut st) = gl_state.lock() {
                st.destroy(gl);
            }
        }
        if let Some(lib) = self.lib.take() {
            if !self.handle.is_null() {
                unsafe {
                    (lib.terminate_destroy)(self.handle);
                }
                self.handle = std::ptr::null_mut();
            }
        }
    }
}

impl Drop for VideoPlayer {
    fn drop(&mut self) {
        self.destroy(None);
    }
}

/// Test headless de chargement et d'initialisation de libmpv (pour `--self-test`).
pub fn self_test_libmpv(custom_path: Option<&str>) -> Result<String> {
    let lib = MpvLib::load(custom_path)?;
    let api_ver = lib.api_version_string();
    let handle = unsafe { (lib.create)() };
    if handle.is_null() {
        return Err(anyhow!("mpv_create() a retourné NULL"));
    }
    let _ = lib.set_opt(handle, "vo", "null");
    let _ = lib.set_opt(handle, "ao", "null");
    let _ = lib.set_opt(handle, "terminal", "no");
    let ret = unsafe { (lib.initialize)(handle) };
    unsafe { (lib.terminate_destroy)(handle) };
    if ret < 0 {
        return Err(anyhow!("mpv_initialize(): {}", lib.err_str(ret)));
    }
    Ok(format!("API v{api_ver} ({})", lib.loaded_path))
}

/// Test réel de chargement d'un flux vidéo (+ audio séparé) dans libmpv (pour `--self-test`).
pub fn self_test_mpv_stream(video_url: &str, audio_url: Option<&str>) -> Result<String> {
    use std::time::{Duration, Instant};

    let lib = MpvLib::load(None)?;
    let handle = unsafe { (lib.create)() };
    if handle.is_null() {
        return Err(anyhow!("mpv_create() a retourné NULL"));
    }

    let _ = lib.set_opt(handle, "vo", "null");
    let _ = lib.set_opt(handle, "ao", "null");
    let _ = lib.set_opt(handle, "ytdl", "no");
    let _ = lib.set_opt(handle, "terminal", "no");
    if let Some(ca_path) = crate::certs::ensure_system_ca_bundle() {
        let _ = lib.set_opt(handle, "tls-ca-file", &ca_path.to_string_lossy());
    }

    let ret = unsafe { (lib.initialize)(handle) };
    if ret < 0 {
        let msg = lib.err_str(ret);
        unsafe { (lib.terminate_destroy)(handle) };
        return Err(anyhow!("mpv_initialize(): {msg}"));
    }

    let res = (|| -> Result<String> {
        lib.command_strings_async(handle, &["loadfile", video_url, "replace"])?;
        let deadline = Instant::now() + Duration::from_secs(12);
        let mut loaded = false;
        while Instant::now() < deadline {
            let ev_ptr = unsafe { (lib.wait_event)(handle, 0.1) };
            if ev_ptr.is_null() {
                continue;
            }
            let ev = unsafe { &*ev_ptr };
            if ev.event_id == MPV_EVENT_FILE_LOADED {
                loaded = true;
                break;
            } else if ev.event_id == MPV_EVENT_END_FILE && !ev.data.is_null() {
                let end = unsafe { &*(ev.data as *const MpvEventEndFile) };
                if end.reason == MPV_END_FILE_REASON_ERROR {
                    return Err(anyhow!("erreur mpv : {}", lib.err_str(end.error)));
                }
            }
        }
        if !loaded {
            return Err(anyhow!("timeout en attendant MPV_EVENT_FILE_LOADED"));
        }

        if let Some(a_url) = audio_url {
            lib.command_strings_async(handle, &["audio-add", a_url, "select"])?;
            let a_deadline = Instant::now() + Duration::from_secs(8);
            while Instant::now() < a_deadline {
                let ev_ptr = unsafe { (lib.wait_event)(handle, 0.1) };
                if !ev_ptr.is_null() {
                    let ev = unsafe { &*ev_ptr };
                    if ev.event_id == MPV_EVENT_END_FILE && !ev.data.is_null() {
                        let end = unsafe { &*(ev.data as *const MpvEventEndFile) };
                        if end.reason == MPV_END_FILE_REASON_ERROR {
                            return Err(anyhow!("erreur audio-add mpv : {}", lib.err_str(end.error)));
                        }
                    }
                }
                if lib.get_prop_string(handle, "audio-codec-name").is_some()
                    || lib.get_prop_string(handle, "audio-codec").is_some()
                {
                    break;
                }
            }
        }

        let dur = lib.get_prop_double(handle, "duration").unwrap_or(0.0);
        let vcodec = lib
            .get_prop_string(handle, "video-codec")
            .unwrap_or_else(|| "aucune".to_string());
        let acodec = lib
            .get_prop_string(handle, "audio-codec-name")
            .or_else(|| lib.get_prop_string(handle, "audio-codec"))
            .unwrap_or_else(|| "aucune".to_string());
        let tracks = lib
            .get_prop_string(handle, "track-list/count")
            .unwrap_or_else(|| "?".to_string());
        Ok(format!(
            "chargé OK (durée {:.0}s, pistes={tracks}, v={vcodec}, a={acodec})",
            dur
        ))
    })();

    unsafe { (lib.terminate_destroy)(handle) };
    res
}
