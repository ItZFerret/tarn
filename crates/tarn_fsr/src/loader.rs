//! Run-time loading of the FidelityFX API loader DLL.

use std::path::Path;

use tarn_core::{Error, Result};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::core::{HSTRING, PCSTR, PCWSTR, s, w};

use crate::sys;

/// What `GetProcAddress` returns for a symbol that exists.
type RawSymbol = unsafe extern "system" fn() -> isize;

/// The five entry points of the FidelityFX API, resolved from
/// `amd_fidelityfx_loader_dx12.dll`.
///
/// The loader DLL forwards every call to the effect DLL (upscaler, frame
/// generation, denoiser, radiance cache) that provides the descriptor type at
/// the head of the chain, or to a newer provider shipped with the GPU driver.
/// It finds the effect DLLs among the modules already loaded, next to the
/// executable, or next to itself.
///
/// The library is never unloaded, so an `Api` stays valid for the rest of the
/// process and can be copied freely. Calling the functions is `unsafe`: each
/// takes a chain of descriptor structures from [`crate::sys`] that must be
/// laid out and linked exactly as the SDK documents.
#[derive(Clone, Copy, Debug)]
pub struct Api {
    /// `ffxCreateContext`: creates a context from a chain of create
    /// descriptors. The context pointer must be null on entry. Pointers passed
    /// in the descriptors must stay live until the context is destroyed.
    pub create_context: sys::PfnFfxCreateContext,
    /// `ffxDestroyContext`: destroys a context. The allocation callbacks must
    /// be compatible with the ones given to `ffxCreateContext`.
    pub destroy_context: sys::PfnFfxDestroyContext,
    /// `ffxConfigure`: configures a context, or global state when the context
    /// pointer is null.
    pub configure: sys::PfnFfxConfigure,
    /// `ffxQuery`: queries a context, or global state when the context pointer
    /// is null.
    pub query: sys::PfnFfxQuery,
    /// `ffxDispatch`: records the work a dispatch descriptor describes.
    pub dispatch: sys::PfnFfxDispatch,
}

impl Api {
    /// File name of the loader DLL that [`Api::load`] looks for.
    pub const DLL_NAME: &'static str = "amd_fidelityfx_loader_dx12.dll";

    /// Loads the loader DLL through the standard DLL search order (the
    /// executable's folder first) and resolves the five API functions.
    ///
    /// Returns [`Error::Unsupported`] when the DLL cannot be loaded or does not
    /// export one of the functions, so callers can report AMD FSR as
    /// unavailable and carry on.
    pub fn load() -> Result<Self> {
        Self::from_library(w!("amd_fidelityfx_loader_dx12.dll"), Self::DLL_NAME)
    }

    /// Like [`Api::load`], but loads the DLL at `path` instead of searching for
    /// it. The effect DLLs are then also found in the folder of `path`.
    pub fn load_from(path: &Path) -> Result<Self> {
        let wide = HSTRING::from(path.as_os_str());
        Self::from_library(PCWSTR(wide.as_ptr()), &path.display().to_string())
    }

    /// Loads the library `name` (a NUL-terminated wide string) and resolves the
    /// functions. `display` is how the library is called in error messages.
    fn from_library(name: PCWSTR, display: &str) -> Result<Self> {
        // SAFETY: `name` points to a NUL-terminated wide string that outlives
        // the call: a `w!` literal or the `HSTRING` the caller keeps alive.
        let library = unsafe { LoadLibraryW(name) }.map_err(|e| {
            Error::Unsupported(format!(
                "{display} could not be loaded ({e}). AMD FSR is unavailable; \
                 run `cargo xtask stage` to copy the SDK DLLs next to the executable."
            ))
        })?;

        let symbol = |name: PCSTR, function: &str| -> Result<RawSymbol> {
            // SAFETY: `library` is the module handle `LoadLibraryW` just returned and is never
            // freed; `name` is an `s!` literal, which is NUL-terminated.
            unsafe { GetProcAddress(library, name) }.ok_or_else(|| {
                Error::Unsupported(format!(
                    "{display} does not export {function}. AMD FSR is unavailable."
                ))
            })
        };
        let create_context = symbol(s!("ffxCreateContext"), "ffxCreateContext")?;
        let destroy_context = symbol(s!("ffxDestroyContext"), "ffxDestroyContext")?;
        let configure = symbol(s!("ffxConfigure"), "ffxConfigure")?;
        let query = symbol(s!("ffxQuery"), "ffxQuery")?;
        let dispatch = symbol(s!("ffxDispatch"), "ffxDispatch")?;

        // SAFETY: Each symbol is the function of that name declared in the SDK's `ffx_api.h`,
        // whose signature (C calling convention, the platform default, as the header names
        // none) is the `sys::PfnFfx*` type it is converted to. The library is never unloaded,
        // so the function pointers stay valid for the rest of the process.
        unsafe {
            Ok(Self {
                create_context: std::mem::transmute::<RawSymbol, sys::PfnFfxCreateContext>(
                    create_context,
                ),
                destroy_context: std::mem::transmute::<RawSymbol, sys::PfnFfxDestroyContext>(
                    destroy_context,
                ),
                configure: std::mem::transmute::<RawSymbol, sys::PfnFfxConfigure>(configure),
                query: std::mem::transmute::<RawSymbol, sys::PfnFfxQuery>(query),
                dispatch: std::mem::transmute::<RawSymbol, sys::PfnFfxDispatch>(dispatch),
            })
        }
    }
}
