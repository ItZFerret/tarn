//! FSR frame generation: showing a made-up frame between every two rendered
//! ones.
//!
//! Frame generation looks at two finished frames, and at the depth and
//! motion vectors of the newer one, and synthesizes the frame that would lie
//! halfway between them. The display then shows twice as many frames as the
//! renderer produces. The price is latency: a rendered frame is held back
//! until the generated frame before it has been shown.
//!
//! The work is split between two FSR objects:
//!
//! - a *swapchain* that stands in for the window's own. The application
//!   presents rendered frames to it as usual; it generates the in-between
//!   frames on a thread of its own and presents both at an even pace.
//! - a *frame generation context* that does the image processing, which the
//!   swapchain calls into.
//!
//! [`FrameGenerator`] owns both. Create it instead of a plain
//! [`Swapchain`], call [`prepare`](FrameGenerator::prepare) once per frame
//! before presenting, and [`destroy`](FrameGenerator::destroy) it together
//! with the swapchain.
//!
//! # User interface
//!
//! A user interface drawn into the back buffer would be interpolated along
//! with the scene, and text and hard edges smear when they are. Draw it
//! instead into the texture [`ui_layer`](FrameGenerator::ui_layer) returns:
//! the swapchain then blends it over every frame it shows, rendered and
//! generated alike, without interpolating it.

use std::ffi::c_void;
use std::ptr;
use std::sync::Arc;
use std::sync::atomic::{AtomicPtr, AtomicU64, Ordering};

use raw_window_handle::HasWindowHandle;
use tarn_core::{Error, Handle, Result};
use tarn_rhi::{Device, Format, ResourceState, Swapchain, Texture, TextureDesc, TextureUsage};
use tracing::{info, warn};
use windows::Win32::Graphics::Dxgi::IDXGISwapChain4;
use windows::core::Interface;

use crate::antilag::{self, AntiLag};
use crate::loader::Api;
use crate::sys;
use crate::upscaler::{check, texture_resource};

/// What frame generation needs to know about a rendered frame, besides the
/// frame itself (which it takes from the swapchain).
#[derive(Clone, Copy, Debug)]
pub struct GenerationFrame {
    /// The frame's depth buffer (reversed, infinite far plane), at render
    /// resolution.
    pub depth: Handle<Texture>,
    /// Motion vectors: previous minus current texture coordinate, without
    /// jitter, in the first two channels.
    pub motion: Handle<Texture>,
    /// Size of both in pixels.
    pub render_size: [u32; 2],
    /// The sub-pixel jitter the frame was rendered with, in pixels.
    pub jitter: [f32; 2],
    /// Seconds since the previous frame.
    pub delta_time: f32,
    /// Distance to the camera's near plane.
    pub near: f32,
    /// The camera's vertical field of view in radians.
    pub fov_y: f32,
    /// Set when the view changed abruptly, so the previous frame must not be
    /// blended with this one.
    pub reset: bool,
    /// The camera's position and its right, up and forward directions in
    /// world space.
    pub camera: [[f32; 3]; 4],
}

/// What the swapchain's generation callback needs, at an address that stays
/// put (the swapchain calls back from its own thread).
struct Shared {
    dispatch: sys::PfnFfxDispatch,
    /// The frame generation context, or null while there is none.
    context: AtomicPtr<c_void>,
    /// How many frames have been generated.
    generated: AtomicU64,
}

/// Called by the swapchain when it wants an in-between frame: forwards the
/// request to the frame generation context.
unsafe extern "C" fn generate(
    params: *mut sys::ffxDispatchDescFrameGeneration,
    user: *mut c_void,
) -> sys::ffxReturnCode_t {
    // SAFETY: `user` is the `Shared` this callback was registered with,
    // which outlives the swapchain's use of it: frame generation is
    // configured off, which waits for the swapchain's work to finish,
    // before the context or the `Shared` go away.
    let shared = unsafe { &*user.cast::<Shared>() };
    let mut context = shared.context.load(Ordering::Acquire);
    if context.is_null() || params.is_null() {
        return sys::FFX_API_RETURN_ERROR_PARAMETER;
    }
    shared.generated.fetch_add(1, Ordering::Relaxed);
    // SAFETY: `params` is a live dispatch descriptor filled in by the
    // swapchain, and the context is live (see above).
    unsafe { (shared.dispatch)(&raw mut context, &raw const (*params).header) }
}

/// FSR frame generation for one window: a made-up frame is shown between
/// every two rendered ones, so the display shows twice as many frames as the
/// renderer produces (at the price of holding each rendered frame back a
/// little).
///
/// This owns the FSR swapchain that stands in for the window's own and the
/// context that synthesizes the in-between frames. Create it instead of a
/// plain [`Swapchain`] with [`new`](Self::new), call
/// [`prepare`](Self::prepare) once per frame before presenting, and
/// [`destroy`](Self::destroy) it together with the swapchain.
pub struct FrameGenerator {
    api: Api,
    swapchain_context: sys::ffxContext,
    shared: Box<Shared>,
    /// The `IDXGISwapChain4*` of the frame-generation swapchain. Owned by the
    /// [`Swapchain`] that [`new`](Self::new) returned.
    swapchain: *mut c_void,
    display_size: [u32; 2],
    frame_id: u64,
    /// The texture the user interface is drawn into, once asked for.
    ui: Option<Handle<Texture>>,
    /// Whether [`ui_layer`](Self::ui_layer) was called since the last
    /// [`prepare`](Self::prepare).
    ui_drawn: bool,
    /// The Anti-Lag 2 state this generator's swapchain was told about, and
    /// whether it was told Anti-Lag 2 is on.
    anti_lag: Option<(Arc<antilag::Shared>, Option<bool>)>,
    /// Whether in-between frames are generated. Can be changed at any time;
    /// takes effect with the next [`prepare`](Self::prepare).
    pub enabled: bool,
}

impl FrameGenerator {
    /// Creates a window's swapchain with frame generation built in, in place
    /// of [`Swapchain::new`], and the generator that drives it.
    ///
    /// Returns [`Error::Unsupported`] when the FSR DLLs are missing or refuse
    /// this GPU; the caller should then create a plain swapchain.
    pub fn new(
        device: &mut Device,
        window: &impl HasWindowHandle,
        width: u32,
        height: u32,
    ) -> Result<(Swapchain, Self)> {
        let api = Api::load()?;
        let mut swapchain_context: sys::ffxContext = ptr::null_mut();
        let mut raw = ptr::null_mut();
        // SAFETY: the closure returns the swapchain FSR created for the
        // window, description and queue it was given, with the one reference
        // FSR hands to the application.
        let swapchain = unsafe {
            Swapchain::new_with(device, window, width, height, |params| {
                let mut version = sys::ffxCreateContextDescFrameGenerationSwapChainVersionDX12 {
                    version: sys::FFX_FRAMEGENERATION_SWAPCHAIN_DX12_VERSION,
                    ..Default::default()
                };
                let mut create = sys::ffxCreateContextDescFrameGenerationSwapChainForHwndDX12 {
                    swapchain: &raw mut raw,
                    hwnd: params.hwnd,
                    desc: params.desc,
                    fullscreenDesc: ptr::null_mut(),
                    dxgiFactory: params.factory,
                    gameQueue: params.queue,
                    ..Default::default()
                };
                create.header.pNext = &raw mut version.header;
                // The descriptor chain is two live, correctly typed
                // structures; the pointers in it are live for the call.
                let code = (api.create_context)(
                    &raw mut swapchain_context,
                    &raw mut create.header,
                    ptr::null(),
                );
                check(code, "frame generation swapchain creation")?;
                if raw.is_null() || swapchain_context.is_null() {
                    return Err(Error::Unsupported("FSR returned no swapchain".into()));
                }
                Ok(raw)
            })
        };
        let swapchain = match swapchain {
            Ok(swapchain) => swapchain,
            Err(error) => {
                if !swapchain_context.is_null() {
                    // SAFETY: the context was just created and nothing uses it.
                    unsafe { (api.destroy_context)(&raw mut swapchain_context, ptr::null()) };
                }
                return Err(error);
            }
        };

        let shared = Box::new(Shared {
            dispatch: api.dispatch,
            context: AtomicPtr::new(ptr::null_mut()),
            generated: AtomicU64::new(0),
        });
        let (width, height) = swapchain.size();
        let mut generator = Self {
            api,
            swapchain_context,
            shared,
            swapchain: raw,
            display_size: [width, height],
            frame_id: 0,
            ui: None,
            ui_drawn: false,
            anti_lag: None,
            enabled: true,
        };
        if let Err(error) = generator.create_context(device) {
            // Without its context the generator is only a swapchain to
            // release in the right order.
            if let Err(error) = generator.destroy(device, swapchain) {
                warn!("while backing out of frame generation: {error}");
            }
            return Err(error);
        }
        info!(width, height, "FSR frame generation is available");
        Ok((swapchain, generator))
    }

    /// Creates the frame generation context for the current display size.
    fn create_context(&mut self, device: &Device) -> Result<()> {
        let mut backend =
            sys::ffxCreateBackendDX12Desc { device: device.raw_device(), ..Default::default() };
        let mut version = sys::ffxCreateContextDescFrameGenerationVersion {
            version: sys::FFX_FRAMEGENERATION_VERSION,
            ..Default::default()
        };
        version.header.pNext = &raw mut backend.header;
        let size =
            sys::FfxApiDimensions2D { width: self.display_size[0], height: self.display_size[1] };
        let mut create = sys::ffxCreateContextDescFrameGeneration {
            flags: sys::FFX_FRAMEGENERATION_ENABLE_DEPTH_INVERTED
                | sys::FFX_FRAMEGENERATION_ENABLE_DEPTH_INFINITE,
            displaySize: size,
            maxRenderSize: size,
            backBufferFormat: sys::FFX_API_SURFACE_FORMAT_R8G8B8A8_UNORM,
            ..Default::default()
        };
        create.header.pNext = &raw mut version.header;
        let mut context: sys::ffxContext = ptr::null_mut();
        // SAFETY: the descriptor chain is three live, correctly typed
        // structures linked through `pNext`; the device pointer is a live
        // `ID3D12Device`; a null allocator selects the default one.
        let code = unsafe {
            (self.api.create_context)(&raw mut context, &raw mut create.header, ptr::null())
        };
        check(code, "frame generation context creation")?;
        if context.is_null() {
            return Err(Error::Unsupported("FSR returned no frame generation context".into()));
        }
        self.shared.context.store(context, Ordering::Release);
        Ok(())
    }

    /// The frame generation context, or null while there is none.
    fn context(&self) -> sys::ffxContext {
        self.shared.context.load(Ordering::Acquire)
    }

    /// Tells the swapchain whether to generate frames from now on. Turning
    /// generation off waits for the swapchain to finish what it is doing.
    fn configure(&mut self, on: bool) -> Result<()> {
        let user: *const Shared = &raw const *self.shared;
        let configure = sys::ffxConfigureDescFrameGeneration {
            swapChain: self.swapchain,
            frameGenerationCallback: Some(generate),
            frameGenerationCallbackUserContext: user.cast_mut().cast(),
            frameGenerationEnabled: on,
            generationRect: sys::FfxApiRect2D {
                left: 0,
                top: 0,
                width: self.display_size[0] as i32,
                height: self.display_size[1] as i32,
            },
            frameID: self.frame_id,
            ..Default::default()
        };
        let mut context = self.context();
        // SAFETY: the descriptor is live and correctly typed, the swapchain
        // pointer is the live frame-generation swapchain, and the callback's
        // user pointer stays valid until generation is configured off.
        let code = unsafe { (self.api.configure)(&raw mut context, &raw const configure.header) };
        check(code, "frame generation configuration")
    }

    /// Whether in-between frames are being made: [`enabled`](Self::enabled)
    /// is set and the context exists.
    pub fn active(&self) -> bool {
        self.enabled && !self.context().is_null()
    }

    /// How many frames have been generated since creation.
    pub fn generated_frames(&self) -> u64 {
        self.shared.generated.load(Ordering::Relaxed)
    }

    /// The texture to draw this frame's user interface into, in place of the
    /// back buffer: display-sized, [`Format::Rgba8Unorm`] holding
    /// sRGB-encoded color with premultiplied alpha, like the back buffer.
    /// Clear it to transparent and draw the interface over that, then leave
    /// it in the [`ResourceState::ShaderRead`] state before
    /// [`prepare`](Self::prepare).
    ///
    /// The swapchain blends it over every frame it shows, rendered and
    /// generated alike (also while generation is off), so the interface is
    /// never interpolated. It is shown only in frames whose
    /// [`prepare`](Self::prepare) followed a call to this; skip the call in
    /// frames without an interface.
    pub fn ui_layer(&mut self, device: &mut Device) -> Result<Handle<Texture>> {
        let [width, height] = self.display_size;
        if let Some(ui) = self.ui {
            let desc = device.texture_desc(ui);
            if (desc.width, desc.height) == (width, height) {
                self.ui_drawn = true;
                return Ok(ui);
            }
            device.destroy_texture(ui);
            self.ui = None;
        }
        let ui = device.create_texture(&TextureDesc::new_2d(
            "frame generation UI layer",
            width,
            height,
            Format::Rgba8Unorm,
            TextureUsage::RENDER_TARGET | TextureUsage::SAMPLED,
        ))?;
        self.ui = Some(ui);
        self.ui_drawn = true;
        Ok(ui)
    }

    /// Hands the user interface layer to the swapchain for the frame about
    /// to be presented, or tells it there is none.
    fn register_ui(&mut self, device: &mut Device) -> Result<()> {
        let ui = self.ui.filter(|_| std::mem::take(&mut self.ui_drawn));
        let register = match ui {
            Some(ui) => {
                device.transition_texture(ui, ResourceState::ShaderRead);
                sys::ffxConfigureDescFrameGenerationSwapChainRegisterUiResourceDX12 {
                    uiResource: texture_resource(
                        device,
                        ui,
                        sys::FFX_API_RESOURCE_STATE_PIXEL_COMPUTE_READ,
                        false,
                    ),
                    // With double buffering the swapchain copies the layer
                    // when the frame is presented, so the one texture can be
                    // drawn again straight away.
                    flags: sys::FFX_FRAMEGENERATION_UI_COMPOSITION_FLAG_USE_PREMUL_ALPHA
                        | sys::FFX_FRAMEGENERATION_UI_COMPOSITION_FLAG_ENABLE_INTERNAL_UI_DOUBLE_BUFFERING,
                    ..Default::default()
                }
            }
            None => Default::default(),
        };
        // SAFETY: the descriptor is live and correctly typed; the resource
        // in it is null or a live texture in the state named, which stays
        // alive until the swapchain has copied it (it is destroyed through
        // the device, which waits for submitted work).
        let code = unsafe {
            (self.api.configure)(&raw mut self.swapchain_context, &raw const register.header)
        };
        check(code, "UI layer registration")
    }

    /// Lets the frame-generation swapchain take part in AMD Anti-Lag 2:
    /// it then tells the driver which of the frames it presents are
    /// generated. Call once, after creating both; the generator follows
    /// [`AntiLag::update`] from then on, and keeps what it needs of
    /// `anti_lag` until it is destroyed.
    pub fn link_anti_lag(&mut self, anti_lag: &AntiLag) {
        self.anti_lag = Some((Arc::clone(anti_lag.shared()), None));
        self.sync_anti_lag();
    }

    /// Tells the swapchain whether Anti-Lag 2 is on, if that changed. The
    /// swapchain reads this from its private data when presenting.
    fn sync_anti_lag(&mut self) {
        let Some((shared, told)) = &mut self.anti_lag else {
            return;
        };
        let enabled = shared.enabled.load(Ordering::Acquire);
        if *told == Some(enabled) {
            return;
        }
        let data = antilag::SwapchainData { context: shared.context(), enabled };
        // SAFETY: `self.swapchain` is the live frame-generation swapchain
        // (it is cleared before the swapchain is released).
        let Some(swapchain) = (unsafe { IDXGISwapChain4::from_raw_borrowed(&self.swapchain) })
        else {
            return;
        };
        // SAFETY: DXGI copies the 16 bytes of `data`. The context pointer in
        // them stays valid while the swapchain can use it: `self.anti_lag`
        // keeps it alive until the swapchain is gone.
        let set = unsafe {
            swapchain.SetPrivateData(
                &antilag::IID_ANTI_LAG_DATA,
                size_of::<antilag::SwapchainData>() as u32,
                (&raw const data).cast(),
            )
        };
        match set {
            Ok(()) => *told = Some(enabled),
            Err(error) => {
                warn!("could not link Anti-Lag 2 to frame generation: {error}");
                // Do not try again every frame.
                *told = Some(enabled);
            }
        }
    }

    /// Readies the swapchain for the frame about to be presented: call once
    /// per frame, after rendering into the back buffer (and the user
    /// interface into [`ui_layer`](Self::ui_layer)) and before
    /// [`Device::submit`]. `frame` describes what was rendered; pass `None`
    /// for a frame that cannot be interpolated (one without depth and motion
    /// vectors), which is then shown without a generated frame before it.
    ///
    /// Records into the device's open command list and restores its pipeline
    /// state afterwards.
    pub fn prepare(&mut self, device: &mut Device, frame: Option<&GenerationFrame>) -> Result<()> {
        self.sync_anti_lag();
        self.register_ui(device)?;
        let mut context = self.context();
        if context.is_null() {
            return Ok(());
        }
        self.frame_id += 1;
        let frame = frame.filter(|_| self.enabled);
        self.configure(frame.is_some())?;
        let Some(frame) = frame else {
            return Ok(());
        };

        device.read_textures(&[frame.depth, frame.motion]);
        let read = sys::FFX_API_RESOURCE_STATE_PIXEL_COMPUTE_READ;
        let [width, height] = frame.render_size;
        let [position, right, up, forward] = frame.camera;
        let prepare = sys::ffxDispatchDescFrameGenerationPrepareV2 {
            frameID: self.frame_id,
            commandList: device.raw_command_list(),
            renderSize: sys::FfxApiDimensions2D { width, height },
            jitterOffset: sys::FfxApiFloatCoords2D { x: frame.jitter[0], y: frame.jitter[1] },
            // Motion vectors are in texture coordinates; FSR wants pixels.
            motionVectorScale: sys::FfxApiFloatCoords2D { x: width as f32, y: height as f32 },
            frameTimeDelta: (frame.delta_time * 1000.0).max(0.01),
            reset: frame.reset,
            cameraNear: frame.near,
            cameraFar: f32::MAX,
            cameraFovAngleVertical: frame.fov_y,
            viewSpaceToMetersFactor: 1.0,
            depth: texture_resource(device, frame.depth, read, false),
            motionVectors: texture_resource(device, frame.motion, read, false),
            cameraPosition: position,
            cameraRight: right,
            cameraUp: up,
            cameraForward: forward,
            ..Default::default()
        };
        // SAFETY: the descriptor is live and correctly typed; both resource
        // pointers refer to live textures in the state named; the command
        // list is open.
        let code = unsafe { (self.api.dispatch)(&raw mut context, &raw const prepare.header) };
        // FSR bound its own heaps, root signature and pipelines.
        device.restore_state();
        check(code, "frame generation preparation")
    }

    /// Stops generation and frees the context, which is sized for the
    /// display. Call before [`Swapchain::resize`], and
    /// [`resized`](Self::resized) after it.
    pub fn release_context(&mut self) -> Result<()> {
        let mut context = self.context();
        if context.is_null() {
            return Ok(());
        }
        // Turning generation off waits for the swapchain's own thread to
        // finish with the context.
        let configured = self.configure(false);
        self.shared.context.store(ptr::null_mut(), Ordering::Release);
        // SAFETY: the context is live, nothing uses it any more, and it is
        // destroyed exactly once (the shared pointer was cleared above).
        let code = unsafe { (self.api.destroy_context)(&raw mut context, ptr::null()) };
        configured.and(check(code, "frame generation context destruction"))
    }

    /// Makes a new context for the swapchain's new size: see
    /// [`release_context`](Self::release_context).
    pub fn resized(&mut self, device: &Device, swapchain: &Swapchain) -> Result<()> {
        let (width, height) = swapchain.size();
        self.display_size = [width, height];
        if self.context().is_null() { self.create_context(device) } else { Ok(()) }
    }

    /// Shuts frame generation down and releases the swapchain it drives.
    /// The two must go together and in a particular order, which is why this
    /// takes the swapchain.
    pub fn destroy(mut self, device: &mut Device, swapchain: Swapchain) -> Result<()> {
        // Finish what is in flight, then: generation off, its context, the
        // swapchain's context, and last the swapchain itself.
        device.flush()?;
        if let Some(ui) = self.ui.take() {
            device.destroy_texture(ui);
        }
        let released = self.release_context();
        let mut code = sys::FFX_API_RETURN_OK;
        if !self.swapchain_context.is_null() {
            // SAFETY: the swapchain context is live and destroyed exactly
            // once; the frame generation context that used it is gone.
            code =
                unsafe { (self.api.destroy_context)(&raw mut self.swapchain_context, ptr::null()) };
            self.swapchain_context = ptr::null_mut();
        }
        self.swapchain = ptr::null_mut();
        let destroyed = swapchain.destroy(device);
        // The swapchain, and its use of the Anti-Lag 2 context, is gone:
        // dropping `self` may now release that context.
        released.and(check(code, "frame generation swapchain destruction")).and(destroyed)
    }
}

impl Drop for FrameGenerator {
    fn drop(&mut self) {
        if !self.context().is_null() || !self.swapchain_context.is_null() {
            // Destroying the contexts here could run after the swapchain is
            // gone, which the SDK does not allow; leaking them is the safe
            // thing left to do. The swapchain may also still be presenting
            // with the Anti-Lag 2 context, so that is leaked too.
            warn!("an FSR frame generator was dropped without `destroy`; leaking its contexts");
            std::mem::forget(self.anti_lag.take());
        }
    }
}
