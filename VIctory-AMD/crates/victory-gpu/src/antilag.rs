//! AMD Anti-Lag 2 (AMD fork): the latency reduction AMD pairs with its frame
//! generation, as NVIDIA Reflex is paired with DLSS Frame Generation. Ported
//! from AMD's Anti-Lag 2 SDK header (`ffx_antilag2_dx12.h`, MIT, shipped in
//! the FidelityFX SDK under `Kits/OpenSource/amd/antilag2`): the driver's own
//! `amdxc64.dll` (loaded by AMD's D3D12 driver into every process with an AMD
//! device) hands out `IAmdExtAntiLagApi`, whose one method sets the state and,
//! called with null, waits the latency-reducing delay.
//!
//! - Off unless asked: `VICTORY_ANTILAG=1` (an AMD card, Radeon RX 6000 and
//!   later with a driver that has Anti-Lag 2; elsewhere the driver answers no
//!   and nothing changes). Its delay is waited on our present thread, where
//!   the title's frame starts; the upstream build never waits Reflex's sleep,
//!   so it stays opt-in until measured on Radeon cards.
//! - [`frame_starts`] after each Present returns (where Reflex marks the next
//!   frame's simulation start: the title then polls its input for that frame),
//!   [`rendering_ends`] before a Present through FidelityFX's frame generation
//!   swap chain, as the SDK asks for frame generation.
//!
//! Anything missing leaves the presents as they were, with a line in the log.

use std::ffi::c_void;
use std::sync::Mutex;

use windows::Win32::Graphics::Direct3D12::ID3D12Device;
use windows::core::{GUID, HRESULT, Interface};

/// `IAmdExtAntiLagApi` (ffx_antilag2_dx12.h).
const IID_ANTILAG: GUID = GUID::from_u128(0x44085fbe_e839_40c5_bf38_0ebc5ab4d0a6);

/// `APIData_v1`: size, version 1, mode (1 on, 2 off), control string, its length, frame rate cap.
#[repr(C)]
struct DataV1 {
    size: u32,
    version: u32,
    mode: u32,
    control: *const u8,
    control_len: u32,
    max_fps: u32,
}

/// `APIData_v2`: size, version 2, flags, frame index, reserved.
#[repr(C)]
struct DataV2 {
    size: u32,
    version: u32,
    flags: u32,
    frame: u64,
    reserved: [u64; 19],
}

const _: () = assert!(size_of::<DataV1>() == 32);
const _: () = assert!(size_of::<DataV2>() == 176);

/// `APIData_v2::Flags`: the frame type is signalled, and is an interpolated frame; end of frame.
const SIGNAL_FG_FRAME_TYPE: u32 = 1 << 2;
const SIGNAL_END_OF_FRAME: u32 = 1 << 5;

/// `IUnknown` then `UpdateAntiLagState(void*)`.
#[repr(C)]
struct Vtbl {
    query_interface: usize,
    add_ref: usize,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    update: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
}

struct AntiLag {
    api: *mut c_void,
    enabled: bool,
}

// SAFETY: the driver's interface is free-threaded; ours is used under the lock.
unsafe impl Send for AntiLag {}

impl AntiLag {
    fn vtbl(&self) -> &Vtbl {
        // SAFETY: a COM object: its first field is its vtable.
        unsafe { &**self.api.cast::<*const Vtbl>() }
    }

    fn update(&self, data: *mut c_void) -> HRESULT {
        // SAFETY: the live interface and a description of the size it names (or null).
        unsafe { (self.vtbl().update)(self.api, data) }
    }

    fn set(&mut self, on: bool) -> HRESULT {
        self.enabled = on;
        let mut data = DataV1 { size: size_of::<DataV1>() as u32, version: 1, mode: if on { 1 } else { 2 }, control: std::ptr::null(), control_len: 0, max_fps: 0 };
        self.update((&raw mut data).cast())
    }

    fn signal(&mut self, flags: u32) {
        // (The SDK sends frame index 0: the driver counts the frames itself.)
        let mut data = DataV2 { size: size_of::<DataV2>() as u32, version: 2, flags, frame: 0, reserved: [0; 19] };
        let _ = self.update((&raw mut data).cast());
    }
}

impl Drop for AntiLag {
    fn drop(&mut self) {
        // SAFETY: our one reference.
        unsafe { (self.vtbl().release)(self.api) };
    }
}

static ANTILAG: Mutex<Option<AntiLag>> = Mutex::new(None);

fn lock() -> std::sync::MutexGuard<'static, Option<AntiLag>> {
    ANTILAG.lock().unwrap_or_else(|e| e.into_inner())
}

/// `VICTORY_ANTILAG`: `Some(true)` asked, `Some(false)` refused, `None` the default.
fn asked() -> Option<bool> {
    match std::env::var("VICTORY_ANTILAG").ok()?.trim() {
        "0" | "off" => Some(false),
        "1" | "on" => Some(true),
        _ => None,
    }
}

/// Whether Anti-Lag 2 is to be tried: only when asked (on another vendor's card the driver
/// has no Anti-Lag 2 and [`init`] says so).
pub(crate) fn wanted(_amd: bool) -> bool {
    asked() == Some(true)
}

/// The device is made: Anti-Lag 2 from AMD's driver, if it has it. Whether it runs.
pub(crate) fn init(device: &ID3D12Device, amd: bool) -> bool {
    if !wanted(amd) {
        return false;
    }
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
    // SAFETY: a module already in the process (AMD's driver loads it) and a named export.
    let create = unsafe {
        let module = GetModuleHandleA(c"amdxc64.dll".as_ptr().cast());
        if module.is_null() {
            tracing::info!("AMD Anti-Lag 2: not available (no AMD D3D12 driver extension in this process)");
            return false;
        }
        GetProcAddress(module, c"AmdExtD3DCreateInterface".as_ptr().cast())
    };
    let Some(create) = create else {
        tracing::info!("AMD Anti-Lag 2: the driver has no AmdExtD3DCreateInterface");
        return false;
    };
    type CreateInterface = unsafe extern "C" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT;
    // SAFETY: the export's signature, as the SDK declares it.
    let create = unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, CreateInterface>(create) };
    let mut api = std::ptr::null_mut();
    // SAFETY: the live device and an out pointer of ours.
    let hr = unsafe { create(device.as_raw(), &IID_ANTILAG, &mut api) };
    if hr.is_err() || api.is_null() {
        tracing::info!(hr = format_args!("{:#010x}", hr.0), "AMD Anti-Lag 2: not available on this card or driver");
        return false;
    }
    let mut antilag = AntiLag { api, enabled: false };
    let hr = antilag.set(true);
    if hr.is_err() {
        tracing::warn!(hr = format_args!("{:#010x}", hr.0), "AMD Anti-Lag 2: the driver refused to turn it on");
        return false;
    }
    tracing::info!("AMD Anti-Lag 2: on (VICTORY_ANTILAG=1)");
    *lock() = Some(antilag);
    true
}

/// Whether it runs.
pub(crate) fn on() -> bool {
    lock().as_ref().is_some_and(|a| a.enabled)
}

/// After a Present returned: the next frame starts, and the title polls its input for it. The
/// driver waits here as long as it keeps the latency down.
pub(crate) fn frame_starts() {
    let guard = lock();
    let Some(antilag) = guard.as_ref() else { return };
    let _ = antilag.update(std::ptr::null_mut());
}

/// Before a Present through FidelityFX's frame generation swap chain: the frame's rendering
/// was submitted (`MarkEndOfFrameRendering`), and the frame presented is a rendered one
/// (`SetFrameGenFrameType(false)`; the generated ones are presented inside the swap chain).
pub(crate) fn rendering_ends() {
    let mut guard = lock();
    let Some(antilag) = guard.as_mut() else { return };
    antilag.signal(SIGNAL_END_OF_FRAME);
    antilag.signal(SIGNAL_FG_FRAME_TYPE);
}

#[cfg(test)]
mod tests {
    #[test]
    fn layouts_match_the_sdk() {
        assert_eq!(size_of::<super::DataV1>(), 32);
        assert_eq!(size_of::<super::DataV2>(), 176);
        assert_eq!(std::mem::offset_of!(super::DataV2, frame), 16);
    }
}
