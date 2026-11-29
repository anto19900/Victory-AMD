//! Host FidelityFX upscaling, adapted from Marvisak/VIctory PR #2751
//! (GPL-3.0-or-later). Enabled explicitly and independent of DLSS.
//!
//! The AMD fork (VIctory-AMD) pins the upscaler to **AMD FSR 4.1.1**, the ML
//! upscaler of FidelityFX SDK v2.3.0, which AMD ships with an FP8 model for
//! Radeon RX 9000 (RDNA 4) and an INT8 model for Radeon RX 7000 (RDNA 3, e.g.
//! the RX 7900 XT / XTX) and RX 6000 (RDNA 2). The SDK's loader picks the
//! newest provider the card runs unless told otherwise, so every context the
//! title makes is created with an `ffxOverrideVersion` naming the 4.1.1
//! provider found at [`init`]:
//!
//! - `VICTORY_FSR_UPSCALER_VERSION`: the provider wanted (default `4.1.1`).
//!   Not offered: the newest of the same major (4.x), else the SDK's default,
//!   with a warning. `default` (or `auto`) leaves the choice to the SDK.
//! - `VICTORY_FSR_SHARPNESS`: `0` turns AMD's RCAS sharpening off, a value in
//!   (0, 1] turns it on at that strength; unset keeps what the title asks.
//! - `VICTORY_FSR_COLOR`: `linear`, `nonlinear` (gamma-encoded colour,
//!   `FFX_UPSCALE_ENABLE_NON_LINEAR_COLORSPACE`), `hdr` or `sdr` over the
//!   title's own creation flags, which are kept by default and logged. FSR 4
//!   wants linear colour; a mismatch costs quality.
//! - `VICTORY_FSR_DEBUG=1`: the SDK's own checks (`FFX_UPSCALE_ENABLE_DEBUG_
//!   CHECKING`), their messages in our log.
//! - `VICTORY_FSR_SKIP_MASKS=1`: the reactive and transparency masks are not
//!   handed over where the provider says they are optional (FSR 4 does not
//!   need them): two fewer textures to prepare on the host per upscaling.
//!
//! At creation the context's GPU memory and the resources it needs and takes
//! are asked of the SDK and logged.

use super::*;
use std::ffi::CStr;
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::{Arc, OnceLock};
use windows_sys::Win32::Foundation::FreeLibrary;
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};

const UPSCALER_DLL: &str = "amd_fidelityfx_upscaler_dx12.dll";
const GET_VERSIONS: u64 = 4;
/// `FFX_API_DESC_TYPE_OVERRIDE_VERSION` (ffx_api.h).
const OVERRIDE_VERSION: u64 = 5;
/// `FFX_API_QUERY_DESC_TYPE_GET_PROVIDER_VERSION` (ffx_api.h).
const GET_PROVIDER_VERSION: u64 = 6;
const QUERY_MEMORY_USAGE: u64 = 0x1_0009;
const NO_PROVIDER: u32 = 4;

/// `FFX_API_QUERY_DESC_TYPE_UPSCALE_GPU_MEMORY_USAGE` and `..._GET_RESOURCE_REQUIREMENTS`.
const QUERY_GPU_MEMORY: u64 = 0x1_0008;
const QUERY_RESOURCES: u64 = 0x1_000a;

// `FfxApiCreateContextUpscaleFlags` (ffx_upscale.h).
const FLAG_HDR: u32 = 1 << 0;
const FLAG_AUTO_EXPOSURE: u32 = 1 << 5;
const FLAG_DEBUG_CHECKING: u32 = 1 << 7;
const FLAG_NON_LINEAR: u32 = 1 << 8;

#[repr(C)]
struct MemoryUsage {
    total: u64,
    aliasable: u64,
}

#[repr(C)]
struct QueryMemory {
    header: Header,
    usage: *mut MemoryUsage,
}

#[repr(C)]
struct QueryResources {
    header: Header,
    required: u64,
    optional: u64,
}

const _: () = assert!(size_of::<QueryMemory>() == 24);
const _: () = assert!(size_of::<QueryResources>() == 32);

/// The title's creation flags with `VICTORY_FSR_COLOR` and `VICTORY_FSR_DEBUG` applied.
pub(super) fn creation_flags(title: u32, color: Option<&str>, debug: bool) -> u32 {
    let mut flags = title;
    match color.map(|c| c.trim().to_ascii_lowercase()) {
        Some(c) if c == "linear" => flags &= !FLAG_NON_LINEAR,
        Some(c) if c == "nonlinear" || c == "non-linear" || c == "gamma" => flags |= FLAG_NON_LINEAR,
        Some(c) if c == "hdr" => flags |= FLAG_HDR,
        Some(c) if c == "sdr" => flags &= !FLAG_HDR,
        _ => {}
    }
    if debug {
        flags |= FLAG_DEBUG_CHECKING;
    }
    flags
}

/// The flags' meanings, for the log.
fn describe_flags(flags: u32) -> String {
    const NAMES: [&str; 10] = ["hdr", "display-res-mv", "mv-jitter-cancelled", "depth-inverted", "depth-infinite", "auto-exposure", "dynamic-resolution", "debug-checking", "non-linear-colour", "debug-view"];
    let named: Vec<&str> = NAMES.iter().enumerate().filter(|(i, _)| flags & (1 << i) != 0).map(|(_, n)| *n).collect();
    if named.is_empty() { "none (linear SDR colour)".to_owned() } else { named.join(", ") }
}

/// The resources (by the dispatch's order: colour, depth, motion, exposure, reactive,
/// transparency) not to hand over: optional masks the provider does not require.
pub(super) fn skipped_inputs(required: u64, skip_masks: bool) -> [bool; 7] {
    let mut skip = [false; 7];
    if skip_masks {
        for i in [4, 5] {
            skip[i] = required & (1 << i) == 0;
        }
    }
    skip
}

/// `VICTORY_FSR_DEBUG=1`'s message callback: the SDK's warnings and errors in our log.
extern "C" fn message(kind: u32, text: *const u16) {
    if text.is_null() {
        return;
    }
    // SAFETY: the SDK passes a NUL-terminated wide string.
    let len = (0..4096).take_while(|&i| unsafe { *text.add(i) } != 0).count();
    // SAFETY: `len` characters were just read.
    let text = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, len) });
    if kind == 0 {
        tracing::error!(%text, "AMD FSR (SDK check)");
    } else {
        tracing::warn!(%text, "AMD FSR (SDK check)");
    }
}

/// The FSR upscaler this fork asks for unless `VICTORY_FSR_UPSCALER_VERSION` says otherwise.
pub(super) const WANTED_VERSION: &str = "4.1.1";

#[repr(C)]
struct ProviderOverride {
    header: Header,
    id: u64,
}

#[repr(C)]
struct ProviderVersion {
    header: Header,
    id: u64,
    name: *const std::ffi::c_char,
}

const _: () = assert!(size_of::<ProviderOverride>() == 24);
const _: () = assert!(size_of::<ProviderVersion>() == 32);

/// `VICTORY_FSR_UPSCALER_VERSION`: `Some(version)` to pin, `None` for the SDK's default.
fn wanted_version() -> Option<String> {
    match std::env::var("VICTORY_FSR_UPSCALER_VERSION") {
        Ok(v) if matches!(v.trim().to_ascii_lowercase().as_str(), "default" | "auto" | "newest") => None,
        Ok(v) if !v.trim().is_empty() => Some(v.trim().to_owned()),
        _ => Some(WANTED_VERSION.to_owned()),
    }
}

/// A version name as numbers (`"4.1.1"` -> `[4, 1, 1]`); `None` if it is not one.
fn numbers(name: &str) -> Option<Vec<u32>> {
    let parts: Option<Vec<u32>> = name.trim().split('.').map(|p| p.parse().ok()).collect();
    parts.filter(|p| !p.is_empty())
}

/// The provider to pin among those the card `offered` (id, version name) for `wanted`:
/// the exact one, else the newest of the same major version; `None`: the SDK's default.
/// The `bool` is whether it is the exact one asked for.
pub(super) fn pick_provider(wanted: &str, offered: &[(u64, String)]) -> Option<(u64, String, bool)> {
    if let Some((id, name)) = offered.iter().find(|(id, name)| *id != 0 && name.trim() == wanted.trim()) {
        return Some((*id, name.clone(), true));
    }
    let major = numbers(wanted)?.first().copied()?;
    offered
        .iter()
        .filter(|(id, _)| *id != 0)
        .filter_map(|(id, name)| Some((numbers(name)?, *id, name)))
        .filter(|(n, ..)| n.first() == Some(&major))
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, id, name)| (id, name.clone(), false))
}

/// `VICTORY_FSR_SHARPNESS`: `Some(None)` off, `Some(Some(x))` on at `x`, `None` the title's own.
fn sharpness_override() -> Option<Option<f32>> {
    static VALUE: OnceLock<Option<Option<f32>>> = OnceLock::new();
    *VALUE.get_or_init(|| {
        let v = std::env::var("VICTORY_FSR_SHARPNESS").ok()?;
        let x: f32 = v.trim().parse().ok().filter(|x: &f32| x.is_finite())?;
        Some((x > 0.0).then_some(x.min(1.0)))
    })
}

/// The FSR upscaler version that made the last context (for the start's notice and the log).
static ACTIVE_VERSION: Mutex<Option<String>> = Mutex::new(None);

/// The FSR upscaler version in use, once the title made its first context.
pub(super) fn active_version() -> Option<String> {
    ACTIVE_VERSION.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

#[repr(C)]
struct Versions {
    header: Header,
    effect: u64,
    device: *mut c_void,
    count: *mut u64,
    ids: *mut u64,
    names: *mut *const std::ffi::c_char,
}

#[repr(C)]
struct Backend {
    header: Header,
    device: *mut c_void,
}

struct Module(usize);
impl Drop for Module {
    fn drop(&mut self) {
        // SAFETY: one owned reference from LoadLibraryExW.
        unsafe { FreeLibrary(self.0 as _) };
    }
}

struct Api {
    _library: Module,
    create: Create,
    destroy: Destroy,
    configure: Call,
    query: Call,
    dispatch: Call,
    device: usize,
    /// The provider every context is made with (`ffxOverrideVersion`), and its name.
    provider: Option<(u64, String)>,
}

static API: OnceLock<Api> = OnceLock::new();

struct Context {
    handle: Mutex<usize>,
    created: Created,
    /// Inputs not handed over (`VICTORY_FSR_SKIP_MASKS`).
    skip: [bool; 7],
}

impl Drop for Context {
    fn drop(&mut self) {
        if let Some(api) = API.get() {
            let handle = *self.handle.get_mut().unwrap_or_else(|e| e.into_inner());
            let mut handle = handle as *mut c_void;
            // SAFETY: the title and any queued recording have released their reference.
            unsafe { (api.destroy)(&mut handle, null()) };
        }
    }
}

static CONTEXTS: Mutex<Option<HashMap<usize, Arc<Context>>>> = Mutex::new(None);

pub(super) fn init(dir: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    let path = std::path::absolute(dir.join(UPSCALER_DLL)).map_err(|e| e.to_string())?;
    streamline::verify_signature(&path)?;
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: a signed DLL, named by absolute path and resolved from its directory and System32.
    let module = unsafe {
        LoadLibraryExW(
            wide.as_ptr(),
            null_mut(),
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
        )
    };
    if module.is_null() {
        return Err(std::io::Error::last_os_error().to_string());
    }
    let library = Module(module as usize);
    let export = |name: &CStr| {
        // SAFETY: valid module and a nul-terminated name.
        unsafe { GetProcAddress(module, name.as_ptr().cast()) }
            .map(|f| f as *const ())
            .ok_or_else(|| format!("missing {}", name.to_string_lossy()))
    };
    let device = streamline::host_upscale_device().ok_or("no host D3D12 device")?;
    let device_ptr = windows::core::Interface::as_raw(&device);
    // SAFETY: these are the signed SDK's published entry points.
    let api = unsafe {
        Api {
            _library: library,
            create: std::mem::transmute::<*const (), Create>(export(c"ffxCreateContext")?),
            destroy: std::mem::transmute::<*const (), Destroy>(export(c"ffxDestroyContext")?),
            configure: std::mem::transmute::<*const (), Call>(export(c"ffxConfigure")?),
            query: std::mem::transmute::<*const (), Call>(export(c"ffxQuery")?),
            dispatch: std::mem::transmute::<*const (), Call>(export(c"ffxDispatch")?),
            device: device_ptr as usize,
            provider: None,
        }
    };
    let mut api = api;
    let mut count = 0;
    let mut versions = Versions {
        header: Header {
            kind: GET_VERSIONS,
            next: null_mut(),
        },
        effect: CREATE_UPSCALE,
        device: device_ptr,
        count: &mut count,
        ids: null_mut(),
        names: null_mut(),
    };
    // SAFETY: a null context enumerates providers for the live device.
    if unsafe { (api.query)(null_mut(), &mut versions.header) } != OK || count == 0 {
        return Err("the selected device exposes no PC FidelityFX upscaler".to_owned());
    }
    // The second call names them: id and version ("4.1.1", "3.1.5", "2.3.4" in SDK v2.3.0).
    let mut offered = Vec::new();
    if (1..=64).contains(&count) {
        let mut ids = vec![0u64; count as usize];
        let mut names = vec![null::<std::ffi::c_char>(); count as usize];
        versions.ids = ids.as_mut_ptr();
        versions.names = names.as_mut_ptr();
        // SAFETY: both arrays have room for `count` entries, as the query was told.
        if unsafe { (api.query)(null_mut(), &mut versions.header) } == OK {
            for (id, name) in ids.into_iter().zip(names).take((count as usize).min(64)) {
                if !name.is_null() {
                    // SAFETY: the SDK returns static, nul-terminated version names.
                    offered.push((id, unsafe { CStr::from_ptr(name) }.to_string_lossy().into_owned()));
                }
            }
        }
    }
    let names: Vec<&str> = offered.iter().map(|(_, n)| n.as_str()).collect();
    match wanted_version() {
        Some(wanted) => match pick_provider(&wanted, &offered) {
            Some((id, name, exact)) => {
                if exact {
                    tracing::info!(version = %name, offered = ?names, "AMD FSR upscaling: provider {name} pinned for every context");
                } else {
                    tracing::warn!(wanted = %wanted, version = %name, offered = ?names, "AMD FSR upscaling: the provider asked for is not offered on this card; using the newest of the same major version");
                }
                api.provider = Some((id, name));
            }
            None => tracing::warn!(wanted = %wanted, offered = ?names, "AMD FSR upscaling: no FSR {wanted} provider on this card (FSR 4 needs a Radeon RX 6000 or later and a recent driver); the SDK picks its default"),
        },
        None => tracing::info!(offered = ?names, "AMD FSR upscaling: the SDK picks the provider (VICTORY_FSR_UPSCALER_VERSION=default)"),
    }
    let _ = API.set(api);
    tracing::info!(count, dll = %path.display(), "PC FidelityFX upscaling available");
    Ok(())
}

/// The provider version a context was made with, as the SDK reports it.
fn context_version(api: &Api, context: *mut *mut c_void) -> Option<String> {
    let mut asked = ProviderVersion { header: Header { kind: GET_PROVIDER_VERSION, next: null_mut() }, id: 0, name: null() };
    // SAFETY: a live context slot and a writable version description.
    if unsafe { (api.query)(context, &mut asked.header) } != OK || asked.name.is_null() {
        return None;
    }
    // SAFETY: the query returned a static, nul-terminated name.
    Some(unsafe { CStr::from_ptr(asked.name) }.to_string_lossy().into_owned())
}

pub(super) fn active() -> bool {
    API.get().is_some()
}


pub(super) fn create(
    context: *mut *mut c_void,
    mut asked: CreateUpscale,
    memory: *const c_void,
) -> u32 {
    let Some(api) = API.get() else {
        return NO_PROVIDER;
    };
    if context.is_null() {
        return PARAMETER;
    }
    let mut backend = Backend {
        header: Header {
            kind: 2,
            next: asked.header.next,
        },
        device: api.device as *mut c_void,
    };
    // SAFETY: the immediate extension, when present, is the title's borrowed descriptor.
    if let Some(extension) = unsafe { asked.header.next.as_ref() }
        && extension.kind == 0x100_0002
    {
        backend.header.next = extension.next;
    }
    let title_flags = asked.flags;
    let debug = std::env::var("VICTORY_FSR_DEBUG").is_ok_and(|v| v.trim() == "1");
    asked.flags = creation_flags(title_flags, std::env::var("VICTORY_FSR_COLOR").ok().as_deref(), debug);
    if debug {
        asked.message = message as *const () as usize;
    }
    tracing::info!(
        title = %describe_flags(title_flags),
        used = %describe_flags(asked.flags),
        auto_exposure = asked.flags & FLAG_AUTO_EXPOSURE != 0,
        "AMD FSR upscaling: context flags (VICTORY_FSR_COLOR overrides the colour space)"
    );
    // FSR 4.1.1 (or the provider `init` picked) in front of the backend.
    let mut pinned = ProviderOverride {
        header: Header { kind: OVERRIDE_VERSION, next: &raw mut backend.header },
        id: api.provider.as_ref().map_or(0, |(id, _)| *id),
    };
    asked.header.next = if api.provider.is_some() { &raw mut pinned.header } else { &raw mut backend.header };
    // SAFETY: the SDK sees a DX12 backend and the context output for this call.
    let mut code = unsafe { (api.create)(context, &mut asked.header, memory) };
    if code != OK && api.provider.is_some() {
        // A provider the card listed but would not make at these sizes: the SDK's own choice.
        tracing::warn!(code, version = ?api.provider.as_ref().map(|(_, n)| n), "AMD FSR upscaling: the pinned provider refused the context; retrying with the SDK's default");
        asked.header.next = &raw mut backend.header;
        // SAFETY: as above.
        code = unsafe { (api.create)(context, &mut asked.header, memory) };
    }
    if code != OK || context.is_null() {
        tracing::warn!(code, render = ?asked.max_render, output = ?asked.max_output, "PC FidelityFX context creation failed");
        return code;
    }
    if let Some(version) = context_version(api, context) {
        let mut active = ACTIVE_VERSION.lock().unwrap_or_else(|e| e.into_inner());
        if active.as_deref() != Some(version.as_str()) {
            tracing::info!(version = %version, "AMD FSR upscaling: the title's upscaler runs on FSR {version}");
            streamline::note_pc_upscaler(&version);
            *active = Some(version);
        }
    }
    // SAFETY: successful creation initialized the output slot.
    let handle = unsafe { *context } as usize;
    if handle == 0 {
        return NO_PROVIDER;
    }
    // What it takes of the card and which inputs it needs.
    let mut usage = MemoryUsage { total: 0, aliasable: 0 };
    let mut memory_query = QueryMemory { header: Header { kind: QUERY_GPU_MEMORY, next: null_mut() }, usage: &mut usage };
    // SAFETY: a live context and a description with an output of ours.
    if unsafe { (api.query)(context, &mut memory_query.header) } == OK {
        tracing::info!(
            total_mb = usage.total >> 20,
            aliasable_mb = usage.aliasable >> 20,
            "AMD FSR upscaling: the context's GPU memory (already in the card's use, so in the texture budget's count)"
        );
    }
    let mut resources = QueryResources { header: Header { kind: QUERY_RESOURCES, next: null_mut() }, required: u64::MAX, optional: 0 };
    // SAFETY: as above.
    let known = unsafe { (api.query)(context, &mut resources.header) } == OK;
    if known {
        tracing::info!(
            required = format_args!("{:#x}", resources.required),
            optional = format_args!("{:#x}", resources.optional),
            "AMD FSR upscaling: inputs (1 colour, 2 depth, 4 motion, 8 exposure, 0x10 reactive, 0x20 transparency)"
        );
    }
    let skip_masks = std::env::var("VICTORY_FSR_SKIP_MASKS").is_ok_and(|v| v.trim() == "1");
    let skip = skipped_inputs(if known { resources.required } else { u64::MAX }, skip_masks);
    let created = Created {
        flags: asked.flags,
        max_render: asked.max_render,
        max_output: asked.max_output,
        clamped: false,
    };
    CONTEXTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new)
        .insert(
            handle,
            Arc::new(Context {
                handle: Mutex::new(handle),
                created,
                skip,
            }),
        );
    tracing::info!(render = ?asked.max_render, output = ?asked.max_output, "PC FidelityFX upscaler created");
    OK
}

fn get(slot: *mut *mut c_void) -> Option<(usize, Arc<Context>)> {
    // SAFETY: the title supplies the shared context slot. A null slot means no context.
    let key = unsafe { *slot.as_ref()? } as usize;
    let contexts = CONTEXTS.lock().unwrap_or_else(|e| e.into_inner());
    Some((key, contexts.as_ref()?.get(&key)?.clone()))
}

pub(super) fn destroy(slot: *mut *mut c_void) -> Option<u32> {
    let (key, context) = get(slot)?;
    streamline::finish_host_upscale();
    CONTEXTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_mut()?
        .remove(&key);
    drop(context);
    // SAFETY: the title owns a writable context slot, as required by the destroy ABI.
    unsafe { *slot = null_mut() };
    Some(OK)
}

pub(super) fn call(slot: *mut *mut c_void, desc: *mut Header, query: bool) -> Option<u32> {
    let api = API.get()?;
    // Device queries use Xbox device pointers and are handled by the original loader.
    if query
        && unsafe { desc.as_ref() }
            .is_some_and(|header| matches!(header.kind, GET_VERSIONS | QUERY_MEMORY_USAGE))
    {
        return None;
    }
    let (_, context) = get(slot)?;
    let handle = context.handle.lock().unwrap_or_else(|e| e.into_inner());
    let mut handle = *handle as *mut c_void;
    let call = if query { api.query } else { api.configure };
    // SAFETY: the description is borrowed for this call and the PC context is live.
    Some(unsafe { call(&mut handle, desc) })
}

struct Dispatch(DispatchUpscale);

// The title command list and textures travel separately as Upscale IDs.
// Before queuing, the header chain was checked empty and these fields
// are cleared. Recording installs the corresponding host references.
unsafe impl Send for Dispatch {}

impl Dispatch {
    fn record(
        mut self,
        api: &Api,
        context: &Context,
        list: &windows::Win32::Graphics::Direct3D12::ID3D12GraphicsCommandList,
        textures: [Option<windows::Win32::Graphics::Direct3D12::ID3D12Resource>; 7],
    ) -> bool {
        use windows::core::Interface;
        self.0.list = list.as_raw();
        if let Some(sharpness) = sharpness_override() {
            self.0.enable_sharpening = u8::from(sharpness.is_some());
            self.0.sharpness = sharpness.unwrap_or(0.0);
        }
        for (desc, texture) in self.0.resources.iter_mut().zip(&textures) {
            desc.resource = texture.as_ref().map_or(null_mut(), Interface::as_raw);
        }
        let handle = context.handle.lock().unwrap_or_else(|e| e.into_inner());
        let mut handle = *handle as *mut c_void;
        // SAFETY: the descriptors contain live host resources, and the PC context is retained.
        let code = unsafe { (api.dispatch)(&mut handle, &mut self.0.header) };
        if code == OK {
            once!(info, render = ?self.0.render_size, output = ?self.0.upscale_size,
                "PC FidelityFX recorded its first host upscale");
        } else {
            once!(warn, code, "PC FidelityFX refused a host upscale dispatch");
        }
        code == OK
    }
}

/// Whether a dispatch of `render` into `output` (`[0, 0]`: the context's largest) fits the
/// context, with its required inputs `present` (colour, depth, motion vectors, output).
pub(super) fn dispatch_fits(render: [u32; 2], output: [u32; 2], present: [bool; 4], created: &Created) -> Result<(), &'static str> {
    let output = if output == [0, 0] { created.max_output } else { output };
    if present.contains(&false) {
        return Err("a required input (colour, depth, motion vectors, output) is missing");
    }
    if render.contains(&0) || output.contains(&0) {
        return Err("an empty render or output size");
    }
    if (0..2).any(|i| render[i] > created.max_render[i]) {
        return Err("the render size is past the context's largest");
    }
    if (0..2).any(|i| output[i] > created.max_output[i]) {
        return Err("the output size is past the context's largest");
    }
    if (0..2).any(|i| render[i] > output[i]) {
        return Err("the render size is past the output size");
    }
    Ok(())
}

pub(super) fn dispatch(slot: *mut *mut c_void, desc: *mut Header) -> Option<u32> {
    let api = API.get()?;
    let (key, context) = get(slot)?;
    // SAFETY: an existing title context and a description supplied by its caller.
    let Some(header) = (unsafe { desc.as_ref() }) else {
        return Some(PARAMETER);
    };
    if header.kind != DISPATCH_UPSCALE || !header.next.is_null() {
        return Some(PARAMETER);
    }
    // SAFETY: the checked descriptor type begins with DispatchUpscale.
    let mut desc = unsafe { desc.cast::<DispatchUpscale>().read() };
    // A dispatch past the context's sizes, or without its colour, depth, motion vectors or output,
    // is refused here rather than handed to the provider (after DexNom/VIctory's checks).
    let present = [0, 1, 2, 6].map(|i| !desc.resources[i].resource.is_null());
    if let Err(why) = dispatch_fits(desc.render_size, desc.upscale_size, present, &context.created) {
        once!(warn, why, render = ?desc.render_size, output = ?desc.upscale_size, max_render = ?context.created.max_render, max_output = ?context.created.max_output,
            "AMD FSR upscaling: a dispatch was refused (logged once)");
        return Some(PARAMETER);
    }
    // Optional masks the provider does not need are not handed over (`VICTORY_FSR_SKIP_MASKS`).
    for (resource, skip) in desc.resources.iter_mut().zip(context.skip) {
        if skip {
            resource.resource = null_mut();
        }
    }
    let up = upscale(&desc, &context.created, key);
    desc.list = null_mut();
    for resource in &mut desc.resources {
        resource.resource = null_mut();
    }
    let dispatch = Dispatch(desc);
    let queued = streamline::record_host_upscale(up, move |list, textures| {
        dispatch.record(api, &context, list, textures)
    });
    Some(if queued { OK } else { PARAMETER })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offered(names: &[&str]) -> Vec<(u64, String)> {
        names.iter().enumerate().map(|(i, n)| (i as u64 + 1, (*n).to_owned())).collect()
    }

    #[test]
    fn fsr_4_1_1_is_pinned_when_offered() {
        // SDK v2.3.0 on a Radeon RX 7900 XT: FSR 4.1.1 (INT8), FSR 3.1.5, FSR 2.3.4.
        let sdk = offered(&["4.1.1", "3.1.5", "2.3.4"]);
        assert_eq!(pick_provider("4.1.1", &sdk), Some((1, "4.1.1".to_owned(), true)));
        // SDK v2.4.0: 4.1.2 in its place, the newest FSR 4 is taken.
        let newer = offered(&["4.1.2", "3.1.6", "2.3.4"]);
        assert_eq!(pick_provider("4.1.1", &newer), Some((1, "4.1.2".to_owned(), false)));
        // A card without FSR 4 (no RDNA 2 or later): the SDK's default.
        assert_eq!(pick_provider("4.1.1", &offered(&["3.1.5", "2.3.4"])), None);
        // Asked for FSR 3: that one.
        assert_eq!(pick_provider("3.1.5", &sdk), Some((2, "3.1.5".to_owned(), true)));
        // Newest of the major, by numbers not by text.
        assert_eq!(pick_provider("4.2.0", &offered(&["4.1.10", "4.1.9"])), Some((1, "4.1.10".to_owned(), false)));
        assert_eq!(pick_provider("nonsense", &sdk), None);
    }

    #[test]
    fn colour_and_debug_flags_go_over_the_titles() {
        let title = 1 << 3 | FLAG_NON_LINEAR;
        assert_eq!(creation_flags(title, None, false), title);
        assert_eq!(creation_flags(title, Some("linear"), false), 1 << 3);
        assert_eq!(creation_flags(1 << 3, Some("nonlinear"), false), title);
        assert_eq!(creation_flags(0, Some("HDR"), true), FLAG_HDR | FLAG_DEBUG_CHECKING);
        assert_eq!(creation_flags(FLAG_HDR, Some("sdr"), false), 0);
        assert_eq!(describe_flags(0), "none (linear SDR colour)");
        assert_eq!(describe_flags(1 << 3 | FLAG_NON_LINEAR), "depth-inverted, non-linear-colour");
    }

    #[test]
    fn dispatches_past_the_context_are_refused() {
        let created = Created { flags: 0, max_render: [2560, 1440], max_output: [3840, 2160], clamped: false };
        let all = [true; 4];
        assert_eq!(dispatch_fits([2560, 1440], [3840, 2160], all, &created), Ok(()));
        assert_eq!(dispatch_fits([1920, 1080], [0, 0], all, &created), Ok(()));
        assert!(dispatch_fits([2561, 1440], [3840, 2160], all, &created).is_err());
        assert!(dispatch_fits([2560, 1440], [3841, 2160], all, &created).is_err());
        assert!(dispatch_fits([2560, 1440], [1920, 1080], all, &created).is_err());
        assert!(dispatch_fits([0, 1440], [3840, 2160], all, &created).is_err());
        assert!(dispatch_fits([2560, 1440], [3840, 2160], [true, true, false, true], &created).is_err());
    }

    #[test]
    fn only_optional_masks_are_skipped_and_only_when_asked() {
        // FSR 4: colour, depth, motion and exposure required; the masks optional.
        let fsr4 = 0b1111;
        assert_eq!(skipped_inputs(fsr4, false), [false; 7]);
        assert_eq!(skipped_inputs(fsr4, true), [false, false, false, false, true, true, false]);
        // FSR 3 needs its reactive mask: kept.
        assert_eq!(skipped_inputs(0b1_1111, true), [false, false, false, false, false, true, false]);
    }
}
