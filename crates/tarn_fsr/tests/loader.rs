//! Smoke test of the loader and of the bindings against the real SDK DLLs.
//!
//! The DLLs are not part of the repository. The tests that need them look for
//! `amd_fidelityfx_loader_dx12.dll` in `FSR_SDK_DIR` (the SDK root, the same
//! setting `cargo xtask stage` uses) and then on the normal DLL search path, and
//! pass without doing anything when it is not found. What a machine supports
//! differs, so the tests assert only what holds everywhere and print the rest:
//! run with `-- --nocapture` to see the provider versions and the result of
//! creating each kind of context.

#![allow(missing_docs)]

use std::ffi::{CStr, c_char};
use std::path::Path;
use std::ptr;

use tarn_core::Error;
use tarn_fsr::Api;
use tarn_fsr::sys::*;
use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
use windows::Win32::Graphics::Direct3D12::{D3D12CreateDevice, ID3D12Device};
use windows::core::Interface;

fn api() -> Option<Api> {
    if let Some(sdk) = std::env::var_os("FSR_SDK_DIR") {
        let dll = Path::new(&sdk).join("Kits/FidelityFX/signedbin").join(Api::DLL_NAME);
        let api = Api::load_from(&dll).expect("FSR_SDK_DIR is set but the loader DLL did not load");
        return Some(api);
    }
    match Api::load() {
        Ok(api) => Some(api),
        Err(e) => {
            eprintln!("skipped: {e}");
            None
        }
    }
}

fn device() -> Option<ID3D12Device> {
    let mut device: Option<ID3D12Device> = None;
    // SAFETY: Plain D3D12 device creation on the default adapter; `device` receives the result.
    match unsafe { D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut device) } {
        Ok(()) => device,
        Err(e) => {
            eprintln!("skipped: no Direct3D 12 device ({e})");
            None
        }
    }
}

/// Receives the SDK's debug messages.
unsafe extern "C" fn print_message(kind: u32, message: *const u16) {
    let mut length = 0;
    // SAFETY: The SDK passes a NUL-terminated wide string that is valid during the call.
    let text = unsafe {
        while *message.add(length) != 0 {
            length += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(message, length))
    };
    println!("  sdk message (type {kind}): {text}");
}

#[test]
fn missing_dll_is_reported_as_unsupported() {
    let result = Api::load_from(Path::new("no-such-folder/amd_fidelityfx_loader_dx12.dll"));
    assert!(matches!(result, Err(Error::Unsupported(_))), "{result:?}");
}

#[test]
fn null_context_query_returns_a_code_and_a_defined_output() {
    let Some(api) = api() else { return };

    let mut phase_count = -1;
    let mut desc = ffxQueryDescUpscaleGetJitterPhaseCount {
        renderWidth: 1280,
        displayWidth: 1920,
        pOutPhaseCount: &mut phase_count,
        ..Default::default()
    };
    // SAFETY: `desc` is a query descriptor with the right type id and no chain, and its output
    // pointer refers to a live `i32`. A null context asks for a context-free query.
    let code = unsafe { (api.query)(ptr::null_mut(), &mut desc.header) };
    println!("jitter phase count without a device: code {code}, {phase_count} phases");

    // With the upscaler DLL next to the loader the bundled provider answers: 8 * 1.5^2 phases.
    // Without it there is no provider, and the loader writes 0.
    match code {
        FFX_API_RETURN_OK => assert_eq!(phase_count, 18),
        FFX_API_RETURN_NO_PROVIDER => assert_eq!(phase_count, 0),
        other => panic!("unexpected return code {other}"),
    }
}

#[test]
fn provider_versions_can_be_enumerated() {
    let Some(api) = api() else { return };
    let Some(device) = device() else { return };

    let effects = [
        ("upscale", FFX_API_CREATE_CONTEXT_DESC_TYPE_UPSCALE),
        ("frame generation", FFX_API_CREATE_CONTEXT_DESC_TYPE_FRAMEGENERATION),
        (
            "frame generation swapchain",
            FFX_API_CREATE_CONTEXT_DESC_TYPE_FRAMEGENERATIONSWAPCHAIN_FOR_HWND_DX12,
        ),
        ("denoiser", FFX_API_CREATE_CONTEXT_DESC_TYPE_DENOISER),
        ("radiance cache", FFX_API_CREATE_CONTEXT_DESC_TYPE_RADIANCECACHE),
    ];
    for (name, create_desc_type) in effects {
        let mut count = 0u64;
        let mut desc = ffxQueryDescGetVersions {
            createDescType: create_desc_type,
            device: device.as_raw(),
            outputCount: &mut count,
            ..Default::default()
        };
        // SAFETY: A version query with a zero count and null arrays only writes the number of
        // versions to `count`. `device` is a live ID3D12Device.
        let code = unsafe { (api.query)(ptr::null_mut(), &mut desc.header) };
        assert_eq!(code, FFX_API_RETURN_OK, "{name}: counting versions");

        let capacity = usize::try_from(count).expect("version count");
        let mut ids = vec![0u64; capacity];
        let mut names = vec![ptr::null::<c_char>(); capacity];
        desc.versionIds = ids.as_mut_ptr();
        desc.versionNames = names.as_mut_ptr();
        // SAFETY: Both arrays have room for `count` elements, as announced in `count`.
        let code = unsafe { (api.query)(ptr::null_mut(), &mut desc.header) };
        assert_eq!(code, FFX_API_RETURN_OK, "{name}: listing versions");
        let returned = usize::try_from(count).expect("version count");
        assert!(returned <= capacity, "{name}: more versions than asked for");

        println!("{name}: {returned} version(s)");
        for (id, version_name) in ids.iter().zip(&names).take(returned) {
            assert!(!version_name.is_null(), "{name}: version without a name");
            // SAFETY: The SDK returns NUL-terminated strings that stay valid until the next call.
            let version_name = unsafe { CStr::from_ptr(*version_name) }.to_string_lossy();
            println!("  {id:#018x} {version_name}");
        }
    }
}

/// Creates a context from `desc` chained to the DX12 backend, reports the provider that was
/// picked, and destroys the context again. Returns the code `ffxCreateContext` returned.
fn create_and_destroy(
    api: &Api,
    device: &ID3D12Device,
    name: &str,
    desc: &mut ffxApiHeader,
) -> ffxReturnCode_t {
    let mut backend = ffxCreateBackendDX12Desc { device: device.as_raw(), ..Default::default() };
    // Append the backend to the end of the chain.
    let head: *mut ffxApiHeader = desc;
    let mut last = head;
    // SAFETY: The chain consists of live descriptors owned by the caller and ends with null.
    unsafe {
        while !(*last).pNext.is_null() {
            last = (*last).pNext;
        }
        (*last).pNext = &mut backend.header;
    }

    let mut context: ffxContext = ptr::null_mut();
    // SAFETY: `head` starts a chain of correctly typed create descriptors that outlive the
    // context; a null allocator selects malloc and free.
    let code = unsafe { (api.create_context)(&mut context, head, ptr::null()) };
    println!("{name}: ffxCreateContext returned {code}");

    if code == FFX_API_RETURN_OK {
        assert!(!context.is_null(), "{name}: successful creation must set the context");

        let mut version = ffxQueryGetProviderVersion::default();
        // SAFETY: `context` is live and `version` is a correctly typed query descriptor.
        let query_code = unsafe { (api.query)(&mut context, &mut version.header) };
        // Not every provider answers this query: a null name means "not reported".
        if version.versionName.is_null() {
            println!("{name}: provider version query returned {query_code} and no name");
        } else {
            // SAFETY: The SDK returns a NUL-terminated string that stays valid until the next
            // call.
            let version_name = unsafe { CStr::from_ptr(version.versionName) }.to_string_lossy();
            println!(
                "{name}: provider version query returned {query_code}: {:#018x} {version_name}",
                version.versionId
            );
        }

        // SAFETY: `context` is live, was created with the default allocator and is not used
        // again.
        let destroy_code = unsafe { (api.destroy_context)(&mut context, ptr::null()) };
        assert_eq!(destroy_code, FFX_API_RETURN_OK, "{name}: destroy");
    } else {
        assert!(context.is_null(), "{name}: failed creation must leave the context null");
    }

    // SAFETY: `last` is the caller's last descriptor. The context is gone, so the backend can
    // be unlinked before it goes out of scope.
    unsafe { (*last).pNext = ptr::null_mut() };
    code
}

#[test]
#[ignore = "creates real GPU contexts, which takes tens of seconds; run with --ignored"]
fn contexts_can_be_created_and_destroyed() {
    let Some(api) = api() else { return };
    let Some(device) = device() else { return };

    // The message callback is registered per effect, with a null context.
    let effects = [
        ("general", FFX_API_EFFECT_ID_GENERAL),
        ("upscale", FFX_API_EFFECT_ID_UPSCALE),
        ("frame generation", FFX_API_EFFECT_ID_FRAMEGENERATION),
        ("frame generation swapchain", FFX_API_EFFECT_ID_FRAMEGENERATIONSWAPCHAIN),
        ("denoiser", FFX_API_EFFECT_ID_DENOISER),
        ("radiance cache", FFX_API_EFFECT_ID_RADIANCECACHE),
    ];
    for (name, effect_id) in effects {
        let debug = ffxConfigureDescGlobalDebug {
            effectId: u64::from(effect_id),
            fpMessage: Some(print_message),
            debugLevel: FFX_API_CONFIGURE_GLOBALDEBUG_LEVEL_VERBOSE,
            ..Default::default()
        };
        // SAFETY: A global debug configure takes no context; the callback lives for the process.
        let code = unsafe { (api.configure)(ptr::null_mut(), &debug.header) };
        println!("{name}: global debug configure returned {code}");
    }

    let render = FfxApiDimensions2D { width: 1280, height: 720 };
    let display = FfxApiDimensions2D { width: 1920, height: 1080 };

    let mut version =
        ffxCreateContextDescUpscaleVersion { version: FFX_UPSCALER_VERSION, ..Default::default() };
    let mut upscale = ffxCreateContextDescUpscale {
        flags: FFX_UPSCALE_ENABLE_HIGH_DYNAMIC_RANGE
            | FFX_UPSCALE_ENABLE_DEPTH_INVERTED
            | FFX_UPSCALE_ENABLE_DEPTH_INFINITE
            | FFX_UPSCALE_ENABLE_AUTO_EXPOSURE
            | FFX_UPSCALE_ENABLE_DEBUG_CHECKING,
        maxRenderSize: render,
        maxUpscaleSize: display,
        fpMessage: Some(print_message),
        ..Default::default()
    };
    upscale.header.pNext = &mut version.header;
    create_and_destroy(&api, &device, "upscale", &mut upscale.header);

    let mut version = ffxCreateContextDescFrameGenerationVersion {
        version: FFX_FRAMEGENERATION_VERSION,
        ..Default::default()
    };
    let mut frame_generation = ffxCreateContextDescFrameGeneration {
        flags: FFX_FRAMEGENERATION_ENABLE_HIGH_DYNAMIC_RANGE
            | FFX_FRAMEGENERATION_ENABLE_DEPTH_INVERTED
            | FFX_FRAMEGENERATION_ENABLE_DEPTH_INFINITE
            | FFX_FRAMEGENERATION_ENABLE_DEBUG_CHECKING,
        displaySize: display,
        maxRenderSize: render,
        backBufferFormat: FFX_API_SURFACE_FORMAT_R10G10B10A2_UNORM,
        ..Default::default()
    };
    frame_generation.header.pNext = &mut version.header;
    create_and_destroy(&api, &device, "frame generation", &mut frame_generation.header);

    let mut denoiser = ffxCreateContextDescDenoiser {
        version: FFX_DENOISER_VERSION,
        maxRenderSize: render,
        signalFlags: FFX_DENOISER_SIGNAL_INDIRECT_DIFFUSE | FFX_DENOISER_SIGNAL_INDIRECT_SPECULAR,
        ..Default::default()
    };
    create_and_destroy(&api, &device, "denoiser", &mut denoiser.header);

    let mut radiance_cache = ffxCreateContextDescRadianceCache {
        version: FFX_RADIANCECACHE_VERSION,
        maxInferenceSampleCount: render.width * render.height,
        maxTrainingSampleCount: 32768,
        ..Default::default()
    };
    create_and_destroy(&api, &device, "radiance cache", &mut radiance_cache.header);
}
