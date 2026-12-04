//! Presentation: the swapchain and its back buffers.

use std::ffi::c_void;

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use tarn_core::{Error, Handle, Result};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::{BOOL, Interface};

use crate::Format;
use crate::device::{Device, Texture};
use crate::resource::*;
use crate::util::device_error;

/// Number of back buffers.
const BUFFER_COUNT: u32 = 3;

/// The back buffers' format and color space for HDR10: 10 bits per channel,
/// Rec. 2020 primaries, PQ (SMPTE ST 2084) encoding of absolute luminance.
const HDR_FORMAT: Format = Format::R10G10B10A2Unorm;
const HDR_COLOR_SPACE: DXGI_COLOR_SPACE_TYPE = DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020;

/// What the display showing a window can do, as Windows reports it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DisplayInfo {
    /// Whether Windows runs the display in HDR mode ("Use HDR" in the
    /// display settings).
    pub hdr: bool,
    /// The brightest the display gets over a small area, in nits.
    pub max_luminance: f32,
    /// The brightest it can make the whole screen at once, in nits.
    pub max_full_frame_luminance: f32,
    /// Its black level, in nits.
    pub min_luminance: f32,
}

/// What `IDXGIFactory2::CreateSwapChainForHwnd` takes, as raw pointers, for
/// [`Swapchain::new_with`].
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub struct RawSwapchainParams {
    /// `HWND` of the window.
    pub hwnd: *mut c_void,
    /// `DXGI_SWAP_CHAIN_DESC1*`, valid for the duration of the call.
    pub desc: *mut c_void,
    /// `IDXGIFactory*`.
    pub factory: *mut c_void,
    /// `ID3D12CommandQueue*` that presents.
    pub queue: *mut c_void,
}

/// The window's swapchain: the images that are shown on screen.
///
/// Each frame, render into [`current`](Swapchain::current), transition it to
/// [`ResourceState::Present`], call [`Device::submit`] and then
/// [`present`](Swapchain::present).
///
/// The back buffers start out 8-bit sRGB (SDR). [`set_hdr`](Swapchain::set_hdr)
/// switches them to HDR10 (see [`is_hdr`](Swapchain::is_hdr) for what to
/// write then), which shows the full range of an HDR display.
pub struct Swapchain {
    swapchain: IDXGISwapChain4,
    buffers: Vec<Handle<Texture>>,
    width: u32,
    height: u32,
    format: Format,
    flags: DXGI_SWAP_CHAIN_FLAG,
    tearing: bool,
    /// Whether presentation waits for the display's vertical sync.
    pub vsync: bool,
}

impl Swapchain {
    /// Creates a swapchain for a window. `width` and `height` are the window's
    /// client size in physical pixels.
    pub fn new(
        device: &mut Device,
        window: &impl HasWindowHandle,
        width: u32,
        height: u32,
    ) -> Result<Self> {
        // SAFETY: the closure returns a swapchain created by DXGI from
        // exactly the parameters it was given, with one reference to it.
        unsafe {
            Self::new_with(device, window, width, height, |params| {
                let factory = IDXGIFactory2::from_raw_borrowed(&params.factory)
                    .expect("the factory pointer is not null");
                let queue = ID3D12CommandQueue::from_raw_borrowed(&params.queue)
                    .expect("the queue pointer is not null");
                let desc = &*params.desc.cast::<DXGI_SWAP_CHAIN_DESC1>();
                let swapchain: IDXGISwapChain4 = factory
                    .CreateSwapChainForHwnd(queue, HWND(params.hwnd), desc, None, None)
                    .map_err(device_error("creating the swapchain"))?
                    .cast()
                    .map_err(device_error("querying IDXGISwapChain4"))?;
                Ok(swapchain.into_raw())
            })
        }
    }

    /// Creates a swapchain for a window as [`new`](Self::new) does, but lets
    /// `create` make the DXGI object from the parameters this would have
    /// used. The FSR frame-generation swapchain is created this way.
    ///
    /// # Safety
    ///
    /// `create` must return a valid `IDXGISwapChain4*` made for the window,
    /// description and queue it was given; this takes over one reference to
    /// it.
    #[doc(hidden)]
    pub unsafe fn new_with(
        device: &mut Device,
        window: &impl HasWindowHandle,
        width: u32,
        height: u32,
        create: impl FnOnce(&RawSwapchainParams) -> Result<*mut c_void>,
    ) -> Result<Self> {
        let hwnd = window_handle(window)?;
        let format = Format::Rgba8Unorm;
        let tearing = tearing_supported(&device.dxgi);
        let flags =
            if tearing { DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING } else { DXGI_SWAP_CHAIN_FLAG(0) };
        let mut desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: width.max(1),
            Height: height.max(1),
            Format: format.dxgi(),
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: BUFFER_COUNT,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            AlphaMode: DXGI_ALPHA_MODE_IGNORE,
            Flags: flags.0 as u32,
            ..Default::default()
        };
        let raw = create(&RawSwapchainParams {
            hwnd: hwnd.0,
            desc: (&raw mut desc).cast(),
            factory: device.dxgi.as_raw(),
            queue: device.queue.as_raw(),
        })?;
        // SAFETY: the caller guarantees `raw` is a swapchain it hands over
        // one reference to; the window handle comes from a live window.
        let swapchain = unsafe {
            // Alt+Enter is handled by the application, not DXGI.
            let _ = device.dxgi.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER);
            IDXGISwapChain4::from_raw(raw)
        };
        Self::wrap(device, swapchain, format, flags, tearing)
    }

    /// Wraps a swapchain created elsewhere (the FSR frame-generation swapchain).
    ///
    /// # Safety
    ///
    /// `swapchain` must be a valid `IDXGISwapChain4*` created on `device`'s
    /// command queue with an `R8G8B8A8_UNORM` format; this takes over one
    /// reference to it.
    #[doc(hidden)]
    pub unsafe fn from_raw(device: &mut Device, swapchain: *mut c_void) -> Result<Self> {
        // SAFETY: guaranteed by the caller.
        let swapchain = unsafe { IDXGISwapChain4::from_raw(swapchain) };
        // SAFETY: plain query on a live swapchain.
        let desc =
            unsafe { swapchain.GetDesc1() }.map_err(device_error("querying the swapchain"))?;
        let flags = DXGI_SWAP_CHAIN_FLAG(desc.Flags as i32);
        let tearing = flags.0 & DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING.0 != 0;
        Self::wrap(device, swapchain, Format::Rgba8Unorm, flags, tearing)
    }

    fn wrap(
        device: &mut Device,
        swapchain: IDXGISwapChain4,
        format: Format,
        flags: DXGI_SWAP_CHAIN_FLAG,
        tearing: bool,
    ) -> Result<Self> {
        let mut this = Self {
            swapchain,
            buffers: Vec::new(),
            width: 0,
            height: 0,
            format,
            flags,
            tearing,
            vsync: true,
        };
        this.acquire_buffers(device)?;
        Ok(this)
    }

    fn acquire_buffers(&mut self, device: &mut Device) -> Result<()> {
        // SAFETY: plain query on a live swapchain.
        let desc =
            unsafe { self.swapchain.GetDesc1() }.map_err(device_error("querying the swapchain"))?;
        self.width = desc.Width;
        self.height = desc.Height;
        for index in 0..desc.BufferCount {
            // SAFETY: `index` is below the swapchain's buffer count.
            let resource: ID3D12Resource = unsafe { self.swapchain.GetBuffer(index) }
                .map_err(device_error("getting a swapchain buffer"))?;
            let desc = TextureDesc::new_2d(
                &format!("back buffer {index}"),
                self.width,
                self.height,
                self.format,
                TextureUsage::RENDER_TARGET,
            );
            self.buffers.push(device.register_texture(
                resource,
                desc,
                D3D12_RESOURCE_STATE_PRESENT,
            )?);
        }
        Ok(())
    }

    /// Resizes the back buffers after the window changed size. Waits for the
    /// GPU to go idle first.
    pub fn resize(&mut self, device: &mut Device, width: u32, height: u32) -> Result<()> {
        let (width, height) = (width.max(1), height.max(1));
        if (width, height) == (self.width, self.height) {
            return Ok(());
        }
        // Every reference to the old buffers must be gone before resizing.
        for buffer in self.buffers.drain(..) {
            device.destroy_texture(buffer);
        }
        device.flush()?;
        // SAFETY: no references to the back buffers remain.
        unsafe {
            self.swapchain
                .ResizeBuffers(0, width, height, DXGI_FORMAT_UNKNOWN, self.flags)
                .map_err(device_error("resizing the swapchain"))?;
        }
        self.acquire_buffers(device)
    }

    /// The back buffer to render this frame into.
    pub fn current(&self) -> Handle<Texture> {
        // SAFETY: plain query on a live swapchain.
        let index = unsafe { self.swapchain.GetCurrentBackBufferIndex() };
        self.buffers[index as usize]
    }

    /// Width and height of the back buffers in pixels.
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// The pixel format of the back buffers.
    pub fn format(&self) -> Format {
        self.format
    }

    /// Whether the back buffers are HDR10: [`Format::R10G10B10A2Unorm`]
    /// holding Rec. 2020 color encoded with the PQ curve, where 1.0 is
    /// 10 000 nits. Otherwise they are [`Format::Rgba8Unorm`] holding
    /// sRGB-encoded color.
    pub fn is_hdr(&self) -> bool {
        self.format == HDR_FORMAT
    }

    /// What the display the window is mostly on can do, or `None` if
    /// Windows does not say. This asks every time it is called, so it
    /// follows the window from one display to another; but DXGI remembers
    /// each display's mode from when the program started, so turning HDR on
    /// or off in Windows' settings shows up only after a restart.
    pub fn display_info(&self) -> Option<DisplayInfo> {
        // SAFETY: plain queries on live objects.
        let desc = unsafe {
            let output = self.swapchain.GetContainingOutput().ok()?;
            let output: IDXGIOutput6 = output.cast().ok()?;
            output.GetDesc1().ok()?
        };
        Some(DisplayInfo {
            hdr: desc.ColorSpace == HDR_COLOR_SPACE,
            max_luminance: desc.MaxLuminance,
            max_full_frame_luminance: desc.MaxFullFrameLuminance,
            min_luminance: desc.MinLuminance,
        })
    }

    /// Switches the back buffers to HDR10 (`hdr` true) or back to SDR, and
    /// returns whether they are HDR afterwards: the switch is refused, and
    /// the buffers stay SDR, if the swapchain cannot present HDR10. Waits
    /// for the GPU to go idle when anything changes.
    pub fn set_hdr(&mut self, device: &mut Device, hdr: bool) -> Result<bool> {
        if hdr == self.is_hdr() {
            return Ok(hdr);
        }
        if hdr && !self.supports_color_space(HDR_COLOR_SPACE) {
            return Ok(false);
        }
        let (format, color_space) = if hdr {
            (HDR_FORMAT, HDR_COLOR_SPACE)
        } else {
            (Format::Rgba8Unorm, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709)
        };
        for buffer in self.buffers.drain(..) {
            device.destroy_texture(buffer);
        }
        device.flush()?;
        // SAFETY: no references to the back buffers remain.
        unsafe {
            self.swapchain
                .ResizeBuffers(0, self.width, self.height, format.dxgi(), self.flags)
                .map_err(device_error("changing the swapchain's format"))?;
            self.swapchain
                .SetColorSpace1(color_space)
                .map_err(device_error("setting the swapchain's color space"))?;
        }
        self.format = format;
        self.acquire_buffers(device)?;
        Ok(hdr)
    }

    fn supports_color_space(&self, color_space: DXGI_COLOR_SPACE_TYPE) -> bool {
        // SAFETY: plain query on a live swapchain.
        let support = unsafe { self.swapchain.CheckColorSpaceSupport(color_space) };
        support.is_ok_and(|flags| {
            flags & DXGI_SWAP_CHAIN_COLOR_SPACE_SUPPORT_FLAG_PRESENT.0 as u32 != 0
        })
    }

    /// Shows the current back buffer. Call after [`Device::submit`].
    pub fn present(&mut self, device: &Device) -> Result<()> {
        let (interval, flags) = match (self.vsync, self.tearing) {
            (true, _) => (1, DXGI_PRESENT(0)),
            (false, true) => (0, DXGI_PRESENT_ALLOW_TEARING),
            (false, false) => (0, DXGI_PRESENT(0)),
        };
        // SAFETY: plain present on a live swapchain.
        unsafe { self.swapchain.Present(interval, flags) }
            .ok()
            .map_err(|e| device.removal_or(e, "presenting"))
    }

    /// The `IDXGISwapChain4*`. For `tarn_fsr` only.
    #[doc(hidden)]
    pub fn raw(&self) -> *mut c_void {
        self.swapchain.as_raw()
    }

    /// Releases the back buffers. Call before dropping the swapchain so the
    /// device can clean up their views.
    pub fn destroy(mut self, device: &mut Device) -> Result<()> {
        for buffer in self.buffers.drain(..) {
            device.destroy_texture(buffer);
        }
        device.flush()
    }
}

fn window_handle(window: &impl HasWindowHandle) -> Result<HWND> {
    let handle = window
        .window_handle()
        .map_err(|e| Error::Config(format!("the window has no usable handle: {e}")))?;
    match handle.as_raw() {
        RawWindowHandle::Win32(handle) => Ok(HWND(handle.hwnd.get() as *mut c_void)),
        other => Err(Error::Unsupported(format!("not a Win32 window: {other:?}"))),
    }
}

fn tearing_supported(dxgi: &IDXGIFactory6) -> bool {
    let mut allowed = BOOL(0);
    // SAFETY: the out pointer is a BOOL, as documented for this feature.
    let result = unsafe {
        dxgi.CheckFeatureSupport(
            DXGI_FEATURE_PRESENT_ALLOW_TEARING,
            (&mut allowed as *mut BOOL).cast(),
            size_of::<BOOL>() as u32,
        )
    };
    result.is_ok() && allowed.as_bool()
}
