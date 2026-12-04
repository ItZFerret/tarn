//! AMD Anti-Lag 2: lower input latency on AMD GPUs.
//!
//! When the CPU runs ahead of the GPU, frames queue up, and each one shows
//! input that was read several frames before it reaches the screen. Anti-Lag
//! 2 lets the driver delay the CPU at the point where the application is
//! about to read input, just long enough that the frame it starts does not
//! have to wait for the GPU. Input is then read later, closer to when the
//! frame is shown.
//!
//! This is a port of AMD's header-only Anti-Lag 2 SDK
//! (`ffx_antilag2_dx12.h`), which talks to the AMD Direct3D 12 driver
//! through a driver extension interface. There is no DLL to load: the
//! extension is present on AMD GPUs with a recent driver, and [`AntiLag::new`]
//! returns [`Error::Unsupported`] everywhere else.
//!
//! Use, once per frame:
//!
//! 1. [`AntiLag::update`] just before the application reads input.
//! 2. [`AntiLag::mark_end_of_frame`] after the frame's main rendering work
//!    has been submitted, before presenting.
//!
//! With frame generation, also link the generator to Anti-Lag once with
//! [`FrameGenerator::link_anti_lag`](crate::FrameGenerator::link_anti_lag),
//! which lets the frame-generation swapchain tell the driver which presented
//! frames are generated ones.

use std::ffi::c_void;
use std::ptr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use tarn_core::{Error, Result};
use tarn_rhi::Device;
use windows::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
use windows::core::{GUID, s};

/// `IID_IAmdExtAntiLagApi`: the driver extension interface.
const IID_ANTI_LAG_API: GUID = GUID::from_u128(0x44085fbe_e839_40c5_bf38_0ebc5ab4d0a6);

/// `IID_IFfxAntiLag2Data`: the swapchain private-data key under which the
/// FSR frame-generation swapchain looks for the application's Anti-Lag 2
/// context. Defined in the SDK's `FrameInterpolationSwapchainDX12.cpp`.
pub(crate) const IID_ANTI_LAG_DATA: GUID = GUID::from_u128(0x5083ae5b_8070_4fca_8ee5_3582dd367d13);

/// `AmdExtD3DCreateInterface`, exported by the AMD Direct3D 12 driver.
type CreateInterface =
    unsafe extern "C" fn(outer: *mut c_void, riid: *const GUID, object: *mut *mut c_void) -> i32;

/// The virtual function table of `IAmdExtAntiLagApi`: `IUnknown`, then
/// `UpdateAntiLagState`.
#[repr(C)]
struct AntiLagApiVtbl {
    _query_interface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32,
    _add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    update_anti_lag_state: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32,
}

/// `AMD::AntiLag2DX12::Context`. The frame-generation swapchain receives a
/// pointer to this and reads `api` from it on its own presentation thread,
/// so the layout must match the SDK's.
#[repr(C)]
pub(crate) struct RawContext {
    /// `IAmdExtAntiLagApi*`.
    api: *mut c_void,
    /// Unused here: the state is tracked in [`AntiLag`] instead.
    enabled: bool,
    /// Unused here, as `enabled`.
    max_fps: u32,
}

/// `AMD::AntiLag2DX12::APIData_v1`: sets the mode and frame-rate limit.
#[repr(C)]
struct ApiDataV1 {
    size: u32,
    version: u32,
    /// 1 enables Anti-Lag 2, 2 disables it.
    mode: u32,
    control: *const u8,
    control_length: u32,
    max_fps: u32,
}

/// `AMD::AntiLag2DX12::APIData_v2`: frame-generation markers.
#[repr(C)]
struct ApiDataV2 {
    size: u32,
    version: u32,
    /// Bit 2: the frame type is being signalled; bit 3: the frame is
    /// interpolated; bit 4: input is being read; bit 5: the end of the
    /// frame's rendering.
    flags: u32,
    frame_index: u64,
    reserved: [u64; 19],
}

/// Bit of [`ApiDataV2::flags`] that marks the end of a frame's rendering.
const SIGNAL_END_OF_FRAME: u32 = 1 << 5;

/// What the frame-generation swapchain reads from its private data: the
/// SDK's `AntiLag2Data`.
#[repr(C)]
pub(crate) struct SwapchainData {
    /// The application's context.
    pub(crate) context: *const RawContext,
    /// Whether Anti-Lag 2 is on; the swapchain marks frames only then.
    pub(crate) enabled: bool,
}

/// The driver interface, shared between [`AntiLag`] and the frame
/// generators linked to it, and released when the last of them is gone.
pub(crate) struct Shared {
    context: RawContext,
    /// Whether Anti-Lag 2 is on, as last set by [`AntiLag::update`].
    pub(crate) enabled: AtomicBool,
}

// SAFETY: the context is written only while `Shared` is being created;
// afterwards it is only read, and the driver's interface may be called from
// any thread (the SDK's frame-generation swapchain calls it from its own).
unsafe impl Send for Shared {}
// SAFETY: as for `Send`.
unsafe impl Sync for Shared {}

impl Shared {
    /// The context the frame-generation swapchain is given.
    pub(crate) fn context(&self) -> *const RawContext {
        &raw const self.context
    }

    /// Calls `UpdateAntiLagState` with `data` (which may be null).
    fn update_state(&self, data: *mut c_void) -> i32 {
        let api = self.context.api;
        // SAFETY: `api` is the live interface `AntiLag::new` obtained (it is
        // released only when `Shared` is dropped), and `data` is null or
        // points to an `ApiDataV1` or `ApiDataV2` that lives for the call.
        unsafe {
            let vtbl = *api.cast::<*const AntiLagApiVtbl>();
            ((*vtbl).update_anti_lag_state)(api, data)
        }
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        let api = self.context.api;
        // SAFETY: `api` holds the one reference `AntiLag::new` obtained;
        // nothing can use it after this (the last owner is going away).
        unsafe {
            let vtbl = *api.cast::<*const AntiLagApiVtbl>();
            ((*vtbl).release)(api);
        }
    }
}

/// AMD Anti-Lag 2 for one device. How and when to call it is described at
/// the top of `crates/tarn_fsr/src/antilag.rs`.
pub struct AntiLag {
    shared: Arc<Shared>,
    /// The mode and frame-rate limit last sent to the driver.
    state: (bool, u32),
}

impl AntiLag {
    /// Connects to the AMD driver's Anti-Lag 2 interface for `device`.
    /// Anti-Lag 2 starts off; [`update`](Self::update) turns it on.
    ///
    /// Returns [`Error::Unsupported`] on GPUs other than AMD's and with
    /// drivers that do not support Anti-Lag 2; the application should then
    /// carry on without it.
    pub fn new(device: &Device) -> Result<Self> {
        let unsupported = |why: &str| Error::Unsupported(format!("AMD Anti-Lag 2: {why}"));
        // SAFETY: a plain lookup of an already loaded module by a
        // NUL-terminated name.
        let module = unsafe { GetModuleHandleA(s!("amdxc64.dll")) }.map_err(|_| {
            unsupported("the AMD Direct3D 12 driver is not loaded (not an AMD GPU)")
        })?;
        // SAFETY: `module` is a loaded module; the name is NUL-terminated.
        let create = unsafe { GetProcAddress(module, s!("AmdExtD3DCreateInterface")) }
            .ok_or_else(|| unsupported("the driver has no extension interface"))?;
        // SAFETY: the driver exports `AmdExtD3DCreateInterface` with this
        // signature (from the SDK header); the C calling convention is the
        // platform's only one on x64.
        let create = unsafe {
            std::mem::transmute::<unsafe extern "system" fn() -> isize, CreateInterface>(create)
        };
        let mut api: *mut c_void = ptr::null_mut();
        // SAFETY: the device pointer is a live `ID3D12Device`, the IID is a
        // live GUID and `api` receives one reference to the interface.
        let code = unsafe { create(device.raw_device(), &IID_ANTI_LAG_API, &raw mut api) };
        if api.is_null() {
            return Err(unsupported(&format!(
                "the driver does not offer it (HRESULT {:#010x})",
                code as u32
            )));
        }
        // From here on, dropping `shared` releases the interface.
        let shared = Arc::new(Shared {
            context: RawContext { api, enabled: false, max_fps: 0 },
            enabled: AtomicBool::new(false),
        });
        if code != 0 {
            return Err(unsupported(&format!(
                "the driver does not offer it (HRESULT {:#010x})",
                code as u32
            )));
        }
        // Start disabled, as the SDK does; this also checks that the
        // interface accepts the call.
        let mut anti_lag = Self { shared, state: (true, u32::MAX) };
        let code = anti_lag.set_state(false, 0);
        if code != 0 {
            // Dropping `anti_lag` releases the interface.
            return Err(unsupported(&format!(
                "the driver refused to configure it (HRESULT {:#010x})",
                code as u32
            )));
        }
        Ok(anti_lag)
    }

    /// Sends the mode and frame-rate limit to the driver and returns its
    /// `HRESULT`.
    fn set_state(&mut self, enabled: bool, max_fps: u32) -> i32 {
        let mut data = ApiDataV1 {
            size: size_of::<ApiDataV1>() as u32,
            version: 1,
            mode: if enabled { 1 } else { 2 },
            control: ptr::null(),
            control_length: 0,
            max_fps,
        };
        let code = self.shared.update_state((&raw mut data).cast());
        self.state = (enabled, max_fps);
        self.shared.enabled.store(enabled, Ordering::Release);
        code
    }

    /// The input-sampling marker: call once per frame, just before the
    /// application reads the input the frame will show. `enabled` turns
    /// Anti-Lag 2 on or off; `max_fps` limits the frame rate (0 for no
    /// limit). While it is on, this may wait so that the frame starts as
    /// late as the GPU allows.
    pub fn update(&mut self, enabled: bool, max_fps: u32) -> Result<()> {
        // The SDK sets the state only when it changes.
        if self.state != (enabled, max_fps) {
            let code = self.set_state(enabled, max_fps);
            if code != 0 {
                return Err(Error::Unsupported(format!(
                    "AMD Anti-Lag 2 could not be configured (HRESULT {:#010x})",
                    code as u32
                )));
            }
        }
        // A null argument inserts the latency-reducing wait. S_FALSE (1)
        // is success too.
        match self.shared.update_state(ptr::null_mut()) {
            0 | 1 => Ok(()),
            code => Err(Error::Unsupported(format!(
                "AMD Anti-Lag 2 failed (HRESULT {:#010x})",
                code as u32
            ))),
        }
    }

    /// Whether Anti-Lag 2 is on, as last set by [`update`](Self::update).
    pub fn enabled(&self) -> bool {
        self.state.0
    }

    /// Tells the driver that the frame's main rendering work has been
    /// submitted. Call after [`Device::submit`] and before presenting. Only
    /// frame generation needs it, but it does no harm without.
    pub fn mark_end_of_frame(&self) {
        let mut data = ApiDataV2 {
            size: size_of::<ApiDataV2>() as u32,
            version: 2,
            flags: SIGNAL_END_OF_FRAME,
            frame_index: 0,
            reserved: [0; 19],
        };
        // The SDK ignores the result too: a failed marker only costs the
        // latency it would have saved.
        let _ = self.shared.update_state((&raw mut data).cast());
    }

    /// The state shared with linked frame generators.
    pub(crate) fn shared(&self) -> &Arc<Shared> {
        &self.shared
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sizes the SDK header asserts, and the layout of the structures
    /// the frame-generation swapchain reads.
    #[test]
    fn layouts_match_the_sdk() {
        assert_eq!(size_of::<ApiDataV1>(), 32);
        assert_eq!(size_of::<ApiDataV2>(), 176);
        assert_eq!(std::mem::offset_of!(ApiDataV2, frame_index), 16);
        assert_eq!(size_of::<RawContext>(), 16);
        assert_eq!(std::mem::offset_of!(RawContext, max_fps), 12);
        assert_eq!(size_of::<SwapchainData>(), 16);
        assert_eq!(std::mem::offset_of!(SwapchainData, enabled), 8);
    }
}
