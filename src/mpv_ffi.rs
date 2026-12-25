#![allow(dead_code)]

use anyhow::{anyhow, Result};
use libloading::{Library, Symbol};
use std::ffi::{c_char, c_double, c_int, c_void, CStr, CString};
use std::path::{Path, PathBuf};

#[repr(C)]
pub struct MpvHandle {
    _private: [u8; 0],
}

#[repr(C)]
pub struct MpvRenderContext {
    _private: [u8; 0],
}

pub type MpvFormat = c_int;
pub const MPV_FORMAT_NONE: MpvFormat = 0;
pub const MPV_FORMAT_STRING: MpvFormat = 1;
pub const MPV_FORMAT_OSD_STRING: MpvFormat = 2;
pub const MPV_FORMAT_FLAG: MpvFormat = 3;
pub const MPV_FORMAT_INT64: MpvFormat = 4;
pub const MPV_FORMAT_DOUBLE: MpvFormat = 5;

pub type MpvRenderParamType = c_int;
pub const MPV_RENDER_PARAM_INVALID: MpvRenderParamType = 0;
pub const MPV_RENDER_PARAM_API_TYPE: MpvRenderParamType = 1;
pub const MPV_RENDER_PARAM_OPENGL_INIT_PARAMS: MpvRenderParamType = 2;
pub const MPV_RENDER_PARAM_OPENGL_FBO: MpvRenderParamType = 3;
pub const MPV_RENDER_PARAM_FLIP_Y: MpvRenderParamType = 4;
pub const MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME: MpvRenderParamType = 14;

pub const MPV_RENDER_UPDATE_FRAME: u64 = 1;
pub const MPV_RENDER_API_TYPE_OPENGL: &[u8] = b"opengl\0";

pub const MPV_EVENT_NONE: c_int = 0;
pub const MPV_EVENT_SHUTDOWN: c_int = 1;
pub const MPV_EVENT_END_FILE: c_int = 7;
pub const MPV_EVENT_FILE_LOADED: c_int = 8;

#[repr(C)]
pub struct MpvRenderParam {
    pub type_: MpvRenderParamType,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct MpvOpenglInitParams {
    pub get_proc_address:
        Option<unsafe extern "C" fn(ctx: *mut c_void, name: *const c_char) -> *mut c_void>,
    pub get_proc_address_ctx: *mut c_void,
}

#[repr(C)]
pub struct MpvOpenglFbo {
    pub fbo: c_int,
    pub w: c_int,
    pub h: c_int,
    pub internal_format: c_int,
}

#[repr(C)]
pub struct MpvEvent {
    pub event_id: c_int,
    pub error: c_int,
    pub reply_userdata: u64,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct MpvEventEndFile {
    pub reason: c_int,
    pub error: c_int,
    pub playlist_entry_id: i64,
    pub playlist_insert_id: i64,
    pub playlist_insert_num_entries: c_int,
}

pub const MPV_END_FILE_REASON_EOF: c_int = 0;
pub const MPV_END_FILE_REASON_STOP: c_int = 2;
pub const MPV_END_FILE_REASON_QUIT: c_int = 3;
pub const MPV_END_FILE_REASON_ERROR: c_int = 4;

type FnMpvCreate = unsafe extern "C" fn() -> *mut MpvHandle;
type FnMpvInitialize = unsafe extern "C" fn(ctx: *mut MpvHandle) -> c_int;
type FnMpvTerminateDestroy = unsafe extern "C" fn(ctx: *mut MpvHandle);
type FnMpvSetOptionString =
    unsafe extern "C" fn(ctx: *mut MpvHandle, name: *const c_char, data: *const c_char) -> c_int;
type FnMpvCommand = unsafe extern "C" fn(ctx: *mut MpvHandle, args: *const *const c_char) -> c_int;
type FnMpvCommandAsync =
    unsafe extern "C" fn(ctx: *mut MpvHandle, reply_userdata: u64, args: *const *const c_char) -> c_int;
type FnMpvSetPropertyString =
    unsafe extern "C" fn(ctx: *mut MpvHandle, name: *const c_char, data: *const c_char) -> c_int;
type FnMpvSetProperty = unsafe extern "C" fn(
    ctx: *mut MpvHandle,
    name: *const c_char,
    format: MpvFormat,
    data: *mut c_void,
) -> c_int;
type FnMpvGetProperty = unsafe extern "C" fn(
    ctx: *mut MpvHandle,
    name: *const c_char,
    format: MpvFormat,
    data: *mut c_void,
) -> c_int;
type FnMpvGetPropertyString =
    unsafe extern "C" fn(ctx: *mut MpvHandle, name: *const c_char) -> *mut c_char;
type FnMpvFree = unsafe extern "C" fn(data: *mut c_void);
type FnMpvErrorString = unsafe extern "C" fn(error: c_int) -> *const c_char;
type FnMpvWaitEvent = unsafe extern "C" fn(ctx: *mut MpvHandle, timeout: c_double) -> *mut MpvEvent;
type FnMpvClientApiVersion = unsafe extern "C" fn() -> u64;

type FnMpvRenderContextCreate = unsafe extern "C" fn(
    res: *mut *mut MpvRenderContext,
    mpv: *mut MpvHandle,
    params: *mut MpvRenderParam,
) -> c_int;
type FnMpvRenderContextSetUpdateCallback = unsafe extern "C" fn(
    ctx: *mut MpvRenderContext,
    callback: Option<unsafe extern "C" fn(cb_ctx: *mut c_void)>,
    callback_ctx: *mut c_void,
);
type FnMpvRenderContextUpdate = unsafe extern "C" fn(ctx: *mut MpvRenderContext) -> u64;
type FnMpvRenderContextRender =
    unsafe extern "C" fn(ctx: *mut MpvRenderContext, params: *mut MpvRenderParam) -> c_int;
type FnMpvRenderContextReportSwap = unsafe extern "C" fn(ctx: *mut MpvRenderContext);
type FnMpvRenderContextFree = unsafe extern "C" fn(ctx: *mut MpvRenderContext);

pub struct MpvLib {
    _lib: Library,
    pub loaded_path: String,
    pub client_api_version: FnMpvClientApiVersion,
    pub create: FnMpvCreate,
    pub initialize: FnMpvInitialize,
    pub terminate_destroy: FnMpvTerminateDestroy,
    pub set_option_string: FnMpvSetOptionString,
    pub command: FnMpvCommand,
    pub command_async: FnMpvCommandAsync,
    pub set_property_string: FnMpvSetPropertyString,
    pub set_property: FnMpvSetProperty,
    pub get_property: FnMpvGetProperty,
    pub get_property_string: FnMpvGetPropertyString,
    pub free: FnMpvFree,
    pub error_string: FnMpvErrorString,
    pub wait_event: FnMpvWaitEvent,
    pub render_context_create: FnMpvRenderContextCreate,
    pub render_context_set_update_callback: FnMpvRenderContextSetUpdateCallback,
    pub render_context_update: FnMpvRenderContextUpdate,
    pub render_context_render: FnMpvRenderContextRender,
    pub render_context_report_swap: FnMpvRenderContextReportSwap,
    pub render_context_free: FnMpvRenderContextFree,
}

impl MpvLib {
    pub fn load(custom_path: Option<&str>) -> Result<Self> {
        let candidates = candidate_paths(custom_path);
        let mut errors = Vec::new();

        for candidate in candidates {
            let display = candidate.clone();
            match unsafe { Library::new(&candidate) } {
                Ok(lib) => {
                    return unsafe { Self::from_library(lib, display) };
                }
                Err(err) => {
                    errors.push(format!("{display}: {err}"));
                }
            }
        }

        Err(anyhow!(
            "Impossible de charger libmpv. Chemins testés :\n{}",
            errors.join("\n")
        ))
    }

    unsafe fn from_library(lib: Library, loaded_path: String) -> Result<Self> {
        macro_rules! load_sym {
            ($name:literal, $ty:ty) => {{
                let sym: Symbol<$ty> = lib
                    .get($name)
                    .map_err(|e| anyhow!("Symbole manquant dans libmpv ({}): {e}", String::from_utf8_lossy($name)))?;
                *sym
            }};
        }

        Ok(Self {
            loaded_path,
            client_api_version: load_sym!(b"mpv_client_api_version\0", FnMpvClientApiVersion),
            create: load_sym!(b"mpv_create\0", FnMpvCreate),
            initialize: load_sym!(b"mpv_initialize\0", FnMpvInitialize),
            terminate_destroy: load_sym!(b"mpv_terminate_destroy\0", FnMpvTerminateDestroy),
            set_option_string: load_sym!(b"mpv_set_option_string\0", FnMpvSetOptionString),
            command: load_sym!(b"mpv_command\0", FnMpvCommand),
            command_async: load_sym!(b"mpv_command_async\0", FnMpvCommandAsync),
            set_property_string: load_sym!(b"mpv_set_property_string\0", FnMpvSetPropertyString),
            set_property: load_sym!(b"mpv_set_property\0", FnMpvSetProperty),
            get_property: load_sym!(b"mpv_get_property\0", FnMpvGetProperty),
            get_property_string: load_sym!(b"mpv_get_property_string\0", FnMpvGetPropertyString),
            free: load_sym!(b"mpv_free\0", FnMpvFree),
            error_string: load_sym!(b"mpv_error_string\0", FnMpvErrorString),
            wait_event: load_sym!(b"mpv_wait_event\0", FnMpvWaitEvent),
            render_context_create: load_sym!(
                b"mpv_render_context_create\0",
                FnMpvRenderContextCreate
            ),
            render_context_set_update_callback: load_sym!(
                b"mpv_render_context_set_update_callback\0",
                FnMpvRenderContextSetUpdateCallback
            ),
            render_context_update: load_sym!(
                b"mpv_render_context_update\0",
                FnMpvRenderContextUpdate
            ),
            render_context_render: load_sym!(
                b"mpv_render_context_render\0",
                FnMpvRenderContextRender
            ),
            render_context_report_swap: load_sym!(
                b"mpv_render_context_report_swap\0",
                FnMpvRenderContextReportSwap
            ),
            render_context_free: load_sym!(b"mpv_render_context_free\0", FnMpvRenderContextFree),
            _lib: lib,
        })
    }

    pub fn api_version_string(&self) -> String {
        let v = unsafe { (self.client_api_version)() };
        format!("{}.{}", v >> 16, v & 0xFFFF)
    }

    pub fn err_str(&self, code: c_int) -> String {
        unsafe {
            let ptr = (self.error_string)(code);
            if ptr.is_null() {
                format!("erreur mpv {code}")
            } else {
                CStr::from_ptr(ptr).to_string_lossy().into_owned()
            }
        }
    }

    pub fn set_opt(&self, handle: *mut MpvHandle, name: &str, value: &str) -> Result<()> {
        let c_name = CString::new(name)?;
        let c_val = CString::new(value)?;
        let ret = unsafe { (self.set_option_string)(handle, c_name.as_ptr(), c_val.as_ptr()) };
        if ret < 0 {
            Err(anyhow!("mpv set_option({name}={value}): {}", self.err_str(ret)))
        } else {
            Ok(())
        }
    }

    pub fn set_prop_str(&self, handle: *mut MpvHandle, name: &str, value: &str) -> Result<()> {
        let c_name = CString::new(name)?;
        let c_val = CString::new(value)?;
        let ret = unsafe { (self.set_property_string)(handle, c_name.as_ptr(), c_val.as_ptr()) };
        if ret < 0 {
            Err(anyhow!("mpv set_property({name}={value}): {}", self.err_str(ret)))
        } else {
            Ok(())
        }
    }

    pub fn set_prop_flag(&self, handle: *mut MpvHandle, name: &str, value: bool) -> Result<()> {
        let c_name = CString::new(name)?;
        let mut flag: c_int = if value { 1 } else { 0 };
        let ret = unsafe {
            (self.set_property)(
                handle,
                c_name.as_ptr(),
                MPV_FORMAT_FLAG,
                (&mut flag as *mut c_int).cast(),
            )
        };
        if ret < 0 {
            Err(anyhow!("mpv set_prop_flag({name}={value}): {}", self.err_str(ret)))
        } else {
            Ok(())
        }
    }

    pub fn set_prop_double(&self, handle: *mut MpvHandle, name: &str, value: f64) -> Result<()> {
        let c_name = CString::new(name)?;
        let mut v: c_double = value;
        let ret = unsafe {
            (self.set_property)(
                handle,
                c_name.as_ptr(),
                MPV_FORMAT_DOUBLE,
                (&mut v as *mut c_double).cast(),
            )
        };
        if ret < 0 {
            Err(anyhow!("mpv set_prop_double({name}={value}): {}", self.err_str(ret)))
        } else {
            Ok(())
        }
    }

    pub fn get_prop_flag(&self, handle: *mut MpvHandle, name: &str) -> Option<bool> {
        let c_name = CString::new(name).ok()?;
        let mut flag: c_int = 0;
        let ret = unsafe {
            (self.get_property)(
                handle,
                c_name.as_ptr(),
                MPV_FORMAT_FLAG,
                (&mut flag as *mut c_int).cast(),
            )
        };
        if ret >= 0 {
            Some(flag != 0)
        } else {
            None
        }
    }

    pub fn get_prop_double(&self, handle: *mut MpvHandle, name: &str) -> Option<f64> {
        let c_name = CString::new(name).ok()?;
        let mut v: c_double = 0.0;
        let ret = unsafe {
            (self.get_property)(
                handle,
                c_name.as_ptr(),
                MPV_FORMAT_DOUBLE,
                (&mut v as *mut c_double).cast(),
            )
        };
        if ret >= 0 {
            Some(v)
        } else {
            None
        }
    }

    pub fn get_prop_string(&self, handle: *mut MpvHandle, name: &str) -> Option<String> {
        let c_name = CString::new(name).ok()?;
        unsafe {
            let ptr = (self.get_property_string)(handle, c_name.as_ptr());
            if ptr.is_null() {
                None
            } else {
                let s = CStr::from_ptr(ptr).to_string_lossy().into_owned();
                (self.free)(ptr.cast());
                Some(s)
            }
        }
    }

    pub fn command_strings(&self, handle: *mut MpvHandle, args: &[&str]) -> Result<()> {
        let c_args: Vec<CString> = args
            .iter()
            .map(|a| CString::new(*a))
            .collect::<std::result::Result<_, _>>()?;
        let mut ptrs: Vec<*const c_char> = c_args.iter().map(|s| s.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        let ret = unsafe { (self.command)(handle, ptrs.as_ptr()) };
        if ret < 0 {
            Err(anyhow!("mpv command({args:?}): {}", self.err_str(ret)))
        } else {
            Ok(())
        }
    }

    pub fn command_strings_async(&self, handle: *mut MpvHandle, args: &[&str]) -> Result<()> {
        let c_args: Vec<CString> = args
            .iter()
            .map(|a| CString::new(*a))
            .collect::<std::result::Result<_, _>>()?;
        let mut ptrs: Vec<*const c_char> = c_args.iter().map(|s| s.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        let ret = unsafe { (self.command_async)(handle, 0, ptrs.as_ptr()) };
        if ret < 0 {
            Err(anyhow!("mpv command_async({args:?}): {}", self.err_str(ret)))
        } else {
            Ok(())
        }
    }
}

fn candidate_paths(custom_path: Option<&str>) -> Vec<String> {
    let mut paths = Vec::new();

    if let Some(p) = custom_path {
        let trimmed = p.trim();
        if !trimmed.is_empty() {
            paths.push(trimmed.to_string());
        }
    }

    #[cfg(target_os = "windows")]
    let names = &["libmpv-2.dll", "mpv-2.dll"];
    #[cfg(target_os = "linux")]
    let names = &["libmpv.so.2", "libmpv.so"];
    #[cfg(target_os = "macos")]
    let names = &["libmpv.2.dylib", "libmpv.dylib"];

    if let Ok(exe_path) = std::env::current_exe() {
        if let Some(exe_dir) = exe_path.parent() {
            for name in names {
                let direct = exe_dir.join(name);
                if direct.exists() {
                    paths.push(direct.to_string_lossy().into_owned());
                }
                let sub = exe_dir.join("libs").join(name);
                if sub.exists() {
                    paths.push(sub.to_string_lossy().into_owned());
                }
            }
        }
    }

    for name in names {
        let rel = PathBuf::from("libs").join(name);
        if rel.exists() {
            paths.push(rel.to_string_lossy().into_owned());
        }
    }

    for name in names {
        if !Path::new(name).is_absolute() {
            paths.push((*name).to_string());
        }
    }

    paths
}

#[cfg(target_os = "windows")]
pub unsafe extern "C" fn gl_get_proc_address(
    _ctx: *mut c_void,
    name: *const c_char,
) -> *mut c_void {
    use std::sync::OnceLock;
    use windows_sys::Win32::Graphics::OpenGL::wglGetProcAddress;
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};

    if name.is_null() {
        return std::ptr::null_mut();
    }

    let addr = wglGetProcAddress(name.cast::<u8>());
    if let Some(p) = addr {
        let v = p as usize;
        if v != 0 && v != 1 && v != 2 && v != 3 && v != usize::MAX {
            return p as *mut c_void;
        }
    }

    static OPENGL32: OnceLock<usize> = OnceLock::new();
    let module = *OPENGL32.get_or_init(|| {
        let mod_name = b"opengl32.dll\0";
        GetModuleHandleA(mod_name.as_ptr()) as usize
    });

    if module != 0 {
        if let Some(p) = GetProcAddress(module as _, name.cast::<u8>()) {
            return p as *mut c_void;
        }
    }

    std::ptr::null_mut()
}

#[cfg(not(target_os = "windows"))]
pub unsafe extern "C" fn gl_get_proc_address(
    _ctx: *mut c_void,
    name: *const c_char,
) -> *mut c_void {
    let _ = name;
    std::ptr::null_mut()
}
