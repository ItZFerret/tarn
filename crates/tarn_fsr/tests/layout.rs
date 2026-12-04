//! Layout test for `tarn_fsr::sys`.
//!
//! GENERATED FILE: this is the unmodified output of `probe.exe --rust`
//! (`crates/tarn_fsr/probe/probe.cpp`), a C++ program that includes the real AMD
//! FidelityFX SDK headers. Every number below was printed by that program; do not
//! edit them by hand. To regenerate, see `crates/tarn_fsr/probe/README.md`.
//!
//! For every mirrored structure the test checks its size, its alignment, the
//! offset of every field and the type of every field (pointers and callbacks
//! only as "is a raw pointer or a nullable `unsafe extern "C" fn`"). For every
//! mirrored constant it checks the value and the Rust type. It also runs the Rust
//! ports of the inline helpers of the C headers against results computed by the
//! originals.

#![allow(non_snake_case, missing_docs)]

use std::mem::{align_of, offset_of, size_of};

use tarn_fsr::sys::*;

/// Implemented for the Rust types a C pointer may be mirrored as.
trait Pointer {}
impl<T: ?Sized> Pointer for *mut T {}
impl<T: ?Sized> Pointer for *const T {}
macro_rules! callback_pointers {
    ($(($($arg:ident),*)),* $(,)?) => {
        $(impl<R, $($arg),*> Pointer for Option<unsafe extern "C" fn($($arg),*) -> R> {})*
    };
}
callback_pointers!(
    (),
    (A),
    (A, B),
    (A, B, C),
    (A, B, C, D),
    (A, B, C, D, E),
    (A, B, C, D, E, F),
    (A, B, C, D, E, F, G),
);

fn assert_pointer<S, F: Pointer>(_field: fn(&S) -> &F) {
    assert_eq!(size_of::<F>(), size_of::<*mut u8>());
    assert_eq!(align_of::<F>(), align_of::<*mut u8>());
}

macro_rules! field_type {
    ($t:ident, $field:ident, ptr) => {
        assert_pointer::<$t, _>(|s| &s.$field);
    };
    ($t:ident, $field:ident, $ty:ty) => {
        // Fails to compile when the field does not have exactly this type.
        let _: fn(&$t) -> &$ty = |s| &s.$field;
    };
}

macro_rules! layout {
    (
        $t:ident, size = $size:expr, align = $align:expr,
        $($field:ident: [$($kind:tt)*] => $offset:expr,)*
    ) => {
        #[test]
        fn $t() {
            assert_eq!(size_of::<$t>(), $size, "size of {}", stringify!($t));
            assert_eq!(align_of::<$t>(), $align, "alignment of {}", stringify!($t));
            $(
                assert_eq!(
                    offset_of!($t, $field),
                    $offset,
                    "offset of {}.{}",
                    stringify!($t),
                    stringify!($field)
                );
                field_type!($t, $field, $($kind)*);
            )*
            // Exhaustive destructuring: fails to compile when the Rust struct has
            // a field the probe does not know about.
            let $t { $($field: _,)* } = <$t>::default();
        }
    };
}

macro_rules! consts {
    (fn $name:ident; $($ty:ident $constant:ident = $value:expr;)*) => {
        #[test]
        fn $name() {
            $(
                let value: $ty = $constant;
                assert_eq!(u64::from(value), $value, "{}", stringify!($constant));
            )*
        }
    };
}

macro_rules! exprs {
    (fn $name:ident; $($actual:expr => $value:expr;)*) => {
        #[test]
        fn $name() {
            $(
                assert_eq!(u64::from($actual), $value, "{}", stringify!($actual));
            )*
        }
    };
}

macro_rules! default_types {
    (fn $name:ident; $($t:ident = $value:expr;)*) => {
        #[test]
        fn $name() {
            $(
                assert_eq!(<$t>::default().header.type_, $value, "{}", stringify!($t));
            )*
        }
    };
}

layout! {
    ffxApiHeader, size = 16, align = 8,
    type_: [u64] => 0,
    pNext: [ptr] => 8,
}

layout! {
    ffxConfigureDescGlobalDebug, size = 40, align = 8,
    header: [ffxApiHeader] => 0,
    effectId: [u64] => 16,
    fpMessage: [ptr] => 24,
    debugLevel: [u32] => 32,
}

layout! {
    ffxQueryDescGetVersions, size = 56, align = 8,
    header: [ffxApiHeader] => 0,
    createDescType: [u64] => 16,
    device: [ptr] => 24,
    outputCount: [ptr] => 32,
    versionIds: [ptr] => 40,
    versionNames: [ptr] => 48,
}

layout! {
    ffxOverrideVersion, size = 24, align = 8,
    header: [ffxApiHeader] => 0,
    versionId: [u64] => 16,
}

layout! {
    ffxQueryGetProviderVersion, size = 32, align = 8,
    header: [ffxApiHeader] => 0,
    versionId: [u64] => 16,
    versionName: [ptr] => 24,
}

layout! {
    ffxAllocationCallbacks, size = 24, align = 8,
    pUserData: [ptr] => 0,
    alloc: [ptr] => 8,
    dealloc: [ptr] => 16,
}

layout! {
    ffxConfigureDescGlobalDebug1, size = 32, align = 8,
    header: [ffxApiHeader] => 0,
    fpMessage: [ptr] => 16,
    debugLevel: [u32] => 24,
}

layout! {
    FfxApiDimensions2D, size = 8, align = 4,
    width: [u32] => 0,
    height: [u32] => 4,
}

layout! {
    FfxApiFloatCoords2D, size = 8, align = 4,
    x: [f32] => 0,
    y: [f32] => 4,
}

layout! {
    FfxApiFloatCoords3D, size = 12, align = 4,
    x: [f32] => 0,
    y: [f32] => 4,
    z: [f32] => 8,
}

layout! {
    FfxApiRect2D, size = 16, align = 4,
    left: [i32] => 0,
    top: [i32] => 4,
    width: [i32] => 8,
    height: [i32] => 12,
}

layout! {
    FfxApiResourceDescription, size = 32, align = 4,
    type_: [u32] => 0,
    format: [u32] => 4,
    width: [u32] => 8,
    height: [u32] => 12,
    depth: [u32] => 16,
    mipCount: [u32] => 20,
    flags: [u32] => 24,
    usage: [u32] => 28,
}

layout! {
    FfxApiResource, size = 48, align = 8,
    resource: [ptr] => 0,
    description: [FfxApiResourceDescription] => 8,
    state: [u32] => 40,
}

layout! {
    FfxApiEffectMemoryUsage, size = 16, align = 8,
    totalUsageInBytes: [u64] => 0,
    aliasableUsageInBytes: [u64] => 8,
}

layout! {
    FfxApiConstantBufferAllocation, size = 56, align = 8,
    resource: [FfxApiResource] => 0,
    handle: [u64] => 48,
}

layout! {
    FfxApiFloat4, size = 16, align = 4,
    x: [f32] => 0,
    y: [f32] => 4,
    z: [f32] => 8,
    w: [f32] => 12,
}

layout! {
    FfxApiMatrix4x4, size = 64, align = 4,
    rows: [[FfxApiFloat4; 4]] => 0,
}

layout! {
    FfxApiFloatBounds, size = 8, align = 4,
    min: [f32] => 0,
    max: [f32] => 4,
}

layout! {
    ffxCreateBackendDX12Desc, size = 24, align = 8,
    header: [ffxApiHeader] => 0,
    device: [ptr] => 16,
}

layout! {
    ffxCreateBackendDX12AllocationCallbacksDesc, size = 56, align = 8,
    header: [ffxApiHeader] => 0,
    pfnFfxResourceAllocator: [ptr] => 16,
    pfnFfxResourceDeallocator: [ptr] => 24,
    pfnFfxHeapAllocator: [ptr] => 32,
    pfnFfxHeapDeallocator: [ptr] => 40,
    pfnFfxConstantBufferAllocator: [ptr] => 48,
}

consts! {
    fn core_constants;
    u32 FFX_API_RETURN_OK = 0;
    u32 FFX_API_RETURN_ERROR = 0x1;
    u32 FFX_API_RETURN_ERROR_UNKNOWN_DESCTYPE = 0x2;
    u32 FFX_API_RETURN_ERROR_RUNTIME_ERROR = 0x3;
    u32 FFX_API_RETURN_NO_PROVIDER = 0x4;
    u32 FFX_API_RETURN_ERROR_MEMORY = 0x5;
    u32 FFX_API_RETURN_ERROR_PARAMETER = 0x6;
    u32 FFX_API_RETURN_PROVIDER_NO_SUPPORT_NEW_DESCTYPE = 0x7;
    u32 FFX_API_EFFECT_MASK = 0xff0000;
    u32 FFX_API_BACKEND_MASK = 0xff000000;
    u32 FFX_API_EFFECT_ID_GENERAL = 0;
    u32 FFX_API_EFFECT_ID_UPSCALE = 0x10000;
    u32 FFX_API_EFFECT_ID_FRAMEGENERATION = 0x20000;
    u32 FFX_API_EFFECT_ID_FRAMEGENERATIONSWAPCHAIN = 0x30000;
    u32 FFX_API_EFFECT_ID_FRAMEGENERATIONSWAPCHAIN_VK = 0x40000;
    u32 FFX_API_EFFECT_ID_DENOISER = 0x50000;
    u32 FFX_API_EFFECT_ID_RADIANCECACHE = 0x60000;
    u32 FFX_API_EFFECT_COUNT = 0x6;
    u32 FFX_API_BACKEND_ID_DX12 = 0;
    u32 FFX_API_BACKEND_ID_VK = 0x1000000;
    u32 FFX_API_BACKEND_ID_XBOX = 0x2000000;
    u32 FFX_API_CONFIGURE_GLOBALDEBUG_LEVEL_SILENCE = 0;
    u32 FFX_API_CONFIGURE_GLOBALDEBUG_LEVEL_ERRORS = 0x1;
    u32 FFX_API_CONFIGURE_GLOBALDEBUG_LEVEL_WARNINGS = 0x2;
    u32 FFX_API_CONFIGURE_GLOBALDEBUG_LEVEL_VERBOSE = 0xfffffff;
    u32 FFX_API_MESSAGE_TYPE_ERROR = 0;
    u32 FFX_API_MESSAGE_TYPE_WARNING = 0x1;
    u32 FFX_API_MESSAGE_TYPE_COUNT = 0x2;
    u64 FFX_API_CONFIGURE_DESC_TYPE_GLOBALDEBUG1 = 0x1;
    u64 FFX_API_QUERY_DESC_TYPE_GET_VERSIONS = 0x4;
    u64 FFX_API_DESC_TYPE_OVERRIDE_VERSION = 0x5;
    u64 FFX_API_QUERY_DESC_TYPE_GET_PROVIDER_VERSION = 0x6;
    u64 FFX_API_CONFIGURE_DESC_TYPE_GLOBALDEBUG = 0x7;
    u64 FFX_API_CREATE_CONTEXT_DESC_TYPE_BACKEND_DX12 = 0x2;
    u64 FFX_API_CREATE_CONTEXT_DESC_TYPE_BACKEND_DX12_ALLOCATION_CALLBACKS = 0x3;
}

consts! {
    fn type_constants;
    u32 FFX_API_SURFACE_FORMAT_UNKNOWN = 0;
    u32 FFX_API_SURFACE_FORMAT_R32G32B32A32_TYPELESS = 0x1;
    u32 FFX_API_SURFACE_FORMAT_R32G32B32A32_UINT = 0x2;
    u32 FFX_API_SURFACE_FORMAT_R32G32B32A32_FLOAT = 0x3;
    u32 FFX_API_SURFACE_FORMAT_R16G16B16A16_FLOAT = 0x4;
    u32 FFX_API_SURFACE_FORMAT_R32G32B32_FLOAT = 0x5;
    u32 FFX_API_SURFACE_FORMAT_R32G32_FLOAT = 0x6;
    u32 FFX_API_SURFACE_FORMAT_R8_UINT = 0x7;
    u32 FFX_API_SURFACE_FORMAT_R32_UINT = 0x8;
    u32 FFX_API_SURFACE_FORMAT_R8G8B8A8_TYPELESS = 0x9;
    u32 FFX_API_SURFACE_FORMAT_R8G8B8A8_UNORM = 0xa;
    u32 FFX_API_SURFACE_FORMAT_R8G8B8A8_SNORM = 0xb;
    u32 FFX_API_SURFACE_FORMAT_R8G8B8A8_SRGB = 0xc;
    u32 FFX_API_SURFACE_FORMAT_B8G8R8A8_TYPELESS = 0xd;
    u32 FFX_API_SURFACE_FORMAT_B8G8R8A8_UNORM = 0xe;
    u32 FFX_API_SURFACE_FORMAT_B8G8R8A8_SRGB = 0xf;
    u32 FFX_API_SURFACE_FORMAT_R11G11B10_FLOAT = 0x10;
    u32 FFX_API_SURFACE_FORMAT_R10G10B10A2_UNORM = 0x11;
    u32 FFX_API_SURFACE_FORMAT_R16G16_FLOAT = 0x12;
    u32 FFX_API_SURFACE_FORMAT_R16G16_UINT = 0x13;
    u32 FFX_API_SURFACE_FORMAT_R16G16_SINT = 0x14;
    u32 FFX_API_SURFACE_FORMAT_R16_FLOAT = 0x15;
    u32 FFX_API_SURFACE_FORMAT_R16_UINT = 0x16;
    u32 FFX_API_SURFACE_FORMAT_R16_UNORM = 0x17;
    u32 FFX_API_SURFACE_FORMAT_R16_SNORM = 0x18;
    u32 FFX_API_SURFACE_FORMAT_R8_UNORM = 0x19;
    u32 FFX_API_SURFACE_FORMAT_R8G8_UNORM = 0x1a;
    u32 FFX_API_SURFACE_FORMAT_R8G8_UINT = 0x1b;
    u32 FFX_API_SURFACE_FORMAT_R32_FLOAT = 0x1c;
    u32 FFX_API_SURFACE_FORMAT_R9G9B9E5_SHAREDEXP = 0x1d;
    u32 FFX_API_SURFACE_FORMAT_R16G16B16A16_TYPELESS = 0x1e;
    u32 FFX_API_SURFACE_FORMAT_R32G32_TYPELESS = 0x1f;
    u32 FFX_API_SURFACE_FORMAT_R10G10B10A2_TYPELESS = 0x20;
    u32 FFX_API_SURFACE_FORMAT_R16G16_TYPELESS = 0x21;
    u32 FFX_API_SURFACE_FORMAT_R16_TYPELESS = 0x22;
    u32 FFX_API_SURFACE_FORMAT_R8_TYPELESS = 0x23;
    u32 FFX_API_SURFACE_FORMAT_R8G8_TYPELESS = 0x24;
    u32 FFX_API_SURFACE_FORMAT_R32_TYPELESS = 0x25;
    u32 FFX_API_SURFACE_FORMAT_R32G32_UINT = 0x26;
    u32 FFX_API_SURFACE_FORMAT_R8_SNORM = 0x27;
    u32 FFX_API_RESOURCE_USAGE_READ_ONLY = 0;
    u32 FFX_API_RESOURCE_USAGE_RENDERTARGET = 0x1;
    u32 FFX_API_RESOURCE_USAGE_UAV = 0x2;
    u32 FFX_API_RESOURCE_USAGE_DEPTHTARGET = 0x4;
    u32 FFX_API_RESOURCE_USAGE_INDIRECT = 0x8;
    u32 FFX_API_RESOURCE_USAGE_ARRAYVIEW = 0x10;
    u32 FFX_API_RESOURCE_USAGE_STENCILTARGET = 0x20;
    u32 FFX_API_RESOURCE_USAGE_DCC_RENDERTARGET = 0x8000;
    u32 FFX_API_RESOURCE_STATE_COMMON = 0x1;
    u32 FFX_API_RESOURCE_STATE_UNORDERED_ACCESS = 0x2;
    u32 FFX_API_RESOURCE_STATE_COMPUTE_READ = 0x4;
    u32 FFX_API_RESOURCE_STATE_PIXEL_READ = 0x8;
    u32 FFX_API_RESOURCE_STATE_PIXEL_COMPUTE_READ = 0xc;
    u32 FFX_API_RESOURCE_STATE_COPY_SRC = 0x10;
    u32 FFX_API_RESOURCE_STATE_COPY_DEST = 0x20;
    u32 FFX_API_RESOURCE_STATE_GENERIC_READ = 0x14;
    u32 FFX_API_RESOURCE_STATE_INDIRECT_ARGUMENT = 0x40;
    u32 FFX_API_RESOURCE_STATE_PRESENT = 0x80;
    u32 FFX_API_RESOURCE_STATE_RENDER_TARGET = 0x100;
    u32 FFX_API_RESOURCE_STATE_DEPTH_ATTACHMENT = 0x200;
    u32 FFX_API_RESOURCE_DIMENSION_TEXTURE_1D = 0;
    u32 FFX_API_RESOURCE_DIMENSION_TEXTURE_2D = 0x1;
    u32 FFX_API_RESOURCE_FLAGS_NONE = 0;
    u32 FFX_API_RESOURCE_FLAGS_ALIASABLE = 0x1;
    u32 FFX_API_RESOURCE_FLAGS_UNDEFINED = 0x2;
    u32 FFX_API_RESOURCE_TYPE_BUFFER = 0;
    u32 FFX_API_RESOURCE_TYPE_TEXTURE1D = 0x1;
    u32 FFX_API_RESOURCE_TYPE_TEXTURE2D = 0x2;
    u32 FFX_API_RESOURCE_TYPE_TEXTURE_CUBE = 0x3;
    u32 FFX_API_RESOURCE_TYPE_TEXTURE3D = 0x4;
    u32 FFX_API_BACKBUFFER_TRANSFER_FUNCTION_SRGB = 0;
    u32 FFX_API_BACKBUFFER_TRANSFER_FUNCTION_PQ = 0x1;
    u32 FFX_API_BACKBUFFER_TRANSFER_FUNCTION_SCRGB = 0x2;
    u32 FFX_RESOURCE_NAME_SIZE = 0x40;
    u32 FFX_API_MATRIX_ROW_MAJOR = 0;
    u32 FFX_API_MATRIX_COLUMN_MAJOR = 0x1;
    u32 FFX_API_MATRIX_ROW_VECTORS = 0;
    u32 FFX_API_MATRIX_COLUMN_VECTORS = 0x1;
}

default_types! {
    fn core_default_types;
    ffxConfigureDescGlobalDebug = 0x7;
    ffxConfigureDescGlobalDebug1 = 0x1;
    ffxQueryDescGetVersions = 0x4;
    ffxOverrideVersion = 0x5;
    ffxQueryGetProviderVersion = 0x6;
    ffxCreateBackendDX12Desc = 0x2;
    ffxCreateBackendDX12AllocationCallbacksDesc = 0x3;
}

layout! {
    ffxCreateContextDescUpscale, size = 48, align = 8,
    header: [ffxApiHeader] => 0,
    flags: [u32] => 16,
    maxRenderSize: [FfxApiDimensions2D] => 20,
    maxUpscaleSize: [FfxApiDimensions2D] => 28,
    fpMessage: [ptr] => 40,
}

layout! {
    ffxDispatchDescUpscale, size = 432, align = 8,
    header: [ffxApiHeader] => 0,
    commandList: [ptr] => 16,
    color: [FfxApiResource] => 24,
    depth: [FfxApiResource] => 72,
    motionVectors: [FfxApiResource] => 120,
    exposure: [FfxApiResource] => 168,
    reactive: [FfxApiResource] => 216,
    transparencyAndComposition: [FfxApiResource] => 264,
    output: [FfxApiResource] => 312,
    jitterOffset: [FfxApiFloatCoords2D] => 360,
    motionVectorScale: [FfxApiFloatCoords2D] => 368,
    renderSize: [FfxApiDimensions2D] => 376,
    upscaleSize: [FfxApiDimensions2D] => 384,
    enableSharpening: [bool] => 392,
    sharpness: [f32] => 396,
    frameTimeDelta: [f32] => 400,
    preExposure: [f32] => 404,
    reset: [bool] => 408,
    cameraNear: [f32] => 412,
    cameraFar: [f32] => 416,
    cameraFovAngleVertical: [f32] => 420,
    viewSpaceToMetersFactor: [f32] => 424,
    flags: [u32] => 428,
}

layout! {
    ffxQueryDescUpscaleGetUpscaleRatioFromQualityMode, size = 32, align = 8,
    header: [ffxApiHeader] => 0,
    qualityMode: [u32] => 16,
    pOutUpscaleRatio: [ptr] => 24,
}

layout! {
    ffxQueryDescUpscaleGetRenderResolutionFromQualityMode, size = 48, align = 8,
    header: [ffxApiHeader] => 0,
    displayWidth: [u32] => 16,
    displayHeight: [u32] => 20,
    qualityMode: [u32] => 24,
    pOutRenderWidth: [ptr] => 32,
    pOutRenderHeight: [ptr] => 40,
}

layout! {
    ffxQueryDescUpscaleGetJitterPhaseCount, size = 32, align = 8,
    header: [ffxApiHeader] => 0,
    renderWidth: [u32] => 16,
    displayWidth: [u32] => 20,
    pOutPhaseCount: [ptr] => 24,
}

layout! {
    ffxQueryDescUpscaleGetJitterOffset, size = 40, align = 8,
    header: [ffxApiHeader] => 0,
    index: [i32] => 16,
    phaseCount: [i32] => 20,
    pOutX: [ptr] => 24,
    pOutY: [ptr] => 32,
}

layout! {
    ffxDispatchDescUpscaleGenerateReactiveMask, size = 192, align = 8,
    header: [ffxApiHeader] => 0,
    commandList: [ptr] => 16,
    colorOpaqueOnly: [FfxApiResource] => 24,
    colorPreUpscale: [FfxApiResource] => 72,
    outReactive: [FfxApiResource] => 120,
    renderSize: [FfxApiDimensions2D] => 168,
    scale: [f32] => 176,
    cutoffThreshold: [f32] => 180,
    binaryValue: [f32] => 184,
    flags: [u32] => 188,
}

layout! {
    ffxConfigureDescUpscaleKeyValue, size = 40, align = 8,
    header: [ffxApiHeader] => 0,
    key: [u64] => 16,
    u64: [u64] => 24,
    ptr: [ptr] => 32,
}

layout! {
    ffxQueryDescUpscaleGetGPUMemoryUsage, size = 24, align = 8,
    header: [ffxApiHeader] => 0,
    gpuMemoryUsageUpscaler: [ptr] => 16,
}

layout! {
    ffxQueryDescUpscaleGetGPUMemoryUsageV2, size = 56, align = 8,
    header: [ffxApiHeader] => 0,
    device: [ptr] => 16,
    maxRenderSize: [FfxApiDimensions2D] => 24,
    maxUpscaleSize: [FfxApiDimensions2D] => 32,
    flags: [u32] => 40,
    gpuMemoryUsageUpscaler: [ptr] => 48,
}

layout! {
    ffxQueryDescUpscaleGetResourceRequirements, size = 32, align = 8,
    header: [ffxApiHeader] => 0,
    required_resources: [u64] => 16,
    optional_resources: [u64] => 24,
}

layout! {
    ffxCreateContextDescUpscaleVersion, size = 24, align = 8,
    header: [ffxApiHeader] => 0,
    version: [u32] => 16,
}

consts! {
    fn upscale_constants;
    u32 FFX_UPSCALER_VERSION_MAJOR = 0x4;
    u32 FFX_UPSCALER_VERSION_MINOR = 0x1;
    u32 FFX_UPSCALER_VERSION_PATCH = 0x2;
    u32 FFX_UPSCALER_VERSION = 0x1001002;
    u32 FFX_UPSCALE_QUALITY_MODE_NATIVEAA = 0;
    u32 FFX_UPSCALE_QUALITY_MODE_QUALITY = 0x1;
    u32 FFX_UPSCALE_QUALITY_MODE_BALANCED = 0x2;
    u32 FFX_UPSCALE_QUALITY_MODE_PERFORMANCE = 0x3;
    u32 FFX_UPSCALE_QUALITY_MODE_ULTRA_PERFORMANCE = 0x4;
    u32 FFX_UPSCALE_ENABLE_HIGH_DYNAMIC_RANGE = 0x1;
    u32 FFX_UPSCALE_ENABLE_DISPLAY_RESOLUTION_MOTION_VECTORS = 0x2;
    u32 FFX_UPSCALE_ENABLE_MOTION_VECTORS_JITTER_CANCELLATION = 0x4;
    u32 FFX_UPSCALE_ENABLE_DEPTH_INVERTED = 0x8;
    u32 FFX_UPSCALE_ENABLE_DEPTH_INFINITE = 0x10;
    u32 FFX_UPSCALE_ENABLE_AUTO_EXPOSURE = 0x20;
    u32 FFX_UPSCALE_ENABLE_DYNAMIC_RESOLUTION = 0x40;
    u32 FFX_UPSCALE_ENABLE_DEBUG_CHECKING = 0x80;
    u32 FFX_UPSCALE_ENABLE_NON_LINEAR_COLORSPACE = 0x100;
    u32 FFX_UPSCALE_ENABLE_DEBUG_VISUALIZATION = 0x200;
    u32 FFX_UPSCALE_FLAG_DRAW_DEBUG_VIEW = 0x1;
    u32 FFX_UPSCALE_FLAG_NON_LINEAR_COLOR_SRGB = 0x2;
    u32 FFX_UPSCALE_FLAG_NON_LINEAR_COLOR_PQ = 0x4;
    u32 FFX_UPSCALE_AUTOREACTIVEFLAGS_APPLY_TONEMAP = 0x1;
    u32 FFX_UPSCALE_AUTOREACTIVEFLAGS_APPLY_INVERSETONEMAP = 0x2;
    u32 FFX_UPSCALE_AUTOREACTIVEFLAGS_APPLY_THRESHOLD = 0x4;
    u32 FFX_UPSCALE_AUTOREACTIVEFLAGS_USE_COMPONENTS_MAX = 0x8;
    u64 FFX_API_CONFIGURE_UPSCALE_KEY_FVELOCITYFACTOR = 0;
    u64 FFX_API_CONFIGURE_UPSCALE_KEY_FREACTIVENESSSCALE = 0x1;
    u64 FFX_API_CONFIGURE_UPSCALE_KEY_FSHADINGCHANGESCALE = 0x2;
    u64 FFX_API_CONFIGURE_UPSCALE_KEY_FACCUMULATIONADDEDPERFRAME = 0x3;
    u64 FFX_API_CONFIGURE_UPSCALE_KEY_FMINDISOCCLUSIONACCUMULATION = 0x4;
    u64 FFX_API_QUERY_RESOURCE_INPUT_COLOR = 0x1;
    u64 FFX_API_QUERY_RESOURCE_INPUT_DEPTH = 0x2;
    u64 FFX_API_QUERY_RESOURCE_INPUT_MV = 0x4;
    u64 FFX_API_QUERY_RESOURCE_INPUT_EXPOSURE = 0x8;
    u64 FFX_API_QUERY_RESOURCE_INPUT_REACTIVEMASK = 0x10;
    u64 FFX_API_QUERY_RESOURCE_INPUT_TRANSPARENCYCOMPOSITION = 0x20;
    u64 FFX_API_CREATE_CONTEXT_DESC_TYPE_UPSCALE = 0x10000;
    u64 FFX_API_DISPATCH_DESC_TYPE_UPSCALE = 0x10001;
    u64 FFX_API_QUERY_DESC_TYPE_UPSCALE_GETUPSCALERATIOFROMQUALITYMODE = 0x10002;
    u64 FFX_API_QUERY_DESC_TYPE_UPSCALE_GETRENDERRESOLUTIONFROMQUALITYMODE = 0x10003;
    u64 FFX_API_QUERY_DESC_TYPE_UPSCALE_GETJITTERPHASECOUNT = 0x10004;
    u64 FFX_API_QUERY_DESC_TYPE_UPSCALE_GETJITTEROFFSET = 0x10005;
    u64 FFX_API_DISPATCH_DESC_TYPE_UPSCALE_GENERATEREACTIVEMASK = 0x10006;
    u64 FFX_API_CONFIGURE_DESC_TYPE_UPSCALE_KEYVALUE = 0x10007;
    u64 FFX_API_QUERY_DESC_TYPE_UPSCALE_GPU_MEMORY_USAGE = 0x10008;
    u64 FFX_API_QUERY_DESC_TYPE_UPSCALE_GPU_MEMORY_USAGE_V2 = 0x10009;
    u64 FFX_API_QUERY_DESC_TYPE_UPSCALE_GET_RESOURCE_REQUIREMENTS = 0x1000a;
    u64 FFX_API_CREATE_CONTEXT_DESC_TYPE_UPSCALE_VERSION = 0x1000b;
}

default_types! {
    fn upscale_default_types;
    ffxCreateContextDescUpscale = 0x10000;
    ffxDispatchDescUpscale = 0x10001;
    ffxQueryDescUpscaleGetUpscaleRatioFromQualityMode = 0x10002;
    ffxQueryDescUpscaleGetRenderResolutionFromQualityMode = 0x10003;
    ffxQueryDescUpscaleGetJitterPhaseCount = 0x10004;
    ffxQueryDescUpscaleGetJitterOffset = 0x10005;
    ffxDispatchDescUpscaleGenerateReactiveMask = 0x10006;
    ffxConfigureDescUpscaleKeyValue = 0x10007;
    ffxQueryDescUpscaleGetGPUMemoryUsage = 0x10008;
    ffxQueryDescUpscaleGetGPUMemoryUsageV2 = 0x10009;
    ffxQueryDescUpscaleGetResourceRequirements = 0x1000a;
    ffxCreateContextDescUpscaleVersion = 0x1000b;
}

layout! {
    ffxCreateContextDescFrameGeneration, size = 40, align = 8,
    header: [ffxApiHeader] => 0,
    flags: [u32] => 16,
    displaySize: [FfxApiDimensions2D] => 20,
    maxRenderSize: [FfxApiDimensions2D] => 28,
    backBufferFormat: [u32] => 36,
}

layout! {
    ffxCallbackDescFrameGenerationPresent, size = 192, align = 8,
    header: [ffxApiHeader] => 0,
    device: [ptr] => 16,
    commandList: [ptr] => 24,
    currentBackBuffer: [FfxApiResource] => 32,
    currentUI: [FfxApiResource] => 80,
    outputSwapChainBuffer: [FfxApiResource] => 128,
    isGeneratedFrame: [bool] => 176,
    frameID: [u64] => 184,
}

layout! {
    ffxDispatchDescFrameGeneration, size = 312, align = 8,
    header: [ffxApiHeader] => 0,
    commandList: [ptr] => 16,
    presentColor: [FfxApiResource] => 24,
    outputs: [[FfxApiResource; 4]] => 72,
    numGeneratedFrames: [u32] => 264,
    reset: [bool] => 268,
    backbufferTransferFunction: [u32] => 272,
    minMaxLuminance: [[f32; 2]] => 276,
    generationRect: [FfxApiRect2D] => 284,
    frameID: [u64] => 304,
}

layout! {
    ffxConfigureDescFrameGeneration, size = 144, align = 8,
    header: [ffxApiHeader] => 0,
    swapChain: [ptr] => 16,
    presentCallback: [ptr] => 24,
    presentCallbackUserContext: [ptr] => 32,
    frameGenerationCallback: [ptr] => 40,
    frameGenerationCallbackUserContext: [ptr] => 48,
    frameGenerationEnabled: [bool] => 56,
    allowAsyncWorkloads: [bool] => 57,
    HUDLessColor: [FfxApiResource] => 64,
    flags: [u32] => 112,
    onlyPresentGenerated: [bool] => 116,
    generationRect: [FfxApiRect2D] => 120,
    frameID: [u64] => 136,
}

layout! {
    ffxDispatchDescFrameGenerationPrepare, size = 184, align = 8,
    header: [ffxApiHeader] => 0,
    frameID: [u64] => 16,
    flags: [u32] => 24,
    commandList: [ptr] => 32,
    renderSize: [FfxApiDimensions2D] => 40,
    jitterOffset: [FfxApiFloatCoords2D] => 48,
    motionVectorScale: [FfxApiFloatCoords2D] => 56,
    frameTimeDelta: [f32] => 64,
    unused_reset: [bool] => 68,
    cameraNear: [f32] => 72,
    cameraFar: [f32] => 76,
    cameraFovAngleVertical: [f32] => 80,
    viewSpaceToMetersFactor: [f32] => 84,
    depth: [FfxApiResource] => 88,
    motionVectors: [FfxApiResource] => 136,
}

layout! {
    ffxConfigureDescFrameGenerationKeyValue, size = 40, align = 8,
    header: [ffxApiHeader] => 0,
    key: [u64] => 16,
    u64: [u64] => 24,
    ptr: [ptr] => 32,
}

layout! {
    ffxQueryDescFrameGenerationGetGPUMemoryUsage, size = 24, align = 8,
    header: [ffxApiHeader] => 0,
    gpuMemoryUsageFrameGeneration: [ptr] => 16,
}

layout! {
    ffxConfigureDescFrameGenerationRegisterDistortionFieldResource, size = 64, align = 8,
    header: [ffxApiHeader] => 0,
    distortionField: [FfxApiResource] => 16,
}

layout! {
    ffxCreateContextDescFrameGenerationHudless, size = 24, align = 8,
    header: [ffxApiHeader] => 0,
    hudlessBackBufferFormat: [u32] => 16,
}

layout! {
    ffxDispatchDescFrameGenerationPrepareCameraInfo, size = 64, align = 8,
    header: [ffxApiHeader] => 0,
    cameraPosition: [[f32; 3]] => 16,
    cameraUp: [[f32; 3]] => 28,
    cameraRight: [[f32; 3]] => 40,
    cameraForward: [[f32; 3]] => 52,
}

layout! {
    ffxQueryDescFrameGenerationGetGPUMemoryUsageV2, size = 64, align = 8,
    header: [ffxApiHeader] => 0,
    device: [ptr] => 16,
    maxRenderSize: [FfxApiDimensions2D] => 24,
    displaySize: [FfxApiDimensions2D] => 32,
    createFlags: [u32] => 40,
    dispatchFlags: [u32] => 44,
    backBufferFormat: [u32] => 48,
    hudlessBackBufferFormat: [u32] => 52,
    gpuMemoryUsageFrameGeneration: [ptr] => 56,
}

layout! {
    ffxDispatchDescFrameGenerationPrepareV2, size = 232, align = 8,
    header: [ffxApiHeader] => 0,
    frameID: [u64] => 16,
    flags: [u32] => 24,
    commandList: [ptr] => 32,
    renderSize: [FfxApiDimensions2D] => 40,
    jitterOffset: [FfxApiFloatCoords2D] => 48,
    motionVectorScale: [FfxApiFloatCoords2D] => 56,
    frameTimeDelta: [f32] => 64,
    reset: [bool] => 68,
    cameraNear: [f32] => 72,
    cameraFar: [f32] => 76,
    cameraFovAngleVertical: [f32] => 80,
    viewSpaceToMetersFactor: [f32] => 84,
    depth: [FfxApiResource] => 88,
    motionVectors: [FfxApiResource] => 136,
    cameraPosition: [[f32; 3]] => 184,
    cameraUp: [[f32; 3]] => 196,
    cameraRight: [[f32; 3]] => 208,
    cameraForward: [[f32; 3]] => 220,
}

layout! {
    ffxCallbackDescFrameGenerationPresentPremulAlpha, size = 24, align = 8,
    header: [ffxApiHeader] => 0,
    usePremulAlpha: [bool] => 16,
}

layout! {
    ffxCreateContextDescFrameGenerationVersion, size = 24, align = 8,
    header: [ffxApiHeader] => 0,
    version: [u32] => 16,
}

layout! {
    FfxFrameGenerationConfig, size = 152, align = 8,
    header: [ffxApiHeader] => 0,
    swapChain: [ptr] => 16,
    presentCallback: [ptr] => 24,
    presentCallbackContext: [ptr] => 32,
    frameGenerationCallback: [ptr] => 40,
    frameGenerationCallbackContext: [ptr] => 48,
    frameGenerationEnabled: [bool] => 56,
    allowAsyncWorkloads: [bool] => 57,
    allowAsyncPresent: [bool] => 58,
    HUDLessColor: [FfxApiResource] => 64,
    flags: [u32] => 112,
    onlyPresentInterpolated: [bool] => 116,
    interpolationRect: [FfxApiRect2D] => 120,
    frameID: [u64] => 136,
    drawDebugPacingLines: [bool] => 144,
}

layout! {
    FfxApiSwapchainFramePacingTuning, size = 20, align = 4,
    safetyMarginInMs: [f32] => 0,
    varianceFactor: [f32] => 4,
    allowHybridSpin: [bool] => 8,
    hybridSpinTime: [u32] => 12,
    allowWaitForSingleObjectOnFence: [bool] => 16,
}

layout! {
    ffxCreateContextDescFrameGenerationSwapChainWrapDX12, size = 32, align = 8,
    header: [ffxApiHeader] => 0,
    swapchain: [ptr] => 16,
    gameQueue: [ptr] => 24,
}

layout! {
    ffxCreateContextDescFrameGenerationSwapChainNewDX12, size = 48, align = 8,
    header: [ffxApiHeader] => 0,
    swapchain: [ptr] => 16,
    desc: [ptr] => 24,
    dxgiFactory: [ptr] => 32,
    gameQueue: [ptr] => 40,
}

layout! {
    ffxCreateContextDescFrameGenerationSwapChainForHwndDX12, size = 64, align = 8,
    header: [ffxApiHeader] => 0,
    swapchain: [ptr] => 16,
    hwnd: [ptr] => 24,
    desc: [ptr] => 32,
    fullscreenDesc: [ptr] => 40,
    dxgiFactory: [ptr] => 48,
    gameQueue: [ptr] => 56,
}

layout! {
    ffxConfigureDescFrameGenerationSwapChainRegisterUiResourceDX12, size = 72, align = 8,
    header: [ffxApiHeader] => 0,
    uiResource: [FfxApiResource] => 16,
    flags: [u32] => 64,
}

layout! {
    ffxQueryDescFrameGenerationSwapChainInterpolationCommandListDX12, size = 24, align = 8,
    header: [ffxApiHeader] => 0,
    pOutCommandList: [ptr] => 16,
}

layout! {
    ffxQueryDescFrameGenerationSwapChainInterpolationTextureDX12, size = 24, align = 8,
    header: [ffxApiHeader] => 0,
    pOutTexture: [ptr] => 16,
}

layout! {
    ffxDispatchDescFrameGenerationSwapChainWaitForPresentsDX12, size = 16, align = 8,
    header: [ffxApiHeader] => 0,
}

layout! {
    ffxConfigureDescFrameGenerationSwapChainKeyValueDX12, size = 40, align = 8,
    header: [ffxApiHeader] => 0,
    key: [u64] => 16,
    u64: [u64] => 24,
    ptr: [ptr] => 32,
}

layout! {
    ffxQueryFrameGenerationSwapChainGetGPUMemoryUsageDX12, size = 24, align = 8,
    header: [ffxApiHeader] => 0,
    gpuMemoryUsageFrameGenerationSwapchain: [ptr] => 16,
}

layout! {
    ffxQueryFrameGenerationSwapChainGetGPUMemoryUsageDX12V2, size = 64, align = 8,
    header: [ffxApiHeader] => 0,
    device: [ptr] => 16,
    displaySize: [FfxApiDimensions2D] => 24,
    backBufferFormat: [u32] => 32,
    backBufferCount: [u32] => 36,
    uiResourceSize: [FfxApiDimensions2D] => 40,
    uiResourceFormat: [u32] => 48,
    flags: [u32] => 52,
    gpuMemoryUsageFrameGenerationSwapchain: [ptr] => 56,
}

layout! {
    ffxCreateContextDescFrameGenerationSwapChainVersionDX12, size = 24, align = 8,
    header: [ffxApiHeader] => 0,
    version: [u32] => 16,
}

consts! {
    fn framegeneration_constants;
    u32 FFX_FRAMEGENERATION_VERSION_MAJOR = 0x4;
    u32 FFX_FRAMEGENERATION_VERSION_MINOR = 0;
    u32 FFX_FRAMEGENERATION_VERSION_PATCH = 0x2;
    u32 FFX_FRAMEGENERATION_VERSION = 0x1000002;
    u32 FFX_FRAMEGENERATION_ENABLE_ASYNC_WORKLOAD_SUPPORT = 0x1;
    u32 FFX_FRAMEGENERATION_ENABLE_DISPLAY_RESOLUTION_MOTION_VECTORS = 0x2;
    u32 FFX_FRAMEGENERATION_ENABLE_MOTION_VECTORS_JITTER_CANCELLATION = 0x4;
    u32 FFX_FRAMEGENERATION_ENABLE_DEPTH_INVERTED = 0x8;
    u32 FFX_FRAMEGENERATION_ENABLE_DEPTH_INFINITE = 0x10;
    u32 FFX_FRAMEGENERATION_ENABLE_HIGH_DYNAMIC_RANGE = 0x20;
    u32 FFX_FRAMEGENERATION_ENABLE_DEBUG_CHECKING = 0x40;
    u32 FFX_FRAMEGENERATION_FLAG_DRAW_DEBUG_TEAR_LINES = 0x1;
    u32 FFX_FRAMEGENERATION_FLAG_DRAW_DEBUG_RESET_INDICATORS = 0x2;
    u32 FFX_FRAMEGENERATION_FLAG_DRAW_DEBUG_VIEW = 0x4;
    u32 FFX_FRAMEGENERATION_FLAG_NO_SWAPCHAIN_CONTEXT_NOTIFY = 0x8;
    u32 FFX_FRAMEGENERATION_FLAG_DRAW_DEBUG_PACING_LINES = 0x10;
    u32 FFX_FRAMEGENERATION_FLAG_RESERVED_1 = 0x20;
    u32 FFX_FRAMEGENERATION_FLAG_RESERVED_2 = 0x40;
    u32 FFX_FRAMEGENERATION_UI_COMPOSITION_FLAG_USE_PREMUL_ALPHA = 0x1;
    u32 FFX_FRAMEGENERATION_UI_COMPOSITION_FLAG_ENABLE_INTERNAL_UI_DOUBLE_BUFFERING = 0x2;
    u64 FFX_API_CONFIGURE_FRAMEGENERATION_KEY_DEBUG_VIEW_MODE = 0;
    u64 FFX_API_CONFIGURE_FRAMEGENERATION_KEY_DEBUG_VIEW_FLOW_SCALE = 0x1;
    u64 FFX_API_CREATE_CONTEXT_DESC_TYPE_FRAMEGENERATION = 0x20001;
    u64 FFX_API_CONFIGURE_DESC_TYPE_FRAMEGENERATION = 0x20002;
    u64 FFX_API_DISPATCH_DESC_TYPE_FRAMEGENERATION = 0x20003;
    u64 FFX_API_DISPATCH_DESC_TYPE_FRAMEGENERATION_PREPARE = 0x20004;
    u64 FFX_API_CALLBACK_DESC_TYPE_FRAMEGENERATION_PRESENT = 0x20005;
    u64 FFX_API_CONFIGURE_DESC_TYPE_FRAMEGENERATION_KEYVALUE = 0x20006;
    u64 FFX_API_QUERY_DESC_TYPE_FRAMEGENERATION_GPU_MEMORY_USAGE = 0x20007;
    u64 FFX_API_CONFIGURE_DESC_TYPE_FRAMEGENERATION_REGISTERDISTORTIONRESOURCE = 0x20008;
    u64 FFX_API_CREATE_CONTEXT_DESC_TYPE_FRAMEGENERATION_HUDLESS = 0x20009;
    u64 FFX_API_DISPATCH_DESC_TYPE_FRAMEGENERATION_PREPARE_CAMERAINFO = 0x2000a;
    u64 FFX_API_QUERY_DESC_TYPE_FRAMEGENERATION_GPU_MEMORY_USAGE_V2 = 0x2000b;
    u64 FFX_API_DISPATCH_DESC_TYPE_FRAMEGENERATION_PREPARE_V2 = 0x2000c;
    u64 FFX_API_CALLBACK_DESC_TYPE_FRAMEGENERATION_PRESENT_PREMUL_ALPHA = 0x2000d;
    u64 FFX_API_CREATE_CONTEXT_DESC_TYPE_FRAMEGENERATION_VERSION = 0x2000e;
    u64 FFX_API_FRAME_GENERATION_CONFIG = 0x2000f;
}

consts! {
    fn framegeneration_swapchain_constants;
    u32 FFX_FRAMEGENERATION_SWAPCHAIN_DX12_VERSION_MAJOR = 0x4;
    u32 FFX_FRAMEGENERATION_SWAPCHAIN_DX12_VERSION_MINOR = 0;
    u32 FFX_FRAMEGENERATION_SWAPCHAIN_DX12_VERSION_PATCH = 0;
    u32 FFX_FRAMEGENERATION_SWAPCHAIN_DX12_VERSION = 0x1000000;
    u64 FFX_API_CONFIGURE_FG_SWAPCHAIN_KEY_WAITCALLBACK = 0;
    u64 FFX_API_CONFIGURE_FG_SWAPCHAIN_KEY_FRAMEPACINGTUNING = 0x2;
    u64 FFX_API_CREATE_CONTEXT_DESC_TYPE_FRAMEGENERATIONSWAPCHAIN_WRAP_DX12 = 0x30001;
    u64 FFX_API_CONFIGURE_DESC_TYPE_FRAMEGENERATIONSWAPCHAIN_REGISTERUIRESOURCE_DX12 = 0x30002;
    u64 FFX_API_QUERY_DESC_TYPE_FRAMEGENERATIONSWAPCHAIN_INTERPOLATIONCOMMANDLIST_DX12 = 0x30003;
    u64 FFX_API_QUERY_DESC_TYPE_FRAMEGENERATIONSWAPCHAIN_INTERPOLATIONTEXTURE_DX12 = 0x30004;
    u64 FFX_API_CREATE_CONTEXT_DESC_TYPE_FRAMEGENERATIONSWAPCHAIN_NEW_DX12 = 0x30005;
    u64 FFX_API_CREATE_CONTEXT_DESC_TYPE_FRAMEGENERATIONSWAPCHAIN_FOR_HWND_DX12 = 0x30006;
    u64 FFX_API_DISPATCH_DESC_TYPE_FRAMEGENERATIONSWAPCHAIN_WAIT_FOR_PRESENTS_DX12 = 0x30007;
    u64 FFX_API_CONFIGURE_DESC_TYPE_FRAMEGENERATIONSWAPCHAIN_KEYVALUE_DX12 = 0x30008;
    u64 FFX_API_QUERY_DESC_TYPE_FRAMEGENERATIONSWAPCHAIN_GPU_MEMORY_USAGE_DX12 = 0x30009;
    u64 FFX_API_QUERY_DESC_TYPE_FRAMEGENERATIONSWAPCHAIN_GPU_MEMORY_USAGE_DX12_V2 = 0x3000a;
    u64 FFX_API_CREATE_CONTEXT_DESC_TYPE_FRAMEGENERATIONSWAPCHAIN_VERSION_DX12 = 0x3000b;
}

default_types! {
    fn framegeneration_default_types;
    ffxCreateContextDescFrameGeneration = 0x20001;
    ffxConfigureDescFrameGeneration = 0x20002;
    ffxDispatchDescFrameGeneration = 0x20003;
    ffxDispatchDescFrameGenerationPrepare = 0x20004;
    ffxCallbackDescFrameGenerationPresent = 0x20005;
    ffxConfigureDescFrameGenerationKeyValue = 0x20006;
    ffxQueryDescFrameGenerationGetGPUMemoryUsage = 0x20007;
    ffxConfigureDescFrameGenerationRegisterDistortionFieldResource = 0x20008;
    ffxCreateContextDescFrameGenerationHudless = 0x20009;
    ffxDispatchDescFrameGenerationPrepareCameraInfo = 0x2000a;
    ffxQueryDescFrameGenerationGetGPUMemoryUsageV2 = 0x2000b;
    ffxDispatchDescFrameGenerationPrepareV2 = 0x2000c;
    ffxCallbackDescFrameGenerationPresentPremulAlpha = 0x2000d;
    ffxCreateContextDescFrameGenerationVersion = 0x2000e;
    FfxFrameGenerationConfig = 0x2000f;
    ffxCreateContextDescFrameGenerationSwapChainWrapDX12 = 0x30001;
    ffxCreateContextDescFrameGenerationSwapChainNewDX12 = 0x30005;
    ffxCreateContextDescFrameGenerationSwapChainForHwndDX12 = 0x30006;
    ffxConfigureDescFrameGenerationSwapChainRegisterUiResourceDX12 = 0x30002;
    ffxQueryDescFrameGenerationSwapChainInterpolationCommandListDX12 = 0x30003;
    ffxQueryDescFrameGenerationSwapChainInterpolationTextureDX12 = 0x30004;
    ffxDispatchDescFrameGenerationSwapChainWaitForPresentsDX12 = 0x30007;
    ffxConfigureDescFrameGenerationSwapChainKeyValueDX12 = 0x30008;
    ffxQueryFrameGenerationSwapChainGetGPUMemoryUsageDX12 = 0x30009;
    ffxQueryFrameGenerationSwapChainGetGPUMemoryUsageDX12V2 = 0x3000a;
    ffxCreateContextDescFrameGenerationSwapChainVersionDX12 = 0x3000b;
}

layout! {
    ffxCreateContextDescDenoiser, size = 40, align = 8,
    header: [ffxApiHeader] => 0,
    version: [u32] => 16,
    maxRenderSize: [FfxApiDimensions2D] => 20,
    signalFlags: [u32] => 28,
    checkerboardSignalFlags: [u32] => 32,
    flags: [u32] => 36,
}

layout! {
    ffxConfigureDescDenoiserKeyValue, size = 40, align = 8,
    header: [ffxApiHeader] => 0,
    key: [u64] => 16,
    count: [u64] => 24,
    data: [ptr] => 32,
}

layout! {
    FfxApiDenoiserSignal, size = 104, align = 8,
    input: [FfxApiResource] => 0,
    output: [FfxApiResource] => 48,
    checkerboardOrigin: [u32] => 96,
}

layout! {
    ffxDispatchDescDenoiser, size = 448, align = 8,
    header: [ffxApiHeader] => 0,
    commandList: [ptr] => 16,
    linearDepth: [FfxApiResource] => 24,
    motionVectors: [FfxApiResource] => 72,
    normals: [FfxApiResource] => 120,
    specularAlbedo: [FfxApiResource] => 168,
    diffuseAlbedo: [FfxApiResource] => 216,
    motionVectorScale: [FfxApiFloatCoords3D] => 264,
    jitterOffsets: [FfxApiFloatCoords2D] => 276,
    cameraPositionDelta: [FfxApiFloatCoords3D] => 284,
    view: [FfxApiMatrix4x4] => 296,
    projection: [FfxApiMatrix4x4] => 360,
    linearDepthBounds: [FfxApiFloatBounds] => 424,
    renderSize: [FfxApiDimensions2D] => 432,
    frameIndex: [u32] => 440,
    flags: [u32] => 444,
}

layout! {
    ffxDispatchDescDenoiserDebugView, size = 80, align = 8,
    header: [ffxApiHeader] => 0,
    output: [FfxApiResource] => 16,
    outputSize: [FfxApiDimensions2D] => 64,
    mode: [u32] => 72,
    viewportIndex: [u32] => 76,
}

layout! {
    ffxDispatchDescDenoiserAmbientOcclusion, size = 120, align = 8,
    header: [ffxApiHeader] => 0,
    signal: [FfxApiDenoiserSignal] => 16,
}

layout! {
    ffxDispatchDescDenoiserDirectDiffuse, size = 120, align = 8,
    header: [ffxApiHeader] => 0,
    signal: [FfxApiDenoiserSignal] => 16,
}

layout! {
    ffxDispatchDescDenoiserDirectSpecular, size = 120, align = 8,
    header: [ffxApiHeader] => 0,
    signal: [FfxApiDenoiserSignal] => 16,
}

layout! {
    ffxDispatchDescDenoiserDominantLight, size = 152, align = 8,
    header: [ffxApiHeader] => 0,
    signal: [FfxApiDenoiserSignal] => 16,
    direction: [FfxApiFloatCoords3D] => 120,
    emission: [FfxApiFloatCoords3D] => 132,
    angularRadius: [f32] => 144,
}

layout! {
    ffxDispatchDescDenoiserIndirectDiffuse, size = 120, align = 8,
    header: [ffxApiHeader] => 0,
    signal: [FfxApiDenoiserSignal] => 16,
}

layout! {
    ffxDispatchDescDenoiserIndirectSpecular, size = 120, align = 8,
    header: [ffxApiHeader] => 0,
    signal: [FfxApiDenoiserSignal] => 16,
}

layout! {
    ffxDispatchDescDenoiserSpecularOcclusion, size = 120, align = 8,
    header: [ffxApiHeader] => 0,
    signal: [FfxApiDenoiserSignal] => 16,
}

layout! {
    ffxQueryDescDenoiserGetDefaultKeyValue, size = 40, align = 8,
    header: [ffxApiHeader] => 0,
    key: [u64] => 16,
    count: [u64] => 24,
    data: [ptr] => 32,
}

layout! {
    ffxQueryDescDenoiserGetGPUMemoryUsage, size = 56, align = 8,
    header: [ffxApiHeader] => 0,
    device: [ptr] => 16,
    maxRenderSize: [FfxApiDimensions2D] => 24,
    signalFlags: [u32] => 32,
    checkerboardSignalFlags: [u32] => 36,
    flags: [u32] => 40,
    gpuMemoryUsage: [ptr] => 48,
}

consts! {
    fn denoiser_constants;
    u32 FFX_DENOISER_VERSION_MAJOR = 0x1;
    u32 FFX_DENOISER_VERSION_MINOR = 0x2;
    u32 FFX_DENOISER_VERSION_PATCH = 0x1;
    u32 FFX_DENOISER_VERSION = 0x402001;
    u32 FFX_API_DENOISER_DEBUG_VIEW_MAX_VIEWPORTS = 0xc;
    u32 FFX_DENOISER_ENABLE_DEBUGGING = 0x1;
    u32 FFX_DENOISER_ENABLE_VALIDATION = 0x2;
    u64 FFX_API_CONFIGURE_DENOISER_KEY_CROSS_BILATERAL_NORMAL_STRENGTH = 0x1;
    u64 FFX_API_CONFIGURE_DENOISER_KEY_STABILITY_BIAS = 0x2;
    u64 FFX_API_CONFIGURE_DENOISER_KEY_MAX_RADIANCE = 0x3;
    u64 FFX_API_CONFIGURE_DENOISER_KEY_RADIANCE_CLIP_STD_K = 0x4;
    u64 FFX_API_CONFIGURE_DENOISER_KEY_GAUSSIAN_KERNEL_RELAXATION = 0x5;
    u64 FFX_API_CONFIGURE_DENOISER_KEY_DISOCCLUSION_THRESHOLD = 0x6;
    u64 FFX_API_CONFIGURE_DENOISER_KEY_DEBUG_VIEW_LINEAR_DEPTH_BOUNDS = 0x7;
    u32 FFX_API_DENOISER_DEBUG_VIEW_MODE_OVERVIEW = 0;
    u32 FFX_API_DENOISER_DEBUG_VIEW_MODE_FULLSCREEN_VIEWPORT = 0x1;
    u32 FFX_DENOISER_SIGNAL_NONE = 0;
    u32 FFX_DENOISER_SIGNAL_AMBIENT_OCCLUSION = 0x1;
    u32 FFX_DENOISER_SIGNAL_DIRECT_DIFFUSE = 0x2;
    u32 FFX_DENOISER_SIGNAL_DIRECT_SPECULAR = 0x4;
    u32 FFX_DENOISER_SIGNAL_DOMINANT_LIGHT_VISIBILITY = 0x8;
    u32 FFX_DENOISER_SIGNAL_INDIRECT_DIFFUSE = 0x10;
    u32 FFX_DENOISER_SIGNAL_INDIRECT_SPECULAR = 0x20;
    u32 FFX_DENOISER_SIGNAL_SPECULAR_OCCLUSION = 0x40;
    u32 FFX_DENOISER_DISPATCH_RESET = 0x1;
    u32 FFX_DENOISER_DISPATCH_NON_ENCODED_ALBEDO = 0x2;
    u32 FFX_DENOISER_DISPATCH_NON_GAMMA_ALBEDO = 0x2;
    u64 FFX_API_CREATE_CONTEXT_DESC_TYPE_DENOISER = 0x50001;
    u64 FFX_API_CONFIGURE_DESC_TYPE_DENOISER_KEYVALUE = 0x50021;
    u64 FFX_API_DISPATCH_DESC_TYPE_DENOISER = 0x50041;
    u64 FFX_API_DISPATCH_DESC_TYPE_DENOISER_DEBUG_VIEW = 0x50042;
    u64 FFX_API_DISPATCH_DESC_TYPE_DENOISER_AMBIENT_OCCLUSION = 0x50043;
    u64 FFX_API_DISPATCH_DESC_TYPE_DENOISER_DIRECT_DIFFUSE = 0x50044;
    u64 FFX_API_DISPATCH_DESC_TYPE_DENOISER_DIRECT_SPECULAR = 0x50045;
    u64 FFX_API_DISPATCH_DESC_TYPE_DENOISER_DOMINANT_LIGHT = 0x50046;
    u64 FFX_API_DISPATCH_DESC_TYPE_DENOISER_INDIRECT_DIFFUSE = 0x50047;
    u64 FFX_API_DISPATCH_DESC_TYPE_DENOISER_INDIRECT_SPECULAR = 0x50048;
    u64 FFX_API_DISPATCH_DESC_TYPE_DENOISER_SPECULAR_OCCLUSION = 0x50049;
    u64 FFX_API_QUERY_DESC_TYPE_DENOISER_GET_DEFAULT_KEYVALUE = 0x50081;
    u64 FFX_API_QUERY_DESC_TYPE_DENOISER_GPU_MEMORY_USAGE = 0x50082;
}

default_types! {
    fn denoiser_default_types;
    ffxCreateContextDescDenoiser = 0x50001;
    ffxConfigureDescDenoiserKeyValue = 0x50021;
    ffxDispatchDescDenoiser = 0x50041;
    ffxDispatchDescDenoiserDebugView = 0x50042;
    ffxDispatchDescDenoiserAmbientOcclusion = 0x50043;
    ffxDispatchDescDenoiserDirectDiffuse = 0x50044;
    ffxDispatchDescDenoiserDirectSpecular = 0x50045;
    ffxDispatchDescDenoiserDominantLight = 0x50046;
    ffxDispatchDescDenoiserIndirectDiffuse = 0x50047;
    ffxDispatchDescDenoiserIndirectSpecular = 0x50048;
    ffxDispatchDescDenoiserSpecularOcclusion = 0x50049;
    ffxQueryDescDenoiserGetDefaultKeyValue = 0x50081;
    ffxQueryDescDenoiserGetGPUMemoryUsage = 0x50082;
}

layout! {
    ffxCreateContextDescRadianceCache, size = 32, align = 8,
    header: [ffxApiHeader] => 0,
    flags: [u32] => 16,
    version: [u32] => 20,
    maxInferenceSampleCount: [u32] => 24,
    maxTrainingSampleCount: [u32] => 28,
}

layout! {
    ffxDispatchDescRadianceCacheOverrides, size = 8, align = 4,
    learningRate: [f32] => 0,
    weightSmoothing: [f32] => 4,
}

layout! {
    ffxDispatchDescRadianceCache, size = 280, align = 8,
    header: [ffxApiHeader] => 0,
    commandList: [ptr] => 16,
    predictionInputs: [FfxApiResource] => 24,
    predictionOutputs: [FfxApiResource] => 72,
    trainInputs: [FfxApiResource] => 120,
    trainTargets: [FfxApiResource] => 168,
    sampleCounters: [FfxApiResource] => 216,
    flags: [u32] => 264,
    overrides: [ffxDispatchDescRadianceCacheOverrides] => 268,
}

layout! {
    ffxDebugDispatchDescRadianceCache, size = 120, align = 8,
    header: [ffxApiHeader] => 0,
    commandList: [ptr] => 16,
    debugTexture: [FfxApiResource] => 24,
    debugPixelInfo: [FfxApiResource] => 72,
}

consts! {
    fn radiancecache_constants;
    u32 FFX_RADIANCECACHE_VERSION_MAJOR = 0;
    u32 FFX_RADIANCECACHE_VERSION_MINOR = 0x9;
    u32 FFX_RADIANCECACHE_VERSION_PATCH = 0;
    u32 FFX_RADIANCECACHE_VERSION = 0x9000;
    u32 FFX_RADIANCE_CACHE_CONTEXT_TRY_FORCE_WMMA = 0x1;
    u32 FFX_RADIANCE_CACHE_DISPATCH_INFERENCE = 0x1;
    u32 FFX_RADIANCE_CACHE_DISPATCH_TRAINING = 0x2;
    u32 FFX_RADIANCE_CACHE_CLEAR_INFERENCE_COUNTER = 0x4;
    u32 FFX_RADIANCE_CACHE_CLEAR_TRAINING_COUNTER = 0x8;
    u32 FFX_RADIANCE_CACHE_CLEAR_ALL_COUNTERS = 0xc;
    u32 FFX_RADIANCE_CACHE_RESET = 0x10;
    u32 FFX_RADIANCE_CACHE_OVERRIDE_LEARNING_RATE = 0x20;
    u32 FFX_RADIANCE_CACHE_OVERRIDE_WEIGHT_SMOOTHING = 0x40;
    u64 FFX_API_CREATE_CONTEXT_DESC_TYPE_RADIANCECACHE = 0x60002;
    u64 FFX_API_DISPATCH_DESC_TYPE_RADIANCECACHE = 0x60004;
    u64 FFX_API_DEBUG_DISPATCH_DESC_TYPE_RADIANCECACHE = 0x60005;
}

default_types! {
    fn radiancecache_default_types;
    ffxCreateContextDescRadianceCache = 0x60002;
    ffxDispatchDescRadianceCache = 0x60004;
    ffxDebugDispatchDescRadianceCache = 0x60005;
}

exprs! {
    fn macro_ports;
    FFX_API_MAKE_EFFECT_SUB_ID(0x00010000, 0x0b) => 0x1000b;
    FFX_API_MAKE_EFFECT_SUB_ID(0x00050000, 0x81) => 0x50081;
    FFX_API_MAKE_EFFECT_SUB_ID(0xffffffff, 0xffffffff) => 0xffffffff;
    FFX_API_MAKE_EFFECT_SUB_ID(0x12345678, 0x9abcdef0) => 0x9a34def0;
    FFX_API_MAKE_BACKEND_SUB_ID(0x00000000, 0x02) => 0x2;
    FFX_API_MAKE_BACKEND_SUB_ID(0x01000000, 0x03) => 0x1000003;
    FFX_API_MAKE_BACKEND_SUB_ID(0xffffffff, 0xffffffff) => 0xffffffff;
    FFX_API_MAKE_BACKEND_SUB_ID(0x12345678, 0x9abcdef0) => 0x12bcdef0;
    FFX_API_MAKE_BACKEND_EFFECT_SUB_ID(0x00000000, 0x00030000, 0x0b) => 0x3000b;
    FFX_API_MAKE_BACKEND_EFFECT_SUB_ID(0x01000000, 0x00040000, 0x07) => 0x1040007;
    FFX_API_MAKE_BACKEND_EFFECT_SUB_ID(0xffffffff, 0xffffffff, 0xffffffff) => 0xffffffff;
    FFX_API_MAKE_BACKEND_EFFECT_SUB_ID(0x12345678, 0x9abcdef0, 0x0fedcba9) => 0x1fbccba9;
    FFX_API_MAKE_BACKEND_EFFECT_SUB_ID(0x02000000, 0x00030000, 0xffffffff) => 0xff03ffff;
    FFX_UPSCALER_MAKE_VERSION(4, 1, 2) => 0x1001002;
    FFX_UPSCALER_MAKE_VERSION(1, 1023, 4095) => 0x7fffff;
    FFX_FRAMEGENERATION_MAKE_VERSION(4, 0, 2) => 0x1000002;
    FFX_FRAMEGENERATION_SWAPCHAIN_DX12_MAKE_VERSION(4, 0, 0) => 0x1000000;
    FFX_DENOISER_MAKE_VERSION(1, 2, 1) => 0x402001;
    FFX_RADIANCECACHE_MAKE_VERSION(0, 9, 0) => 0x9000;
}

#[test]
fn surface_format_from_dxgi_format() {
    // Index: DXGI_FORMAT value. Element: what the header's ffxApiGetSurfaceFormatDX12 returns.
    #[rustfmt::skip]
    const EXPECTED: [u32; 256] = [
        0, 1, 3, 2, 0, 0, 0, 0, 0, 30, 4, 0, 0, 0, 0, 31,
        6, 0, 0, 28, 28, 28, 7, 32, 17, 0, 16, 9, 10, 12, 0, 11,
        0, 33, 18, 0, 19, 0, 0, 37, 28, 28, 8, 0, 8, 8, 8, 7,
        36, 26, 27, 0, 0, 34, 21, 23, 23, 22, 24, 0, 35, 25, 7, 39,
        0, 25, 0, 29, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 14, 0, 0, 13, 15, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ];
    for (format, expected) in EXPECTED.iter().enumerate() {
        let actual = ffxApiGetSurfaceFormatDX12(format as u32);
        assert_eq!(actual, *expected, "DXGI_FORMAT {format}");
    }
    assert_eq!(ffxApiGetSurfaceFormatDX12(u32::MAX), 0);
}

#[test]
fn resource_from_d3d12_desc() {
    // Input: null resource?, Dimension, Format, Width, Height, DepthOrArraySize, MipLevels,
    // Flags, state, additionalUsages.
    // Output of the header's ffxApiGetResourceDX12: description.type, format, width, height,
    // depth, mipCount, flags, usage.
    #[rustfmt::skip]
    static CASES: [([u64; 10], [u32; 8]); 802] = [
        ([0, 0, 0, 1920, 1080, 1, 3, 0, 0x4, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 0, 1920, 1080, 1, 3, 0, 0x4, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 0, 1920, 1080, 6, 3, 0, 0x2, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 0, 1920, 1080, 6, 3, 0, 0x2, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 0, 1920, 1080, 1, 3, 0x4, 0x4, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 0, 1920, 1080, 1, 3, 0x4, 0x4, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 0, 1920, 1080, 6, 3, 0x4, 0x2, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 0, 1920, 1080, 6, 3, 0x4, 0x2, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 0, 1920, 1080, 1, 3, 0x5, 0x4, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 0, 1920, 1080, 1, 3, 0x5, 0x4, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 0, 1920, 1080, 6, 3, 0x5, 0x2, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 0, 1920, 1080, 6, 3, 0x5, 0x2, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 0, 1920, 1080, 1, 3, 0x2, 0x4, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 0, 1920, 1080, 1, 3, 0x2, 0x4, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 0, 1920, 1080, 6, 3, 0x2, 0x2, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 0, 1920, 1080, 6, 3, 0x2, 0x2, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 10, 1920, 1080, 1, 3, 0, 0x4, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 10, 1920, 1080, 1, 3, 0, 0x4, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 10, 1920, 1080, 6, 3, 0, 0x2, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 10, 1920, 1080, 6, 3, 0, 0x2, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 10, 1920, 1080, 1, 3, 0x4, 0x4, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 10, 1920, 1080, 1, 3, 0x4, 0x4, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 10, 1920, 1080, 6, 3, 0x4, 0x2, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 10, 1920, 1080, 6, 3, 0x4, 0x2, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 10, 1920, 1080, 1, 3, 0x5, 0x4, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 10, 1920, 1080, 1, 3, 0x5, 0x4, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 10, 1920, 1080, 6, 3, 0x5, 0x2, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 10, 1920, 1080, 6, 3, 0x5, 0x2, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 10, 1920, 1080, 1, 3, 0x2, 0x4, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 10, 1920, 1080, 1, 3, 0x2, 0x4, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 10, 1920, 1080, 6, 3, 0x2, 0x2, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 10, 1920, 1080, 6, 3, 0x2, 0x2, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 40, 1920, 1080, 1, 3, 0, 0x4, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 40, 1920, 1080, 1, 3, 0, 0x4, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 40, 1920, 1080, 6, 3, 0, 0x2, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 40, 1920, 1080, 6, 3, 0, 0x2, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 40, 1920, 1080, 1, 3, 0x4, 0x4, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 40, 1920, 1080, 1, 3, 0x4, 0x4, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 40, 1920, 1080, 6, 3, 0x4, 0x2, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 40, 1920, 1080, 6, 3, 0x4, 0x2, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 40, 1920, 1080, 1, 3, 0x5, 0x4, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 40, 1920, 1080, 1, 3, 0x5, 0x4, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 40, 1920, 1080, 6, 3, 0x5, 0x2, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 40, 1920, 1080, 6, 3, 0x5, 0x2, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 40, 1920, 1080, 1, 3, 0x2, 0x4, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 40, 1920, 1080, 1, 3, 0x2, 0x4, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 40, 1920, 1080, 6, 3, 0x2, 0x2, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 40, 1920, 1080, 6, 3, 0x2, 0x2, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 55, 1920, 1080, 1, 3, 0, 0x4, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 55, 1920, 1080, 1, 3, 0, 0x4, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 55, 1920, 1080, 6, 3, 0, 0x2, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 55, 1920, 1080, 6, 3, 0, 0x2, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 55, 1920, 1080, 1, 3, 0x4, 0x4, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 55, 1920, 1080, 1, 3, 0x4, 0x4, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 55, 1920, 1080, 6, 3, 0x4, 0x2, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 55, 1920, 1080, 6, 3, 0x4, 0x2, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 55, 1920, 1080, 1, 3, 0x5, 0x4, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 55, 1920, 1080, 1, 3, 0x5, 0x4, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 55, 1920, 1080, 6, 3, 0x5, 0x2, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 55, 1920, 1080, 6, 3, 0x5, 0x2, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 55, 1920, 1080, 1, 3, 0x2, 0x4, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 55, 1920, 1080, 1, 3, 0x2, 0x4, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 55, 1920, 1080, 6, 3, 0x2, 0x2, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 55, 1920, 1080, 6, 3, 0x2, 0x2, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 45, 1920, 1080, 1, 3, 0, 0x4, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 45, 1920, 1080, 1, 3, 0, 0x4, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 45, 1920, 1080, 6, 3, 0, 0x2, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 45, 1920, 1080, 6, 3, 0, 0x2, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 45, 1920, 1080, 1, 3, 0x4, 0x4, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 45, 1920, 1080, 1, 3, 0x4, 0x4, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 45, 1920, 1080, 6, 3, 0x4, 0x2, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 45, 1920, 1080, 6, 3, 0x4, 0x2, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 45, 1920, 1080, 1, 3, 0x5, 0x4, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 45, 1920, 1080, 1, 3, 0x5, 0x4, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 45, 1920, 1080, 6, 3, 0x5, 0x2, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 45, 1920, 1080, 6, 3, 0x5, 0x2, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 45, 1920, 1080, 1, 3, 0x2, 0x4, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 45, 1920, 1080, 1, 3, 0x2, 0x4, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 45, 1920, 1080, 6, 3, 0x2, 0x2, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 45, 1920, 1080, 6, 3, 0x2, 0x2, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 20, 1920, 1080, 1, 3, 0, 0x4, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 20, 1920, 1080, 1, 3, 0, 0x4, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 20, 1920, 1080, 6, 3, 0, 0x2, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 20, 1920, 1080, 6, 3, 0, 0x2, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 20, 1920, 1080, 1, 3, 0x4, 0x4, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 20, 1920, 1080, 1, 3, 0x4, 0x4, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 20, 1920, 1080, 6, 3, 0x4, 0x2, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 20, 1920, 1080, 6, 3, 0x4, 0x2, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 20, 1920, 1080, 1, 3, 0x5, 0x4, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 20, 1920, 1080, 1, 3, 0x5, 0x4, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 20, 1920, 1080, 6, 3, 0x5, 0x2, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 20, 1920, 1080, 6, 3, 0x5, 0x2, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 20, 1920, 1080, 1, 3, 0x2, 0x4, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 20, 1920, 1080, 1, 3, 0x2, 0x4, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 20, 1920, 1080, 6, 3, 0x2, 0x2, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 20, 1920, 1080, 6, 3, 0x2, 0x2, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 41, 1920, 1080, 1, 3, 0, 0x4, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 41, 1920, 1080, 1, 3, 0, 0x4, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 41, 1920, 1080, 6, 3, 0, 0x2, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 41, 1920, 1080, 6, 3, 0, 0x2, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 41, 1920, 1080, 1, 3, 0x4, 0x4, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 41, 1920, 1080, 1, 3, 0x4, 0x4, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 41, 1920, 1080, 6, 3, 0x4, 0x2, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 41, 1920, 1080, 6, 3, 0x4, 0x2, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 41, 1920, 1080, 1, 3, 0x5, 0x4, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 41, 1920, 1080, 1, 3, 0x5, 0x4, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 41, 1920, 1080, 6, 3, 0x5, 0x2, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 41, 1920, 1080, 6, 3, 0x5, 0x2, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 41, 1920, 1080, 1, 3, 0x2, 0x4, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 41, 1920, 1080, 1, 3, 0x2, 0x4, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 41, 1920, 1080, 6, 3, 0x2, 0x2, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 41, 1920, 1080, 6, 3, 0x2, 0x2, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 61, 1920, 1080, 1, 3, 0, 0x4, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 61, 1920, 1080, 1, 3, 0, 0x4, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 61, 1920, 1080, 6, 3, 0, 0x2, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 61, 1920, 1080, 6, 3, 0, 0x2, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 61, 1920, 1080, 1, 3, 0x4, 0x4, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 61, 1920, 1080, 1, 3, 0x4, 0x4, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 61, 1920, 1080, 6, 3, 0x4, 0x2, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 61, 1920, 1080, 6, 3, 0x4, 0x2, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 61, 1920, 1080, 1, 3, 0x5, 0x4, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 61, 1920, 1080, 1, 3, 0x5, 0x4, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 61, 1920, 1080, 6, 3, 0x5, 0x2, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 61, 1920, 1080, 6, 3, 0x5, 0x2, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 61, 1920, 1080, 1, 3, 0x2, 0x4, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 61, 1920, 1080, 1, 3, 0x2, 0x4, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 61, 1920, 1080, 6, 3, 0x2, 0x2, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 61, 1920, 1080, 6, 3, 0x2, 0x2, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 34, 1920, 1080, 1, 3, 0, 0x4, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 34, 1920, 1080, 1, 3, 0, 0x4, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 34, 1920, 1080, 6, 3, 0, 0x2, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 34, 1920, 1080, 6, 3, 0, 0x2, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 34, 1920, 1080, 1, 3, 0x4, 0x4, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 34, 1920, 1080, 1, 3, 0x4, 0x4, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 34, 1920, 1080, 6, 3, 0x4, 0x2, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 34, 1920, 1080, 6, 3, 0x4, 0x2, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 34, 1920, 1080, 1, 3, 0x5, 0x4, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 34, 1920, 1080, 1, 3, 0x5, 0x4, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 34, 1920, 1080, 6, 3, 0x5, 0x2, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 34, 1920, 1080, 6, 3, 0x5, 0x2, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 34, 1920, 1080, 1, 3, 0x2, 0x4, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 34, 1920, 1080, 1, 3, 0x2, 0x4, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 34, 1920, 1080, 6, 3, 0x2, 0x2, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 34, 1920, 1080, 6, 3, 0x2, 0x2, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 39, 1920, 1080, 1, 3, 0, 0x4, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 39, 1920, 1080, 1, 3, 0, 0x4, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 39, 1920, 1080, 6, 3, 0, 0x2, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 39, 1920, 1080, 6, 3, 0, 0x2, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 39, 1920, 1080, 1, 3, 0x4, 0x4, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 39, 1920, 1080, 1, 3, 0x4, 0x4, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 39, 1920, 1080, 6, 3, 0x4, 0x2, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 39, 1920, 1080, 6, 3, 0x4, 0x2, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 39, 1920, 1080, 1, 3, 0x5, 0x4, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 39, 1920, 1080, 1, 3, 0x5, 0x4, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 39, 1920, 1080, 6, 3, 0x5, 0x2, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 39, 1920, 1080, 6, 3, 0x5, 0x2, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 39, 1920, 1080, 1, 3, 0x2, 0x4, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 39, 1920, 1080, 1, 3, 0x2, 0x4, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 39, 1920, 1080, 6, 3, 0x2, 0x2, 0], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 0, 39, 1920, 1080, 6, 3, 0x2, 0x2, 0x1], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 1, 0, 4096, 1, 1, 1, 0, 0x4, 0], [0, 0, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 0, 4096, 1, 1, 1, 0, 0x4, 0x1], [0, 0, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 0, 4096, 1, 1, 1, 0, 0x2, 0], [0, 0, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 0, 4096, 1, 1, 1, 0, 0x2, 0x1], [0, 0, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 0, 4096, 1, 1, 1, 0x4, 0x4, 0], [0, 0, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 0, 4096, 1, 1, 1, 0x4, 0x4, 0x1], [0, 0, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 0, 4096, 1, 1, 1, 0x4, 0x2, 0], [0, 0, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 0, 4096, 1, 1, 1, 0x4, 0x2, 0x1], [0, 0, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 0, 4096, 1, 1, 1, 0x5, 0x4, 0], [0, 0, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 0, 4096, 1, 1, 1, 0x5, 0x4, 0x1], [0, 0, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 0, 4096, 1, 1, 1, 0x5, 0x2, 0], [0, 0, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 0, 4096, 1, 1, 1, 0x5, 0x2, 0x1], [0, 0, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 0, 4096, 1, 1, 1, 0x2, 0x4, 0], [0, 0, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 0, 4096, 1, 1, 1, 0x2, 0x4, 0x1], [0, 0, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 0, 4096, 1, 1, 1, 0x2, 0x2, 0], [0, 0, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 0, 4096, 1, 1, 1, 0x2, 0x2, 0x1], [0, 0, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 10, 4096, 1, 1, 1, 0, 0x4, 0], [0, 4, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 10, 4096, 1, 1, 1, 0, 0x4, 0x1], [0, 4, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 10, 4096, 1, 1, 1, 0, 0x2, 0], [0, 4, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 10, 4096, 1, 1, 1, 0, 0x2, 0x1], [0, 4, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 10, 4096, 1, 1, 1, 0x4, 0x4, 0], [0, 4, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 10, 4096, 1, 1, 1, 0x4, 0x4, 0x1], [0, 4, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 10, 4096, 1, 1, 1, 0x4, 0x2, 0], [0, 4, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 10, 4096, 1, 1, 1, 0x4, 0x2, 0x1], [0, 4, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 10, 4096, 1, 1, 1, 0x5, 0x4, 0], [0, 4, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 10, 4096, 1, 1, 1, 0x5, 0x4, 0x1], [0, 4, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 10, 4096, 1, 1, 1, 0x5, 0x2, 0], [0, 4, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 10, 4096, 1, 1, 1, 0x5, 0x2, 0x1], [0, 4, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 10, 4096, 1, 1, 1, 0x2, 0x4, 0], [0, 4, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 10, 4096, 1, 1, 1, 0x2, 0x4, 0x1], [0, 4, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 10, 4096, 1, 1, 1, 0x2, 0x2, 0], [0, 4, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 10, 4096, 1, 1, 1, 0x2, 0x2, 0x1], [0, 4, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 40, 4096, 1, 1, 1, 0, 0x4, 0], [0, 28, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 40, 4096, 1, 1, 1, 0, 0x4, 0x1], [0, 28, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 40, 4096, 1, 1, 1, 0, 0x2, 0], [0, 28, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 40, 4096, 1, 1, 1, 0, 0x2, 0x1], [0, 28, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 40, 4096, 1, 1, 1, 0x4, 0x4, 0], [0, 28, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 40, 4096, 1, 1, 1, 0x4, 0x4, 0x1], [0, 28, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 40, 4096, 1, 1, 1, 0x4, 0x2, 0], [0, 28, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 40, 4096, 1, 1, 1, 0x4, 0x2, 0x1], [0, 28, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 40, 4096, 1, 1, 1, 0x5, 0x4, 0], [0, 28, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 40, 4096, 1, 1, 1, 0x5, 0x4, 0x1], [0, 28, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 40, 4096, 1, 1, 1, 0x5, 0x2, 0], [0, 28, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 40, 4096, 1, 1, 1, 0x5, 0x2, 0x1], [0, 28, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 40, 4096, 1, 1, 1, 0x2, 0x4, 0], [0, 28, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 40, 4096, 1, 1, 1, 0x2, 0x4, 0x1], [0, 28, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 40, 4096, 1, 1, 1, 0x2, 0x2, 0], [0, 28, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 40, 4096, 1, 1, 1, 0x2, 0x2, 0x1], [0, 28, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 55, 4096, 1, 1, 1, 0, 0x4, 0], [0, 23, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 55, 4096, 1, 1, 1, 0, 0x4, 0x1], [0, 23, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 55, 4096, 1, 1, 1, 0, 0x2, 0], [0, 23, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 55, 4096, 1, 1, 1, 0, 0x2, 0x1], [0, 23, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 55, 4096, 1, 1, 1, 0x4, 0x4, 0], [0, 23, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 55, 4096, 1, 1, 1, 0x4, 0x4, 0x1], [0, 23, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 55, 4096, 1, 1, 1, 0x4, 0x2, 0], [0, 23, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 55, 4096, 1, 1, 1, 0x4, 0x2, 0x1], [0, 23, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 55, 4096, 1, 1, 1, 0x5, 0x4, 0], [0, 23, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 55, 4096, 1, 1, 1, 0x5, 0x4, 0x1], [0, 23, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 55, 4096, 1, 1, 1, 0x5, 0x2, 0], [0, 23, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 55, 4096, 1, 1, 1, 0x5, 0x2, 0x1], [0, 23, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 55, 4096, 1, 1, 1, 0x2, 0x4, 0], [0, 23, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 55, 4096, 1, 1, 1, 0x2, 0x4, 0x1], [0, 23, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 55, 4096, 1, 1, 1, 0x2, 0x2, 0], [0, 23, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 55, 4096, 1, 1, 1, 0x2, 0x2, 0x1], [0, 23, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 45, 4096, 1, 1, 1, 0, 0x4, 0], [0, 8, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 45, 4096, 1, 1, 1, 0, 0x4, 0x1], [0, 8, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 45, 4096, 1, 1, 1, 0, 0x2, 0], [0, 8, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 45, 4096, 1, 1, 1, 0, 0x2, 0x1], [0, 8, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 45, 4096, 1, 1, 1, 0x4, 0x4, 0], [0, 8, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 45, 4096, 1, 1, 1, 0x4, 0x4, 0x1], [0, 8, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 45, 4096, 1, 1, 1, 0x4, 0x2, 0], [0, 8, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 45, 4096, 1, 1, 1, 0x4, 0x2, 0x1], [0, 8, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 45, 4096, 1, 1, 1, 0x5, 0x4, 0], [0, 8, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 45, 4096, 1, 1, 1, 0x5, 0x4, 0x1], [0, 8, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 45, 4096, 1, 1, 1, 0x5, 0x2, 0], [0, 8, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 45, 4096, 1, 1, 1, 0x5, 0x2, 0x1], [0, 8, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 45, 4096, 1, 1, 1, 0x2, 0x4, 0], [0, 8, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 45, 4096, 1, 1, 1, 0x2, 0x4, 0x1], [0, 8, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 45, 4096, 1, 1, 1, 0x2, 0x2, 0], [0, 8, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 45, 4096, 1, 1, 1, 0x2, 0x2, 0x1], [0, 8, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 20, 4096, 1, 1, 1, 0, 0x4, 0], [0, 28, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 20, 4096, 1, 1, 1, 0, 0x4, 0x1], [0, 28, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 20, 4096, 1, 1, 1, 0, 0x2, 0], [0, 28, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 20, 4096, 1, 1, 1, 0, 0x2, 0x1], [0, 28, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 20, 4096, 1, 1, 1, 0x4, 0x4, 0], [0, 28, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 20, 4096, 1, 1, 1, 0x4, 0x4, 0x1], [0, 28, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 20, 4096, 1, 1, 1, 0x4, 0x2, 0], [0, 28, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 20, 4096, 1, 1, 1, 0x4, 0x2, 0x1], [0, 28, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 20, 4096, 1, 1, 1, 0x5, 0x4, 0], [0, 28, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 20, 4096, 1, 1, 1, 0x5, 0x4, 0x1], [0, 28, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 20, 4096, 1, 1, 1, 0x5, 0x2, 0], [0, 28, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 20, 4096, 1, 1, 1, 0x5, 0x2, 0x1], [0, 28, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 20, 4096, 1, 1, 1, 0x2, 0x4, 0], [0, 28, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 20, 4096, 1, 1, 1, 0x2, 0x4, 0x1], [0, 28, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 20, 4096, 1, 1, 1, 0x2, 0x2, 0], [0, 28, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 20, 4096, 1, 1, 1, 0x2, 0x2, 0x1], [0, 28, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 41, 4096, 1, 1, 1, 0, 0x4, 0], [0, 28, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 41, 4096, 1, 1, 1, 0, 0x4, 0x1], [0, 28, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 41, 4096, 1, 1, 1, 0, 0x2, 0], [0, 28, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 41, 4096, 1, 1, 1, 0, 0x2, 0x1], [0, 28, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 41, 4096, 1, 1, 1, 0x4, 0x4, 0], [0, 28, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 41, 4096, 1, 1, 1, 0x4, 0x4, 0x1], [0, 28, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 41, 4096, 1, 1, 1, 0x4, 0x2, 0], [0, 28, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 41, 4096, 1, 1, 1, 0x4, 0x2, 0x1], [0, 28, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 41, 4096, 1, 1, 1, 0x5, 0x4, 0], [0, 28, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 41, 4096, 1, 1, 1, 0x5, 0x4, 0x1], [0, 28, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 41, 4096, 1, 1, 1, 0x5, 0x2, 0], [0, 28, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 41, 4096, 1, 1, 1, 0x5, 0x2, 0x1], [0, 28, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 41, 4096, 1, 1, 1, 0x2, 0x4, 0], [0, 28, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 41, 4096, 1, 1, 1, 0x2, 0x4, 0x1], [0, 28, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 41, 4096, 1, 1, 1, 0x2, 0x2, 0], [0, 28, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 41, 4096, 1, 1, 1, 0x2, 0x2, 0x1], [0, 28, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 61, 4096, 1, 1, 1, 0, 0x4, 0], [0, 25, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 61, 4096, 1, 1, 1, 0, 0x4, 0x1], [0, 25, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 61, 4096, 1, 1, 1, 0, 0x2, 0], [0, 25, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 61, 4096, 1, 1, 1, 0, 0x2, 0x1], [0, 25, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 61, 4096, 1, 1, 1, 0x4, 0x4, 0], [0, 25, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 61, 4096, 1, 1, 1, 0x4, 0x4, 0x1], [0, 25, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 61, 4096, 1, 1, 1, 0x4, 0x2, 0], [0, 25, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 61, 4096, 1, 1, 1, 0x4, 0x2, 0x1], [0, 25, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 61, 4096, 1, 1, 1, 0x5, 0x4, 0], [0, 25, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 61, 4096, 1, 1, 1, 0x5, 0x4, 0x1], [0, 25, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 61, 4096, 1, 1, 1, 0x5, 0x2, 0], [0, 25, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 61, 4096, 1, 1, 1, 0x5, 0x2, 0x1], [0, 25, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 61, 4096, 1, 1, 1, 0x2, 0x4, 0], [0, 25, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 61, 4096, 1, 1, 1, 0x2, 0x4, 0x1], [0, 25, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 61, 4096, 1, 1, 1, 0x2, 0x2, 0], [0, 25, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 61, 4096, 1, 1, 1, 0x2, 0x2, 0x1], [0, 25, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 34, 4096, 1, 1, 1, 0, 0x4, 0], [0, 18, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 34, 4096, 1, 1, 1, 0, 0x4, 0x1], [0, 18, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 34, 4096, 1, 1, 1, 0, 0x2, 0], [0, 18, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 34, 4096, 1, 1, 1, 0, 0x2, 0x1], [0, 18, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 34, 4096, 1, 1, 1, 0x4, 0x4, 0], [0, 18, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 34, 4096, 1, 1, 1, 0x4, 0x4, 0x1], [0, 18, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 34, 4096, 1, 1, 1, 0x4, 0x2, 0], [0, 18, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 34, 4096, 1, 1, 1, 0x4, 0x2, 0x1], [0, 18, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 34, 4096, 1, 1, 1, 0x5, 0x4, 0], [0, 18, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 34, 4096, 1, 1, 1, 0x5, 0x4, 0x1], [0, 18, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 34, 4096, 1, 1, 1, 0x5, 0x2, 0], [0, 18, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 34, 4096, 1, 1, 1, 0x5, 0x2, 0x1], [0, 18, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 34, 4096, 1, 1, 1, 0x2, 0x4, 0], [0, 18, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 34, 4096, 1, 1, 1, 0x2, 0x4, 0x1], [0, 18, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 34, 4096, 1, 1, 1, 0x2, 0x2, 0], [0, 18, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 34, 4096, 1, 1, 1, 0x2, 0x2, 0x1], [0, 18, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 39, 4096, 1, 1, 1, 0, 0x4, 0], [0, 37, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 39, 4096, 1, 1, 1, 0, 0x4, 0x1], [0, 37, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 39, 4096, 1, 1, 1, 0, 0x2, 0], [0, 37, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 39, 4096, 1, 1, 1, 0, 0x2, 0x1], [0, 37, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 39, 4096, 1, 1, 1, 0x4, 0x4, 0], [0, 37, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 39, 4096, 1, 1, 1, 0x4, 0x4, 0x1], [0, 37, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 39, 4096, 1, 1, 1, 0x4, 0x2, 0], [0, 37, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 39, 4096, 1, 1, 1, 0x4, 0x2, 0x1], [0, 37, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 39, 4096, 1, 1, 1, 0x5, 0x4, 0], [0, 37, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 39, 4096, 1, 1, 1, 0x5, 0x4, 0x1], [0, 37, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 39, 4096, 1, 1, 1, 0x5, 0x2, 0], [0, 37, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 39, 4096, 1, 1, 1, 0x5, 0x2, 0x1], [0, 37, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 39, 4096, 1, 1, 1, 0x2, 0x4, 0], [0, 37, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 39, 4096, 1, 1, 1, 0x2, 0x4, 0x1], [0, 37, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 1, 39, 4096, 1, 1, 1, 0x2, 0x2, 0], [0, 37, 4096, 1, 0, 0, 0, 0x2]),
        ([0, 1, 39, 4096, 1, 1, 1, 0x2, 0x2, 0x1], [0, 37, 4096, 1, 0, 0, 0, 0x3]),
        ([0, 2, 0, 1920, 1080, 1, 3, 0, 0x4, 0], [1, 0, 1920, 1080, 1, 3, 0, 0]),
        ([0, 2, 0, 1920, 1080, 1, 3, 0, 0x4, 0x1], [1, 0, 1920, 1080, 1, 3, 0, 0x1]),
        ([0, 2, 0, 1920, 1080, 6, 3, 0, 0x2, 0], [1, 0, 1920, 1080, 6, 3, 0, 0]),
        ([0, 2, 0, 1920, 1080, 6, 3, 0, 0x2, 0x1], [1, 0, 1920, 1080, 6, 3, 0, 0x1]),
        ([0, 2, 0, 1920, 1080, 1, 3, 0x4, 0x4, 0], [1, 0, 1920, 1080, 1, 3, 0, 0x2]),
        ([0, 2, 0, 1920, 1080, 1, 3, 0x4, 0x4, 0x1], [1, 0, 1920, 1080, 1, 3, 0, 0x3]),
        ([0, 2, 0, 1920, 1080, 6, 3, 0x4, 0x2, 0], [1, 0, 1920, 1080, 6, 3, 0, 0x2]),
        ([0, 2, 0, 1920, 1080, 6, 3, 0x4, 0x2, 0x1], [1, 0, 1920, 1080, 6, 3, 0, 0x3]),
        ([0, 2, 0, 1920, 1080, 1, 3, 0x5, 0x4, 0], [1, 0, 1920, 1080, 1, 3, 0, 0x2]),
        ([0, 2, 0, 1920, 1080, 1, 3, 0x5, 0x4, 0x1], [1, 0, 1920, 1080, 1, 3, 0, 0x3]),
        ([0, 2, 0, 1920, 1080, 6, 3, 0x5, 0x2, 0], [1, 0, 1920, 1080, 6, 3, 0, 0x2]),
        ([0, 2, 0, 1920, 1080, 6, 3, 0x5, 0x2, 0x1], [1, 0, 1920, 1080, 6, 3, 0, 0x3]),
        ([0, 2, 0, 1920, 1080, 1, 3, 0x2, 0x4, 0], [1, 0, 1920, 1080, 1, 3, 0, 0]),
        ([0, 2, 0, 1920, 1080, 1, 3, 0x2, 0x4, 0x1], [1, 0, 1920, 1080, 1, 3, 0, 0x1]),
        ([0, 2, 0, 1920, 1080, 6, 3, 0x2, 0x2, 0], [1, 0, 1920, 1080, 6, 3, 0, 0]),
        ([0, 2, 0, 1920, 1080, 6, 3, 0x2, 0x2, 0x1], [1, 0, 1920, 1080, 6, 3, 0, 0x1]),
        ([0, 2, 10, 1920, 1080, 1, 3, 0, 0x4, 0], [1, 4, 1920, 1080, 1, 3, 0, 0]),
        ([0, 2, 10, 1920, 1080, 1, 3, 0, 0x4, 0x1], [1, 4, 1920, 1080, 1, 3, 0, 0x1]),
        ([0, 2, 10, 1920, 1080, 6, 3, 0, 0x2, 0], [1, 4, 1920, 1080, 6, 3, 0, 0]),
        ([0, 2, 10, 1920, 1080, 6, 3, 0, 0x2, 0x1], [1, 4, 1920, 1080, 6, 3, 0, 0x1]),
        ([0, 2, 10, 1920, 1080, 1, 3, 0x4, 0x4, 0], [1, 4, 1920, 1080, 1, 3, 0, 0x2]),
        ([0, 2, 10, 1920, 1080, 1, 3, 0x4, 0x4, 0x1], [1, 4, 1920, 1080, 1, 3, 0, 0x3]),
        ([0, 2, 10, 1920, 1080, 6, 3, 0x4, 0x2, 0], [1, 4, 1920, 1080, 6, 3, 0, 0x2]),
        ([0, 2, 10, 1920, 1080, 6, 3, 0x4, 0x2, 0x1], [1, 4, 1920, 1080, 6, 3, 0, 0x3]),
        ([0, 2, 10, 1920, 1080, 1, 3, 0x5, 0x4, 0], [1, 4, 1920, 1080, 1, 3, 0, 0x2]),
        ([0, 2, 10, 1920, 1080, 1, 3, 0x5, 0x4, 0x1], [1, 4, 1920, 1080, 1, 3, 0, 0x3]),
        ([0, 2, 10, 1920, 1080, 6, 3, 0x5, 0x2, 0], [1, 4, 1920, 1080, 6, 3, 0, 0x2]),
        ([0, 2, 10, 1920, 1080, 6, 3, 0x5, 0x2, 0x1], [1, 4, 1920, 1080, 6, 3, 0, 0x3]),
        ([0, 2, 10, 1920, 1080, 1, 3, 0x2, 0x4, 0], [1, 4, 1920, 1080, 1, 3, 0, 0]),
        ([0, 2, 10, 1920, 1080, 1, 3, 0x2, 0x4, 0x1], [1, 4, 1920, 1080, 1, 3, 0, 0x1]),
        ([0, 2, 10, 1920, 1080, 6, 3, 0x2, 0x2, 0], [1, 4, 1920, 1080, 6, 3, 0, 0]),
        ([0, 2, 10, 1920, 1080, 6, 3, 0x2, 0x2, 0x1], [1, 4, 1920, 1080, 6, 3, 0, 0x1]),
        ([0, 2, 40, 1920, 1080, 1, 3, 0, 0x4, 0], [1, 28, 1920, 1080, 1, 3, 0, 0x4]),
        ([0, 2, 40, 1920, 1080, 1, 3, 0, 0x4, 0x1], [1, 28, 1920, 1080, 1, 3, 0, 0x5]),
        ([0, 2, 40, 1920, 1080, 6, 3, 0, 0x2, 0], [1, 28, 1920, 1080, 6, 3, 0, 0x4]),
        ([0, 2, 40, 1920, 1080, 6, 3, 0, 0x2, 0x1], [1, 28, 1920, 1080, 6, 3, 0, 0x5]),
        ([0, 2, 40, 1920, 1080, 1, 3, 0x4, 0x4, 0], [1, 28, 1920, 1080, 1, 3, 0, 0x6]),
        ([0, 2, 40, 1920, 1080, 1, 3, 0x4, 0x4, 0x1], [1, 28, 1920, 1080, 1, 3, 0, 0x7]),
        ([0, 2, 40, 1920, 1080, 6, 3, 0x4, 0x2, 0], [1, 28, 1920, 1080, 6, 3, 0, 0x6]),
        ([0, 2, 40, 1920, 1080, 6, 3, 0x4, 0x2, 0x1], [1, 28, 1920, 1080, 6, 3, 0, 0x7]),
        ([0, 2, 40, 1920, 1080, 1, 3, 0x5, 0x4, 0], [1, 28, 1920, 1080, 1, 3, 0, 0x6]),
        ([0, 2, 40, 1920, 1080, 1, 3, 0x5, 0x4, 0x1], [1, 28, 1920, 1080, 1, 3, 0, 0x7]),
        ([0, 2, 40, 1920, 1080, 6, 3, 0x5, 0x2, 0], [1, 28, 1920, 1080, 6, 3, 0, 0x6]),
        ([0, 2, 40, 1920, 1080, 6, 3, 0x5, 0x2, 0x1], [1, 28, 1920, 1080, 6, 3, 0, 0x7]),
        ([0, 2, 40, 1920, 1080, 1, 3, 0x2, 0x4, 0], [1, 28, 1920, 1080, 1, 3, 0, 0x4]),
        ([0, 2, 40, 1920, 1080, 1, 3, 0x2, 0x4, 0x1], [1, 28, 1920, 1080, 1, 3, 0, 0x5]),
        ([0, 2, 40, 1920, 1080, 6, 3, 0x2, 0x2, 0], [1, 28, 1920, 1080, 6, 3, 0, 0x4]),
        ([0, 2, 40, 1920, 1080, 6, 3, 0x2, 0x2, 0x1], [1, 28, 1920, 1080, 6, 3, 0, 0x5]),
        ([0, 2, 55, 1920, 1080, 1, 3, 0, 0x4, 0], [1, 23, 1920, 1080, 1, 3, 0, 0x4]),
        ([0, 2, 55, 1920, 1080, 1, 3, 0, 0x4, 0x1], [1, 23, 1920, 1080, 1, 3, 0, 0x5]),
        ([0, 2, 55, 1920, 1080, 6, 3, 0, 0x2, 0], [1, 23, 1920, 1080, 6, 3, 0, 0x4]),
        ([0, 2, 55, 1920, 1080, 6, 3, 0, 0x2, 0x1], [1, 23, 1920, 1080, 6, 3, 0, 0x5]),
        ([0, 2, 55, 1920, 1080, 1, 3, 0x4, 0x4, 0], [1, 23, 1920, 1080, 1, 3, 0, 0x6]),
        ([0, 2, 55, 1920, 1080, 1, 3, 0x4, 0x4, 0x1], [1, 23, 1920, 1080, 1, 3, 0, 0x7]),
        ([0, 2, 55, 1920, 1080, 6, 3, 0x4, 0x2, 0], [1, 23, 1920, 1080, 6, 3, 0, 0x6]),
        ([0, 2, 55, 1920, 1080, 6, 3, 0x4, 0x2, 0x1], [1, 23, 1920, 1080, 6, 3, 0, 0x7]),
        ([0, 2, 55, 1920, 1080, 1, 3, 0x5, 0x4, 0], [1, 23, 1920, 1080, 1, 3, 0, 0x6]),
        ([0, 2, 55, 1920, 1080, 1, 3, 0x5, 0x4, 0x1], [1, 23, 1920, 1080, 1, 3, 0, 0x7]),
        ([0, 2, 55, 1920, 1080, 6, 3, 0x5, 0x2, 0], [1, 23, 1920, 1080, 6, 3, 0, 0x6]),
        ([0, 2, 55, 1920, 1080, 6, 3, 0x5, 0x2, 0x1], [1, 23, 1920, 1080, 6, 3, 0, 0x7]),
        ([0, 2, 55, 1920, 1080, 1, 3, 0x2, 0x4, 0], [1, 23, 1920, 1080, 1, 3, 0, 0x4]),
        ([0, 2, 55, 1920, 1080, 1, 3, 0x2, 0x4, 0x1], [1, 23, 1920, 1080, 1, 3, 0, 0x5]),
        ([0, 2, 55, 1920, 1080, 6, 3, 0x2, 0x2, 0], [1, 23, 1920, 1080, 6, 3, 0, 0x4]),
        ([0, 2, 55, 1920, 1080, 6, 3, 0x2, 0x2, 0x1], [1, 23, 1920, 1080, 6, 3, 0, 0x5]),
        ([0, 2, 45, 1920, 1080, 1, 3, 0, 0x4, 0], [1, 8, 1920, 1080, 1, 3, 0, 0x24]),
        ([0, 2, 45, 1920, 1080, 1, 3, 0, 0x4, 0x1], [1, 8, 1920, 1080, 1, 3, 0, 0x25]),
        ([0, 2, 45, 1920, 1080, 6, 3, 0, 0x2, 0], [1, 8, 1920, 1080, 6, 3, 0, 0x24]),
        ([0, 2, 45, 1920, 1080, 6, 3, 0, 0x2, 0x1], [1, 8, 1920, 1080, 6, 3, 0, 0x25]),
        ([0, 2, 45, 1920, 1080, 1, 3, 0x4, 0x4, 0], [1, 8, 1920, 1080, 1, 3, 0, 0x26]),
        ([0, 2, 45, 1920, 1080, 1, 3, 0x4, 0x4, 0x1], [1, 8, 1920, 1080, 1, 3, 0, 0x27]),
        ([0, 2, 45, 1920, 1080, 6, 3, 0x4, 0x2, 0], [1, 8, 1920, 1080, 6, 3, 0, 0x26]),
        ([0, 2, 45, 1920, 1080, 6, 3, 0x4, 0x2, 0x1], [1, 8, 1920, 1080, 6, 3, 0, 0x27]),
        ([0, 2, 45, 1920, 1080, 1, 3, 0x5, 0x4, 0], [1, 8, 1920, 1080, 1, 3, 0, 0x26]),
        ([0, 2, 45, 1920, 1080, 1, 3, 0x5, 0x4, 0x1], [1, 8, 1920, 1080, 1, 3, 0, 0x27]),
        ([0, 2, 45, 1920, 1080, 6, 3, 0x5, 0x2, 0], [1, 8, 1920, 1080, 6, 3, 0, 0x26]),
        ([0, 2, 45, 1920, 1080, 6, 3, 0x5, 0x2, 0x1], [1, 8, 1920, 1080, 6, 3, 0, 0x27]),
        ([0, 2, 45, 1920, 1080, 1, 3, 0x2, 0x4, 0], [1, 8, 1920, 1080, 1, 3, 0, 0x24]),
        ([0, 2, 45, 1920, 1080, 1, 3, 0x2, 0x4, 0x1], [1, 8, 1920, 1080, 1, 3, 0, 0x25]),
        ([0, 2, 45, 1920, 1080, 6, 3, 0x2, 0x2, 0], [1, 8, 1920, 1080, 6, 3, 0, 0x24]),
        ([0, 2, 45, 1920, 1080, 6, 3, 0x2, 0x2, 0x1], [1, 8, 1920, 1080, 6, 3, 0, 0x25]),
        ([0, 2, 20, 1920, 1080, 1, 3, 0, 0x4, 0], [1, 28, 1920, 1080, 1, 3, 0, 0x24]),
        ([0, 2, 20, 1920, 1080, 1, 3, 0, 0x4, 0x1], [1, 28, 1920, 1080, 1, 3, 0, 0x25]),
        ([0, 2, 20, 1920, 1080, 6, 3, 0, 0x2, 0], [1, 28, 1920, 1080, 6, 3, 0, 0x24]),
        ([0, 2, 20, 1920, 1080, 6, 3, 0, 0x2, 0x1], [1, 28, 1920, 1080, 6, 3, 0, 0x25]),
        ([0, 2, 20, 1920, 1080, 1, 3, 0x4, 0x4, 0], [1, 28, 1920, 1080, 1, 3, 0, 0x26]),
        ([0, 2, 20, 1920, 1080, 1, 3, 0x4, 0x4, 0x1], [1, 28, 1920, 1080, 1, 3, 0, 0x27]),
        ([0, 2, 20, 1920, 1080, 6, 3, 0x4, 0x2, 0], [1, 28, 1920, 1080, 6, 3, 0, 0x26]),
        ([0, 2, 20, 1920, 1080, 6, 3, 0x4, 0x2, 0x1], [1, 28, 1920, 1080, 6, 3, 0, 0x27]),
        ([0, 2, 20, 1920, 1080, 1, 3, 0x5, 0x4, 0], [1, 28, 1920, 1080, 1, 3, 0, 0x26]),
        ([0, 2, 20, 1920, 1080, 1, 3, 0x5, 0x4, 0x1], [1, 28, 1920, 1080, 1, 3, 0, 0x27]),
        ([0, 2, 20, 1920, 1080, 6, 3, 0x5, 0x2, 0], [1, 28, 1920, 1080, 6, 3, 0, 0x26]),
        ([0, 2, 20, 1920, 1080, 6, 3, 0x5, 0x2, 0x1], [1, 28, 1920, 1080, 6, 3, 0, 0x27]),
        ([0, 2, 20, 1920, 1080, 1, 3, 0x2, 0x4, 0], [1, 28, 1920, 1080, 1, 3, 0, 0x24]),
        ([0, 2, 20, 1920, 1080, 1, 3, 0x2, 0x4, 0x1], [1, 28, 1920, 1080, 1, 3, 0, 0x25]),
        ([0, 2, 20, 1920, 1080, 6, 3, 0x2, 0x2, 0], [1, 28, 1920, 1080, 6, 3, 0, 0x24]),
        ([0, 2, 20, 1920, 1080, 6, 3, 0x2, 0x2, 0x1], [1, 28, 1920, 1080, 6, 3, 0, 0x25]),
        ([0, 2, 41, 1920, 1080, 1, 3, 0, 0x4, 0], [1, 28, 1920, 1080, 1, 3, 0, 0]),
        ([0, 2, 41, 1920, 1080, 1, 3, 0, 0x4, 0x1], [1, 28, 1920, 1080, 1, 3, 0, 0x1]),
        ([0, 2, 41, 1920, 1080, 6, 3, 0, 0x2, 0], [1, 28, 1920, 1080, 6, 3, 0, 0]),
        ([0, 2, 41, 1920, 1080, 6, 3, 0, 0x2, 0x1], [1, 28, 1920, 1080, 6, 3, 0, 0x1]),
        ([0, 2, 41, 1920, 1080, 1, 3, 0x4, 0x4, 0], [1, 28, 1920, 1080, 1, 3, 0, 0x2]),
        ([0, 2, 41, 1920, 1080, 1, 3, 0x4, 0x4, 0x1], [1, 28, 1920, 1080, 1, 3, 0, 0x3]),
        ([0, 2, 41, 1920, 1080, 6, 3, 0x4, 0x2, 0], [1, 28, 1920, 1080, 6, 3, 0, 0x2]),
        ([0, 2, 41, 1920, 1080, 6, 3, 0x4, 0x2, 0x1], [1, 28, 1920, 1080, 6, 3, 0, 0x3]),
        ([0, 2, 41, 1920, 1080, 1, 3, 0x5, 0x4, 0], [1, 28, 1920, 1080, 1, 3, 0, 0x2]),
        ([0, 2, 41, 1920, 1080, 1, 3, 0x5, 0x4, 0x1], [1, 28, 1920, 1080, 1, 3, 0, 0x3]),
        ([0, 2, 41, 1920, 1080, 6, 3, 0x5, 0x2, 0], [1, 28, 1920, 1080, 6, 3, 0, 0x2]),
        ([0, 2, 41, 1920, 1080, 6, 3, 0x5, 0x2, 0x1], [1, 28, 1920, 1080, 6, 3, 0, 0x3]),
        ([0, 2, 41, 1920, 1080, 1, 3, 0x2, 0x4, 0], [1, 28, 1920, 1080, 1, 3, 0, 0]),
        ([0, 2, 41, 1920, 1080, 1, 3, 0x2, 0x4, 0x1], [1, 28, 1920, 1080, 1, 3, 0, 0x1]),
        ([0, 2, 41, 1920, 1080, 6, 3, 0x2, 0x2, 0], [1, 28, 1920, 1080, 6, 3, 0, 0]),
        ([0, 2, 41, 1920, 1080, 6, 3, 0x2, 0x2, 0x1], [1, 28, 1920, 1080, 6, 3, 0, 0x1]),
        ([0, 2, 61, 1920, 1080, 1, 3, 0, 0x4, 0], [1, 25, 1920, 1080, 1, 3, 0, 0]),
        ([0, 2, 61, 1920, 1080, 1, 3, 0, 0x4, 0x1], [1, 25, 1920, 1080, 1, 3, 0, 0x1]),
        ([0, 2, 61, 1920, 1080, 6, 3, 0, 0x2, 0], [1, 25, 1920, 1080, 6, 3, 0, 0]),
        ([0, 2, 61, 1920, 1080, 6, 3, 0, 0x2, 0x1], [1, 25, 1920, 1080, 6, 3, 0, 0x1]),
        ([0, 2, 61, 1920, 1080, 1, 3, 0x4, 0x4, 0], [1, 25, 1920, 1080, 1, 3, 0, 0x2]),
        ([0, 2, 61, 1920, 1080, 1, 3, 0x4, 0x4, 0x1], [1, 25, 1920, 1080, 1, 3, 0, 0x3]),
        ([0, 2, 61, 1920, 1080, 6, 3, 0x4, 0x2, 0], [1, 25, 1920, 1080, 6, 3, 0, 0x2]),
        ([0, 2, 61, 1920, 1080, 6, 3, 0x4, 0x2, 0x1], [1, 25, 1920, 1080, 6, 3, 0, 0x3]),
        ([0, 2, 61, 1920, 1080, 1, 3, 0x5, 0x4, 0], [1, 25, 1920, 1080, 1, 3, 0, 0x2]),
        ([0, 2, 61, 1920, 1080, 1, 3, 0x5, 0x4, 0x1], [1, 25, 1920, 1080, 1, 3, 0, 0x3]),
        ([0, 2, 61, 1920, 1080, 6, 3, 0x5, 0x2, 0], [1, 25, 1920, 1080, 6, 3, 0, 0x2]),
        ([0, 2, 61, 1920, 1080, 6, 3, 0x5, 0x2, 0x1], [1, 25, 1920, 1080, 6, 3, 0, 0x3]),
        ([0, 2, 61, 1920, 1080, 1, 3, 0x2, 0x4, 0], [1, 25, 1920, 1080, 1, 3, 0, 0]),
        ([0, 2, 61, 1920, 1080, 1, 3, 0x2, 0x4, 0x1], [1, 25, 1920, 1080, 1, 3, 0, 0x1]),
        ([0, 2, 61, 1920, 1080, 6, 3, 0x2, 0x2, 0], [1, 25, 1920, 1080, 6, 3, 0, 0]),
        ([0, 2, 61, 1920, 1080, 6, 3, 0x2, 0x2, 0x1], [1, 25, 1920, 1080, 6, 3, 0, 0x1]),
        ([0, 2, 34, 1920, 1080, 1, 3, 0, 0x4, 0], [1, 18, 1920, 1080, 1, 3, 0, 0]),
        ([0, 2, 34, 1920, 1080, 1, 3, 0, 0x4, 0x1], [1, 18, 1920, 1080, 1, 3, 0, 0x1]),
        ([0, 2, 34, 1920, 1080, 6, 3, 0, 0x2, 0], [1, 18, 1920, 1080, 6, 3, 0, 0]),
        ([0, 2, 34, 1920, 1080, 6, 3, 0, 0x2, 0x1], [1, 18, 1920, 1080, 6, 3, 0, 0x1]),
        ([0, 2, 34, 1920, 1080, 1, 3, 0x4, 0x4, 0], [1, 18, 1920, 1080, 1, 3, 0, 0x2]),
        ([0, 2, 34, 1920, 1080, 1, 3, 0x4, 0x4, 0x1], [1, 18, 1920, 1080, 1, 3, 0, 0x3]),
        ([0, 2, 34, 1920, 1080, 6, 3, 0x4, 0x2, 0], [1, 18, 1920, 1080, 6, 3, 0, 0x2]),
        ([0, 2, 34, 1920, 1080, 6, 3, 0x4, 0x2, 0x1], [1, 18, 1920, 1080, 6, 3, 0, 0x3]),
        ([0, 2, 34, 1920, 1080, 1, 3, 0x5, 0x4, 0], [1, 18, 1920, 1080, 1, 3, 0, 0x2]),
        ([0, 2, 34, 1920, 1080, 1, 3, 0x5, 0x4, 0x1], [1, 18, 1920, 1080, 1, 3, 0, 0x3]),
        ([0, 2, 34, 1920, 1080, 6, 3, 0x5, 0x2, 0], [1, 18, 1920, 1080, 6, 3, 0, 0x2]),
        ([0, 2, 34, 1920, 1080, 6, 3, 0x5, 0x2, 0x1], [1, 18, 1920, 1080, 6, 3, 0, 0x3]),
        ([0, 2, 34, 1920, 1080, 1, 3, 0x2, 0x4, 0], [1, 18, 1920, 1080, 1, 3, 0, 0]),
        ([0, 2, 34, 1920, 1080, 1, 3, 0x2, 0x4, 0x1], [1, 18, 1920, 1080, 1, 3, 0, 0x1]),
        ([0, 2, 34, 1920, 1080, 6, 3, 0x2, 0x2, 0], [1, 18, 1920, 1080, 6, 3, 0, 0]),
        ([0, 2, 34, 1920, 1080, 6, 3, 0x2, 0x2, 0x1], [1, 18, 1920, 1080, 6, 3, 0, 0x1]),
        ([0, 2, 39, 1920, 1080, 1, 3, 0, 0x4, 0], [1, 37, 1920, 1080, 1, 3, 0, 0]),
        ([0, 2, 39, 1920, 1080, 1, 3, 0, 0x4, 0x1], [1, 37, 1920, 1080, 1, 3, 0, 0x1]),
        ([0, 2, 39, 1920, 1080, 6, 3, 0, 0x2, 0], [1, 37, 1920, 1080, 6, 3, 0, 0]),
        ([0, 2, 39, 1920, 1080, 6, 3, 0, 0x2, 0x1], [1, 37, 1920, 1080, 6, 3, 0, 0x1]),
        ([0, 2, 39, 1920, 1080, 1, 3, 0x4, 0x4, 0], [1, 37, 1920, 1080, 1, 3, 0, 0x2]),
        ([0, 2, 39, 1920, 1080, 1, 3, 0x4, 0x4, 0x1], [1, 37, 1920, 1080, 1, 3, 0, 0x3]),
        ([0, 2, 39, 1920, 1080, 6, 3, 0x4, 0x2, 0], [1, 37, 1920, 1080, 6, 3, 0, 0x2]),
        ([0, 2, 39, 1920, 1080, 6, 3, 0x4, 0x2, 0x1], [1, 37, 1920, 1080, 6, 3, 0, 0x3]),
        ([0, 2, 39, 1920, 1080, 1, 3, 0x5, 0x4, 0], [1, 37, 1920, 1080, 1, 3, 0, 0x2]),
        ([0, 2, 39, 1920, 1080, 1, 3, 0x5, 0x4, 0x1], [1, 37, 1920, 1080, 1, 3, 0, 0x3]),
        ([0, 2, 39, 1920, 1080, 6, 3, 0x5, 0x2, 0], [1, 37, 1920, 1080, 6, 3, 0, 0x2]),
        ([0, 2, 39, 1920, 1080, 6, 3, 0x5, 0x2, 0x1], [1, 37, 1920, 1080, 6, 3, 0, 0x3]),
        ([0, 2, 39, 1920, 1080, 1, 3, 0x2, 0x4, 0], [1, 37, 1920, 1080, 1, 3, 0, 0]),
        ([0, 2, 39, 1920, 1080, 1, 3, 0x2, 0x4, 0x1], [1, 37, 1920, 1080, 1, 3, 0, 0x1]),
        ([0, 2, 39, 1920, 1080, 6, 3, 0x2, 0x2, 0], [1, 37, 1920, 1080, 6, 3, 0, 0]),
        ([0, 2, 39, 1920, 1080, 6, 3, 0x2, 0x2, 0x1], [1, 37, 1920, 1080, 6, 3, 0, 0x1]),
        ([0, 3, 0, 1920, 1080, 1, 3, 0, 0x4, 0], [2, 0, 1920, 1080, 1, 3, 0, 0]),
        ([0, 3, 0, 1920, 1080, 1, 3, 0, 0x4, 0x1], [2, 0, 1920, 1080, 1, 3, 0, 0x1]),
        ([0, 3, 0, 1920, 1080, 6, 3, 0, 0x2, 0], [3, 0, 1920, 1080, 6, 3, 0, 0]),
        ([0, 3, 0, 1920, 1080, 6, 3, 0, 0x2, 0x1], [3, 0, 1920, 1080, 6, 3, 0, 0x1]),
        ([0, 3, 0, 1920, 1080, 1, 3, 0x4, 0x4, 0], [2, 0, 1920, 1080, 1, 3, 0, 0x2]),
        ([0, 3, 0, 1920, 1080, 1, 3, 0x4, 0x4, 0x1], [2, 0, 1920, 1080, 1, 3, 0, 0x3]),
        ([0, 3, 0, 1920, 1080, 6, 3, 0x4, 0x2, 0], [3, 0, 1920, 1080, 6, 3, 0, 0x2]),
        ([0, 3, 0, 1920, 1080, 6, 3, 0x4, 0x2, 0x1], [3, 0, 1920, 1080, 6, 3, 0, 0x3]),
        ([0, 3, 0, 1920, 1080, 1, 3, 0x5, 0x4, 0], [2, 0, 1920, 1080, 1, 3, 0, 0x2]),
        ([0, 3, 0, 1920, 1080, 1, 3, 0x5, 0x4, 0x1], [2, 0, 1920, 1080, 1, 3, 0, 0x3]),
        ([0, 3, 0, 1920, 1080, 6, 3, 0x5, 0x2, 0], [3, 0, 1920, 1080, 6, 3, 0, 0x2]),
        ([0, 3, 0, 1920, 1080, 6, 3, 0x5, 0x2, 0x1], [3, 0, 1920, 1080, 6, 3, 0, 0x3]),
        ([0, 3, 0, 1920, 1080, 1, 3, 0x2, 0x4, 0], [2, 0, 1920, 1080, 1, 3, 0, 0]),
        ([0, 3, 0, 1920, 1080, 1, 3, 0x2, 0x4, 0x1], [2, 0, 1920, 1080, 1, 3, 0, 0x1]),
        ([0, 3, 0, 1920, 1080, 6, 3, 0x2, 0x2, 0], [3, 0, 1920, 1080, 6, 3, 0, 0]),
        ([0, 3, 0, 1920, 1080, 6, 3, 0x2, 0x2, 0x1], [3, 0, 1920, 1080, 6, 3, 0, 0x1]),
        ([0, 3, 10, 1920, 1080, 1, 3, 0, 0x4, 0], [2, 4, 1920, 1080, 1, 3, 0, 0]),
        ([0, 3, 10, 1920, 1080, 1, 3, 0, 0x4, 0x1], [2, 4, 1920, 1080, 1, 3, 0, 0x1]),
        ([0, 3, 10, 1920, 1080, 6, 3, 0, 0x2, 0], [3, 4, 1920, 1080, 6, 3, 0, 0]),
        ([0, 3, 10, 1920, 1080, 6, 3, 0, 0x2, 0x1], [3, 4, 1920, 1080, 6, 3, 0, 0x1]),
        ([0, 3, 10, 1920, 1080, 1, 3, 0x4, 0x4, 0], [2, 4, 1920, 1080, 1, 3, 0, 0x2]),
        ([0, 3, 10, 1920, 1080, 1, 3, 0x4, 0x4, 0x1], [2, 4, 1920, 1080, 1, 3, 0, 0x3]),
        ([0, 3, 10, 1920, 1080, 6, 3, 0x4, 0x2, 0], [3, 4, 1920, 1080, 6, 3, 0, 0x2]),
        ([0, 3, 10, 1920, 1080, 6, 3, 0x4, 0x2, 0x1], [3, 4, 1920, 1080, 6, 3, 0, 0x3]),
        ([0, 3, 10, 1920, 1080, 1, 3, 0x5, 0x4, 0], [2, 4, 1920, 1080, 1, 3, 0, 0x2]),
        ([0, 3, 10, 1920, 1080, 1, 3, 0x5, 0x4, 0x1], [2, 4, 1920, 1080, 1, 3, 0, 0x3]),
        ([0, 3, 10, 1920, 1080, 6, 3, 0x5, 0x2, 0], [3, 4, 1920, 1080, 6, 3, 0, 0x2]),
        ([0, 3, 10, 1920, 1080, 6, 3, 0x5, 0x2, 0x1], [3, 4, 1920, 1080, 6, 3, 0, 0x3]),
        ([0, 3, 10, 1920, 1080, 1, 3, 0x2, 0x4, 0], [2, 4, 1920, 1080, 1, 3, 0, 0]),
        ([0, 3, 10, 1920, 1080, 1, 3, 0x2, 0x4, 0x1], [2, 4, 1920, 1080, 1, 3, 0, 0x1]),
        ([0, 3, 10, 1920, 1080, 6, 3, 0x2, 0x2, 0], [3, 4, 1920, 1080, 6, 3, 0, 0]),
        ([0, 3, 10, 1920, 1080, 6, 3, 0x2, 0x2, 0x1], [3, 4, 1920, 1080, 6, 3, 0, 0x1]),
        ([0, 3, 40, 1920, 1080, 1, 3, 0, 0x4, 0], [2, 28, 1920, 1080, 1, 3, 0, 0x4]),
        ([0, 3, 40, 1920, 1080, 1, 3, 0, 0x4, 0x1], [2, 28, 1920, 1080, 1, 3, 0, 0x5]),
        ([0, 3, 40, 1920, 1080, 6, 3, 0, 0x2, 0], [3, 28, 1920, 1080, 6, 3, 0, 0x4]),
        ([0, 3, 40, 1920, 1080, 6, 3, 0, 0x2, 0x1], [3, 28, 1920, 1080, 6, 3, 0, 0x5]),
        ([0, 3, 40, 1920, 1080, 1, 3, 0x4, 0x4, 0], [2, 28, 1920, 1080, 1, 3, 0, 0x6]),
        ([0, 3, 40, 1920, 1080, 1, 3, 0x4, 0x4, 0x1], [2, 28, 1920, 1080, 1, 3, 0, 0x7]),
        ([0, 3, 40, 1920, 1080, 6, 3, 0x4, 0x2, 0], [3, 28, 1920, 1080, 6, 3, 0, 0x6]),
        ([0, 3, 40, 1920, 1080, 6, 3, 0x4, 0x2, 0x1], [3, 28, 1920, 1080, 6, 3, 0, 0x7]),
        ([0, 3, 40, 1920, 1080, 1, 3, 0x5, 0x4, 0], [2, 28, 1920, 1080, 1, 3, 0, 0x6]),
        ([0, 3, 40, 1920, 1080, 1, 3, 0x5, 0x4, 0x1], [2, 28, 1920, 1080, 1, 3, 0, 0x7]),
        ([0, 3, 40, 1920, 1080, 6, 3, 0x5, 0x2, 0], [3, 28, 1920, 1080, 6, 3, 0, 0x6]),
        ([0, 3, 40, 1920, 1080, 6, 3, 0x5, 0x2, 0x1], [3, 28, 1920, 1080, 6, 3, 0, 0x7]),
        ([0, 3, 40, 1920, 1080, 1, 3, 0x2, 0x4, 0], [2, 28, 1920, 1080, 1, 3, 0, 0x4]),
        ([0, 3, 40, 1920, 1080, 1, 3, 0x2, 0x4, 0x1], [2, 28, 1920, 1080, 1, 3, 0, 0x5]),
        ([0, 3, 40, 1920, 1080, 6, 3, 0x2, 0x2, 0], [3, 28, 1920, 1080, 6, 3, 0, 0x4]),
        ([0, 3, 40, 1920, 1080, 6, 3, 0x2, 0x2, 0x1], [3, 28, 1920, 1080, 6, 3, 0, 0x5]),
        ([0, 3, 55, 1920, 1080, 1, 3, 0, 0x4, 0], [2, 23, 1920, 1080, 1, 3, 0, 0x4]),
        ([0, 3, 55, 1920, 1080, 1, 3, 0, 0x4, 0x1], [2, 23, 1920, 1080, 1, 3, 0, 0x5]),
        ([0, 3, 55, 1920, 1080, 6, 3, 0, 0x2, 0], [3, 23, 1920, 1080, 6, 3, 0, 0x4]),
        ([0, 3, 55, 1920, 1080, 6, 3, 0, 0x2, 0x1], [3, 23, 1920, 1080, 6, 3, 0, 0x5]),
        ([0, 3, 55, 1920, 1080, 1, 3, 0x4, 0x4, 0], [2, 23, 1920, 1080, 1, 3, 0, 0x6]),
        ([0, 3, 55, 1920, 1080, 1, 3, 0x4, 0x4, 0x1], [2, 23, 1920, 1080, 1, 3, 0, 0x7]),
        ([0, 3, 55, 1920, 1080, 6, 3, 0x4, 0x2, 0], [3, 23, 1920, 1080, 6, 3, 0, 0x6]),
        ([0, 3, 55, 1920, 1080, 6, 3, 0x4, 0x2, 0x1], [3, 23, 1920, 1080, 6, 3, 0, 0x7]),
        ([0, 3, 55, 1920, 1080, 1, 3, 0x5, 0x4, 0], [2, 23, 1920, 1080, 1, 3, 0, 0x6]),
        ([0, 3, 55, 1920, 1080, 1, 3, 0x5, 0x4, 0x1], [2, 23, 1920, 1080, 1, 3, 0, 0x7]),
        ([0, 3, 55, 1920, 1080, 6, 3, 0x5, 0x2, 0], [3, 23, 1920, 1080, 6, 3, 0, 0x6]),
        ([0, 3, 55, 1920, 1080, 6, 3, 0x5, 0x2, 0x1], [3, 23, 1920, 1080, 6, 3, 0, 0x7]),
        ([0, 3, 55, 1920, 1080, 1, 3, 0x2, 0x4, 0], [2, 23, 1920, 1080, 1, 3, 0, 0x4]),
        ([0, 3, 55, 1920, 1080, 1, 3, 0x2, 0x4, 0x1], [2, 23, 1920, 1080, 1, 3, 0, 0x5]),
        ([0, 3, 55, 1920, 1080, 6, 3, 0x2, 0x2, 0], [3, 23, 1920, 1080, 6, 3, 0, 0x4]),
        ([0, 3, 55, 1920, 1080, 6, 3, 0x2, 0x2, 0x1], [3, 23, 1920, 1080, 6, 3, 0, 0x5]),
        ([0, 3, 45, 1920, 1080, 1, 3, 0, 0x4, 0], [2, 8, 1920, 1080, 1, 3, 0, 0x24]),
        ([0, 3, 45, 1920, 1080, 1, 3, 0, 0x4, 0x1], [2, 8, 1920, 1080, 1, 3, 0, 0x25]),
        ([0, 3, 45, 1920, 1080, 6, 3, 0, 0x2, 0], [3, 8, 1920, 1080, 6, 3, 0, 0x24]),
        ([0, 3, 45, 1920, 1080, 6, 3, 0, 0x2, 0x1], [3, 8, 1920, 1080, 6, 3, 0, 0x25]),
        ([0, 3, 45, 1920, 1080, 1, 3, 0x4, 0x4, 0], [2, 8, 1920, 1080, 1, 3, 0, 0x26]),
        ([0, 3, 45, 1920, 1080, 1, 3, 0x4, 0x4, 0x1], [2, 8, 1920, 1080, 1, 3, 0, 0x27]),
        ([0, 3, 45, 1920, 1080, 6, 3, 0x4, 0x2, 0], [3, 8, 1920, 1080, 6, 3, 0, 0x26]),
        ([0, 3, 45, 1920, 1080, 6, 3, 0x4, 0x2, 0x1], [3, 8, 1920, 1080, 6, 3, 0, 0x27]),
        ([0, 3, 45, 1920, 1080, 1, 3, 0x5, 0x4, 0], [2, 8, 1920, 1080, 1, 3, 0, 0x26]),
        ([0, 3, 45, 1920, 1080, 1, 3, 0x5, 0x4, 0x1], [2, 8, 1920, 1080, 1, 3, 0, 0x27]),
        ([0, 3, 45, 1920, 1080, 6, 3, 0x5, 0x2, 0], [3, 8, 1920, 1080, 6, 3, 0, 0x26]),
        ([0, 3, 45, 1920, 1080, 6, 3, 0x5, 0x2, 0x1], [3, 8, 1920, 1080, 6, 3, 0, 0x27]),
        ([0, 3, 45, 1920, 1080, 1, 3, 0x2, 0x4, 0], [2, 8, 1920, 1080, 1, 3, 0, 0x24]),
        ([0, 3, 45, 1920, 1080, 1, 3, 0x2, 0x4, 0x1], [2, 8, 1920, 1080, 1, 3, 0, 0x25]),
        ([0, 3, 45, 1920, 1080, 6, 3, 0x2, 0x2, 0], [3, 8, 1920, 1080, 6, 3, 0, 0x24]),
        ([0, 3, 45, 1920, 1080, 6, 3, 0x2, 0x2, 0x1], [3, 8, 1920, 1080, 6, 3, 0, 0x25]),
        ([0, 3, 20, 1920, 1080, 1, 3, 0, 0x4, 0], [2, 28, 1920, 1080, 1, 3, 0, 0x24]),
        ([0, 3, 20, 1920, 1080, 1, 3, 0, 0x4, 0x1], [2, 28, 1920, 1080, 1, 3, 0, 0x25]),
        ([0, 3, 20, 1920, 1080, 6, 3, 0, 0x2, 0], [3, 28, 1920, 1080, 6, 3, 0, 0x24]),
        ([0, 3, 20, 1920, 1080, 6, 3, 0, 0x2, 0x1], [3, 28, 1920, 1080, 6, 3, 0, 0x25]),
        ([0, 3, 20, 1920, 1080, 1, 3, 0x4, 0x4, 0], [2, 28, 1920, 1080, 1, 3, 0, 0x26]),
        ([0, 3, 20, 1920, 1080, 1, 3, 0x4, 0x4, 0x1], [2, 28, 1920, 1080, 1, 3, 0, 0x27]),
        ([0, 3, 20, 1920, 1080, 6, 3, 0x4, 0x2, 0], [3, 28, 1920, 1080, 6, 3, 0, 0x26]),
        ([0, 3, 20, 1920, 1080, 6, 3, 0x4, 0x2, 0x1], [3, 28, 1920, 1080, 6, 3, 0, 0x27]),
        ([0, 3, 20, 1920, 1080, 1, 3, 0x5, 0x4, 0], [2, 28, 1920, 1080, 1, 3, 0, 0x26]),
        ([0, 3, 20, 1920, 1080, 1, 3, 0x5, 0x4, 0x1], [2, 28, 1920, 1080, 1, 3, 0, 0x27]),
        ([0, 3, 20, 1920, 1080, 6, 3, 0x5, 0x2, 0], [3, 28, 1920, 1080, 6, 3, 0, 0x26]),
        ([0, 3, 20, 1920, 1080, 6, 3, 0x5, 0x2, 0x1], [3, 28, 1920, 1080, 6, 3, 0, 0x27]),
        ([0, 3, 20, 1920, 1080, 1, 3, 0x2, 0x4, 0], [2, 28, 1920, 1080, 1, 3, 0, 0x24]),
        ([0, 3, 20, 1920, 1080, 1, 3, 0x2, 0x4, 0x1], [2, 28, 1920, 1080, 1, 3, 0, 0x25]),
        ([0, 3, 20, 1920, 1080, 6, 3, 0x2, 0x2, 0], [3, 28, 1920, 1080, 6, 3, 0, 0x24]),
        ([0, 3, 20, 1920, 1080, 6, 3, 0x2, 0x2, 0x1], [3, 28, 1920, 1080, 6, 3, 0, 0x25]),
        ([0, 3, 41, 1920, 1080, 1, 3, 0, 0x4, 0], [2, 28, 1920, 1080, 1, 3, 0, 0]),
        ([0, 3, 41, 1920, 1080, 1, 3, 0, 0x4, 0x1], [2, 28, 1920, 1080, 1, 3, 0, 0x1]),
        ([0, 3, 41, 1920, 1080, 6, 3, 0, 0x2, 0], [3, 28, 1920, 1080, 6, 3, 0, 0]),
        ([0, 3, 41, 1920, 1080, 6, 3, 0, 0x2, 0x1], [3, 28, 1920, 1080, 6, 3, 0, 0x1]),
        ([0, 3, 41, 1920, 1080, 1, 3, 0x4, 0x4, 0], [2, 28, 1920, 1080, 1, 3, 0, 0x2]),
        ([0, 3, 41, 1920, 1080, 1, 3, 0x4, 0x4, 0x1], [2, 28, 1920, 1080, 1, 3, 0, 0x3]),
        ([0, 3, 41, 1920, 1080, 6, 3, 0x4, 0x2, 0], [3, 28, 1920, 1080, 6, 3, 0, 0x2]),
        ([0, 3, 41, 1920, 1080, 6, 3, 0x4, 0x2, 0x1], [3, 28, 1920, 1080, 6, 3, 0, 0x3]),
        ([0, 3, 41, 1920, 1080, 1, 3, 0x5, 0x4, 0], [2, 28, 1920, 1080, 1, 3, 0, 0x2]),
        ([0, 3, 41, 1920, 1080, 1, 3, 0x5, 0x4, 0x1], [2, 28, 1920, 1080, 1, 3, 0, 0x3]),
        ([0, 3, 41, 1920, 1080, 6, 3, 0x5, 0x2, 0], [3, 28, 1920, 1080, 6, 3, 0, 0x2]),
        ([0, 3, 41, 1920, 1080, 6, 3, 0x5, 0x2, 0x1], [3, 28, 1920, 1080, 6, 3, 0, 0x3]),
        ([0, 3, 41, 1920, 1080, 1, 3, 0x2, 0x4, 0], [2, 28, 1920, 1080, 1, 3, 0, 0]),
        ([0, 3, 41, 1920, 1080, 1, 3, 0x2, 0x4, 0x1], [2, 28, 1920, 1080, 1, 3, 0, 0x1]),
        ([0, 3, 41, 1920, 1080, 6, 3, 0x2, 0x2, 0], [3, 28, 1920, 1080, 6, 3, 0, 0]),
        ([0, 3, 41, 1920, 1080, 6, 3, 0x2, 0x2, 0x1], [3, 28, 1920, 1080, 6, 3, 0, 0x1]),
        ([0, 3, 61, 1920, 1080, 1, 3, 0, 0x4, 0], [2, 25, 1920, 1080, 1, 3, 0, 0]),
        ([0, 3, 61, 1920, 1080, 1, 3, 0, 0x4, 0x1], [2, 25, 1920, 1080, 1, 3, 0, 0x1]),
        ([0, 3, 61, 1920, 1080, 6, 3, 0, 0x2, 0], [3, 25, 1920, 1080, 6, 3, 0, 0]),
        ([0, 3, 61, 1920, 1080, 6, 3, 0, 0x2, 0x1], [3, 25, 1920, 1080, 6, 3, 0, 0x1]),
        ([0, 3, 61, 1920, 1080, 1, 3, 0x4, 0x4, 0], [2, 25, 1920, 1080, 1, 3, 0, 0x2]),
        ([0, 3, 61, 1920, 1080, 1, 3, 0x4, 0x4, 0x1], [2, 25, 1920, 1080, 1, 3, 0, 0x3]),
        ([0, 3, 61, 1920, 1080, 6, 3, 0x4, 0x2, 0], [3, 25, 1920, 1080, 6, 3, 0, 0x2]),
        ([0, 3, 61, 1920, 1080, 6, 3, 0x4, 0x2, 0x1], [3, 25, 1920, 1080, 6, 3, 0, 0x3]),
        ([0, 3, 61, 1920, 1080, 1, 3, 0x5, 0x4, 0], [2, 25, 1920, 1080, 1, 3, 0, 0x2]),
        ([0, 3, 61, 1920, 1080, 1, 3, 0x5, 0x4, 0x1], [2, 25, 1920, 1080, 1, 3, 0, 0x3]),
        ([0, 3, 61, 1920, 1080, 6, 3, 0x5, 0x2, 0], [3, 25, 1920, 1080, 6, 3, 0, 0x2]),
        ([0, 3, 61, 1920, 1080, 6, 3, 0x5, 0x2, 0x1], [3, 25, 1920, 1080, 6, 3, 0, 0x3]),
        ([0, 3, 61, 1920, 1080, 1, 3, 0x2, 0x4, 0], [2, 25, 1920, 1080, 1, 3, 0, 0]),
        ([0, 3, 61, 1920, 1080, 1, 3, 0x2, 0x4, 0x1], [2, 25, 1920, 1080, 1, 3, 0, 0x1]),
        ([0, 3, 61, 1920, 1080, 6, 3, 0x2, 0x2, 0], [3, 25, 1920, 1080, 6, 3, 0, 0]),
        ([0, 3, 61, 1920, 1080, 6, 3, 0x2, 0x2, 0x1], [3, 25, 1920, 1080, 6, 3, 0, 0x1]),
        ([0, 3, 34, 1920, 1080, 1, 3, 0, 0x4, 0], [2, 18, 1920, 1080, 1, 3, 0, 0]),
        ([0, 3, 34, 1920, 1080, 1, 3, 0, 0x4, 0x1], [2, 18, 1920, 1080, 1, 3, 0, 0x1]),
        ([0, 3, 34, 1920, 1080, 6, 3, 0, 0x2, 0], [3, 18, 1920, 1080, 6, 3, 0, 0]),
        ([0, 3, 34, 1920, 1080, 6, 3, 0, 0x2, 0x1], [3, 18, 1920, 1080, 6, 3, 0, 0x1]),
        ([0, 3, 34, 1920, 1080, 1, 3, 0x4, 0x4, 0], [2, 18, 1920, 1080, 1, 3, 0, 0x2]),
        ([0, 3, 34, 1920, 1080, 1, 3, 0x4, 0x4, 0x1], [2, 18, 1920, 1080, 1, 3, 0, 0x3]),
        ([0, 3, 34, 1920, 1080, 6, 3, 0x4, 0x2, 0], [3, 18, 1920, 1080, 6, 3, 0, 0x2]),
        ([0, 3, 34, 1920, 1080, 6, 3, 0x4, 0x2, 0x1], [3, 18, 1920, 1080, 6, 3, 0, 0x3]),
        ([0, 3, 34, 1920, 1080, 1, 3, 0x5, 0x4, 0], [2, 18, 1920, 1080, 1, 3, 0, 0x2]),
        ([0, 3, 34, 1920, 1080, 1, 3, 0x5, 0x4, 0x1], [2, 18, 1920, 1080, 1, 3, 0, 0x3]),
        ([0, 3, 34, 1920, 1080, 6, 3, 0x5, 0x2, 0], [3, 18, 1920, 1080, 6, 3, 0, 0x2]),
        ([0, 3, 34, 1920, 1080, 6, 3, 0x5, 0x2, 0x1], [3, 18, 1920, 1080, 6, 3, 0, 0x3]),
        ([0, 3, 34, 1920, 1080, 1, 3, 0x2, 0x4, 0], [2, 18, 1920, 1080, 1, 3, 0, 0]),
        ([0, 3, 34, 1920, 1080, 1, 3, 0x2, 0x4, 0x1], [2, 18, 1920, 1080, 1, 3, 0, 0x1]),
        ([0, 3, 34, 1920, 1080, 6, 3, 0x2, 0x2, 0], [3, 18, 1920, 1080, 6, 3, 0, 0]),
        ([0, 3, 34, 1920, 1080, 6, 3, 0x2, 0x2, 0x1], [3, 18, 1920, 1080, 6, 3, 0, 0x1]),
        ([0, 3, 39, 1920, 1080, 1, 3, 0, 0x4, 0], [2, 37, 1920, 1080, 1, 3, 0, 0]),
        ([0, 3, 39, 1920, 1080, 1, 3, 0, 0x4, 0x1], [2, 37, 1920, 1080, 1, 3, 0, 0x1]),
        ([0, 3, 39, 1920, 1080, 6, 3, 0, 0x2, 0], [3, 37, 1920, 1080, 6, 3, 0, 0]),
        ([0, 3, 39, 1920, 1080, 6, 3, 0, 0x2, 0x1], [3, 37, 1920, 1080, 6, 3, 0, 0x1]),
        ([0, 3, 39, 1920, 1080, 1, 3, 0x4, 0x4, 0], [2, 37, 1920, 1080, 1, 3, 0, 0x2]),
        ([0, 3, 39, 1920, 1080, 1, 3, 0x4, 0x4, 0x1], [2, 37, 1920, 1080, 1, 3, 0, 0x3]),
        ([0, 3, 39, 1920, 1080, 6, 3, 0x4, 0x2, 0], [3, 37, 1920, 1080, 6, 3, 0, 0x2]),
        ([0, 3, 39, 1920, 1080, 6, 3, 0x4, 0x2, 0x1], [3, 37, 1920, 1080, 6, 3, 0, 0x3]),
        ([0, 3, 39, 1920, 1080, 1, 3, 0x5, 0x4, 0], [2, 37, 1920, 1080, 1, 3, 0, 0x2]),
        ([0, 3, 39, 1920, 1080, 1, 3, 0x5, 0x4, 0x1], [2, 37, 1920, 1080, 1, 3, 0, 0x3]),
        ([0, 3, 39, 1920, 1080, 6, 3, 0x5, 0x2, 0], [3, 37, 1920, 1080, 6, 3, 0, 0x2]),
        ([0, 3, 39, 1920, 1080, 6, 3, 0x5, 0x2, 0x1], [3, 37, 1920, 1080, 6, 3, 0, 0x3]),
        ([0, 3, 39, 1920, 1080, 1, 3, 0x2, 0x4, 0], [2, 37, 1920, 1080, 1, 3, 0, 0]),
        ([0, 3, 39, 1920, 1080, 1, 3, 0x2, 0x4, 0x1], [2, 37, 1920, 1080, 1, 3, 0, 0x1]),
        ([0, 3, 39, 1920, 1080, 6, 3, 0x2, 0x2, 0], [3, 37, 1920, 1080, 6, 3, 0, 0]),
        ([0, 3, 39, 1920, 1080, 6, 3, 0x2, 0x2, 0x1], [3, 37, 1920, 1080, 6, 3, 0, 0x1]),
        ([0, 4, 0, 1920, 1080, 1, 3, 0, 0x4, 0], [4, 0, 1920, 1080, 1, 3, 0, 0]),
        ([0, 4, 0, 1920, 1080, 1, 3, 0, 0x4, 0x1], [4, 0, 1920, 1080, 1, 3, 0, 0x1]),
        ([0, 4, 0, 1920, 1080, 6, 3, 0, 0x2, 0], [4, 0, 1920, 1080, 6, 3, 0, 0]),
        ([0, 4, 0, 1920, 1080, 6, 3, 0, 0x2, 0x1], [4, 0, 1920, 1080, 6, 3, 0, 0x1]),
        ([0, 4, 0, 1920, 1080, 1, 3, 0x4, 0x4, 0], [4, 0, 1920, 1080, 1, 3, 0, 0x2]),
        ([0, 4, 0, 1920, 1080, 1, 3, 0x4, 0x4, 0x1], [4, 0, 1920, 1080, 1, 3, 0, 0x3]),
        ([0, 4, 0, 1920, 1080, 6, 3, 0x4, 0x2, 0], [4, 0, 1920, 1080, 6, 3, 0, 0x2]),
        ([0, 4, 0, 1920, 1080, 6, 3, 0x4, 0x2, 0x1], [4, 0, 1920, 1080, 6, 3, 0, 0x3]),
        ([0, 4, 0, 1920, 1080, 1, 3, 0x5, 0x4, 0], [4, 0, 1920, 1080, 1, 3, 0, 0x2]),
        ([0, 4, 0, 1920, 1080, 1, 3, 0x5, 0x4, 0x1], [4, 0, 1920, 1080, 1, 3, 0, 0x3]),
        ([0, 4, 0, 1920, 1080, 6, 3, 0x5, 0x2, 0], [4, 0, 1920, 1080, 6, 3, 0, 0x2]),
        ([0, 4, 0, 1920, 1080, 6, 3, 0x5, 0x2, 0x1], [4, 0, 1920, 1080, 6, 3, 0, 0x3]),
        ([0, 4, 0, 1920, 1080, 1, 3, 0x2, 0x4, 0], [4, 0, 1920, 1080, 1, 3, 0, 0]),
        ([0, 4, 0, 1920, 1080, 1, 3, 0x2, 0x4, 0x1], [4, 0, 1920, 1080, 1, 3, 0, 0x1]),
        ([0, 4, 0, 1920, 1080, 6, 3, 0x2, 0x2, 0], [4, 0, 1920, 1080, 6, 3, 0, 0]),
        ([0, 4, 0, 1920, 1080, 6, 3, 0x2, 0x2, 0x1], [4, 0, 1920, 1080, 6, 3, 0, 0x1]),
        ([0, 4, 10, 1920, 1080, 1, 3, 0, 0x4, 0], [4, 4, 1920, 1080, 1, 3, 0, 0]),
        ([0, 4, 10, 1920, 1080, 1, 3, 0, 0x4, 0x1], [4, 4, 1920, 1080, 1, 3, 0, 0x1]),
        ([0, 4, 10, 1920, 1080, 6, 3, 0, 0x2, 0], [4, 4, 1920, 1080, 6, 3, 0, 0]),
        ([0, 4, 10, 1920, 1080, 6, 3, 0, 0x2, 0x1], [4, 4, 1920, 1080, 6, 3, 0, 0x1]),
        ([0, 4, 10, 1920, 1080, 1, 3, 0x4, 0x4, 0], [4, 4, 1920, 1080, 1, 3, 0, 0x2]),
        ([0, 4, 10, 1920, 1080, 1, 3, 0x4, 0x4, 0x1], [4, 4, 1920, 1080, 1, 3, 0, 0x3]),
        ([0, 4, 10, 1920, 1080, 6, 3, 0x4, 0x2, 0], [4, 4, 1920, 1080, 6, 3, 0, 0x2]),
        ([0, 4, 10, 1920, 1080, 6, 3, 0x4, 0x2, 0x1], [4, 4, 1920, 1080, 6, 3, 0, 0x3]),
        ([0, 4, 10, 1920, 1080, 1, 3, 0x5, 0x4, 0], [4, 4, 1920, 1080, 1, 3, 0, 0x2]),
        ([0, 4, 10, 1920, 1080, 1, 3, 0x5, 0x4, 0x1], [4, 4, 1920, 1080, 1, 3, 0, 0x3]),
        ([0, 4, 10, 1920, 1080, 6, 3, 0x5, 0x2, 0], [4, 4, 1920, 1080, 6, 3, 0, 0x2]),
        ([0, 4, 10, 1920, 1080, 6, 3, 0x5, 0x2, 0x1], [4, 4, 1920, 1080, 6, 3, 0, 0x3]),
        ([0, 4, 10, 1920, 1080, 1, 3, 0x2, 0x4, 0], [4, 4, 1920, 1080, 1, 3, 0, 0]),
        ([0, 4, 10, 1920, 1080, 1, 3, 0x2, 0x4, 0x1], [4, 4, 1920, 1080, 1, 3, 0, 0x1]),
        ([0, 4, 10, 1920, 1080, 6, 3, 0x2, 0x2, 0], [4, 4, 1920, 1080, 6, 3, 0, 0]),
        ([0, 4, 10, 1920, 1080, 6, 3, 0x2, 0x2, 0x1], [4, 4, 1920, 1080, 6, 3, 0, 0x1]),
        ([0, 4, 40, 1920, 1080, 1, 3, 0, 0x4, 0], [4, 28, 1920, 1080, 1, 3, 0, 0x4]),
        ([0, 4, 40, 1920, 1080, 1, 3, 0, 0x4, 0x1], [4, 28, 1920, 1080, 1, 3, 0, 0x5]),
        ([0, 4, 40, 1920, 1080, 6, 3, 0, 0x2, 0], [4, 28, 1920, 1080, 6, 3, 0, 0x4]),
        ([0, 4, 40, 1920, 1080, 6, 3, 0, 0x2, 0x1], [4, 28, 1920, 1080, 6, 3, 0, 0x5]),
        ([0, 4, 40, 1920, 1080, 1, 3, 0x4, 0x4, 0], [4, 28, 1920, 1080, 1, 3, 0, 0x6]),
        ([0, 4, 40, 1920, 1080, 1, 3, 0x4, 0x4, 0x1], [4, 28, 1920, 1080, 1, 3, 0, 0x7]),
        ([0, 4, 40, 1920, 1080, 6, 3, 0x4, 0x2, 0], [4, 28, 1920, 1080, 6, 3, 0, 0x6]),
        ([0, 4, 40, 1920, 1080, 6, 3, 0x4, 0x2, 0x1], [4, 28, 1920, 1080, 6, 3, 0, 0x7]),
        ([0, 4, 40, 1920, 1080, 1, 3, 0x5, 0x4, 0], [4, 28, 1920, 1080, 1, 3, 0, 0x6]),
        ([0, 4, 40, 1920, 1080, 1, 3, 0x5, 0x4, 0x1], [4, 28, 1920, 1080, 1, 3, 0, 0x7]),
        ([0, 4, 40, 1920, 1080, 6, 3, 0x5, 0x2, 0], [4, 28, 1920, 1080, 6, 3, 0, 0x6]),
        ([0, 4, 40, 1920, 1080, 6, 3, 0x5, 0x2, 0x1], [4, 28, 1920, 1080, 6, 3, 0, 0x7]),
        ([0, 4, 40, 1920, 1080, 1, 3, 0x2, 0x4, 0], [4, 28, 1920, 1080, 1, 3, 0, 0x4]),
        ([0, 4, 40, 1920, 1080, 1, 3, 0x2, 0x4, 0x1], [4, 28, 1920, 1080, 1, 3, 0, 0x5]),
        ([0, 4, 40, 1920, 1080, 6, 3, 0x2, 0x2, 0], [4, 28, 1920, 1080, 6, 3, 0, 0x4]),
        ([0, 4, 40, 1920, 1080, 6, 3, 0x2, 0x2, 0x1], [4, 28, 1920, 1080, 6, 3, 0, 0x5]),
        ([0, 4, 55, 1920, 1080, 1, 3, 0, 0x4, 0], [4, 23, 1920, 1080, 1, 3, 0, 0x4]),
        ([0, 4, 55, 1920, 1080, 1, 3, 0, 0x4, 0x1], [4, 23, 1920, 1080, 1, 3, 0, 0x5]),
        ([0, 4, 55, 1920, 1080, 6, 3, 0, 0x2, 0], [4, 23, 1920, 1080, 6, 3, 0, 0x4]),
        ([0, 4, 55, 1920, 1080, 6, 3, 0, 0x2, 0x1], [4, 23, 1920, 1080, 6, 3, 0, 0x5]),
        ([0, 4, 55, 1920, 1080, 1, 3, 0x4, 0x4, 0], [4, 23, 1920, 1080, 1, 3, 0, 0x6]),
        ([0, 4, 55, 1920, 1080, 1, 3, 0x4, 0x4, 0x1], [4, 23, 1920, 1080, 1, 3, 0, 0x7]),
        ([0, 4, 55, 1920, 1080, 6, 3, 0x4, 0x2, 0], [4, 23, 1920, 1080, 6, 3, 0, 0x6]),
        ([0, 4, 55, 1920, 1080, 6, 3, 0x4, 0x2, 0x1], [4, 23, 1920, 1080, 6, 3, 0, 0x7]),
        ([0, 4, 55, 1920, 1080, 1, 3, 0x5, 0x4, 0], [4, 23, 1920, 1080, 1, 3, 0, 0x6]),
        ([0, 4, 55, 1920, 1080, 1, 3, 0x5, 0x4, 0x1], [4, 23, 1920, 1080, 1, 3, 0, 0x7]),
        ([0, 4, 55, 1920, 1080, 6, 3, 0x5, 0x2, 0], [4, 23, 1920, 1080, 6, 3, 0, 0x6]),
        ([0, 4, 55, 1920, 1080, 6, 3, 0x5, 0x2, 0x1], [4, 23, 1920, 1080, 6, 3, 0, 0x7]),
        ([0, 4, 55, 1920, 1080, 1, 3, 0x2, 0x4, 0], [4, 23, 1920, 1080, 1, 3, 0, 0x4]),
        ([0, 4, 55, 1920, 1080, 1, 3, 0x2, 0x4, 0x1], [4, 23, 1920, 1080, 1, 3, 0, 0x5]),
        ([0, 4, 55, 1920, 1080, 6, 3, 0x2, 0x2, 0], [4, 23, 1920, 1080, 6, 3, 0, 0x4]),
        ([0, 4, 55, 1920, 1080, 6, 3, 0x2, 0x2, 0x1], [4, 23, 1920, 1080, 6, 3, 0, 0x5]),
        ([0, 4, 45, 1920, 1080, 1, 3, 0, 0x4, 0], [4, 8, 1920, 1080, 1, 3, 0, 0x24]),
        ([0, 4, 45, 1920, 1080, 1, 3, 0, 0x4, 0x1], [4, 8, 1920, 1080, 1, 3, 0, 0x25]),
        ([0, 4, 45, 1920, 1080, 6, 3, 0, 0x2, 0], [4, 8, 1920, 1080, 6, 3, 0, 0x24]),
        ([0, 4, 45, 1920, 1080, 6, 3, 0, 0x2, 0x1], [4, 8, 1920, 1080, 6, 3, 0, 0x25]),
        ([0, 4, 45, 1920, 1080, 1, 3, 0x4, 0x4, 0], [4, 8, 1920, 1080, 1, 3, 0, 0x26]),
        ([0, 4, 45, 1920, 1080, 1, 3, 0x4, 0x4, 0x1], [4, 8, 1920, 1080, 1, 3, 0, 0x27]),
        ([0, 4, 45, 1920, 1080, 6, 3, 0x4, 0x2, 0], [4, 8, 1920, 1080, 6, 3, 0, 0x26]),
        ([0, 4, 45, 1920, 1080, 6, 3, 0x4, 0x2, 0x1], [4, 8, 1920, 1080, 6, 3, 0, 0x27]),
        ([0, 4, 45, 1920, 1080, 1, 3, 0x5, 0x4, 0], [4, 8, 1920, 1080, 1, 3, 0, 0x26]),
        ([0, 4, 45, 1920, 1080, 1, 3, 0x5, 0x4, 0x1], [4, 8, 1920, 1080, 1, 3, 0, 0x27]),
        ([0, 4, 45, 1920, 1080, 6, 3, 0x5, 0x2, 0], [4, 8, 1920, 1080, 6, 3, 0, 0x26]),
        ([0, 4, 45, 1920, 1080, 6, 3, 0x5, 0x2, 0x1], [4, 8, 1920, 1080, 6, 3, 0, 0x27]),
        ([0, 4, 45, 1920, 1080, 1, 3, 0x2, 0x4, 0], [4, 8, 1920, 1080, 1, 3, 0, 0x24]),
        ([0, 4, 45, 1920, 1080, 1, 3, 0x2, 0x4, 0x1], [4, 8, 1920, 1080, 1, 3, 0, 0x25]),
        ([0, 4, 45, 1920, 1080, 6, 3, 0x2, 0x2, 0], [4, 8, 1920, 1080, 6, 3, 0, 0x24]),
        ([0, 4, 45, 1920, 1080, 6, 3, 0x2, 0x2, 0x1], [4, 8, 1920, 1080, 6, 3, 0, 0x25]),
        ([0, 4, 20, 1920, 1080, 1, 3, 0, 0x4, 0], [4, 28, 1920, 1080, 1, 3, 0, 0x24]),
        ([0, 4, 20, 1920, 1080, 1, 3, 0, 0x4, 0x1], [4, 28, 1920, 1080, 1, 3, 0, 0x25]),
        ([0, 4, 20, 1920, 1080, 6, 3, 0, 0x2, 0], [4, 28, 1920, 1080, 6, 3, 0, 0x24]),
        ([0, 4, 20, 1920, 1080, 6, 3, 0, 0x2, 0x1], [4, 28, 1920, 1080, 6, 3, 0, 0x25]),
        ([0, 4, 20, 1920, 1080, 1, 3, 0x4, 0x4, 0], [4, 28, 1920, 1080, 1, 3, 0, 0x26]),
        ([0, 4, 20, 1920, 1080, 1, 3, 0x4, 0x4, 0x1], [4, 28, 1920, 1080, 1, 3, 0, 0x27]),
        ([0, 4, 20, 1920, 1080, 6, 3, 0x4, 0x2, 0], [4, 28, 1920, 1080, 6, 3, 0, 0x26]),
        ([0, 4, 20, 1920, 1080, 6, 3, 0x4, 0x2, 0x1], [4, 28, 1920, 1080, 6, 3, 0, 0x27]),
        ([0, 4, 20, 1920, 1080, 1, 3, 0x5, 0x4, 0], [4, 28, 1920, 1080, 1, 3, 0, 0x26]),
        ([0, 4, 20, 1920, 1080, 1, 3, 0x5, 0x4, 0x1], [4, 28, 1920, 1080, 1, 3, 0, 0x27]),
        ([0, 4, 20, 1920, 1080, 6, 3, 0x5, 0x2, 0], [4, 28, 1920, 1080, 6, 3, 0, 0x26]),
        ([0, 4, 20, 1920, 1080, 6, 3, 0x5, 0x2, 0x1], [4, 28, 1920, 1080, 6, 3, 0, 0x27]),
        ([0, 4, 20, 1920, 1080, 1, 3, 0x2, 0x4, 0], [4, 28, 1920, 1080, 1, 3, 0, 0x24]),
        ([0, 4, 20, 1920, 1080, 1, 3, 0x2, 0x4, 0x1], [4, 28, 1920, 1080, 1, 3, 0, 0x25]),
        ([0, 4, 20, 1920, 1080, 6, 3, 0x2, 0x2, 0], [4, 28, 1920, 1080, 6, 3, 0, 0x24]),
        ([0, 4, 20, 1920, 1080, 6, 3, 0x2, 0x2, 0x1], [4, 28, 1920, 1080, 6, 3, 0, 0x25]),
        ([0, 4, 41, 1920, 1080, 1, 3, 0, 0x4, 0], [4, 28, 1920, 1080, 1, 3, 0, 0]),
        ([0, 4, 41, 1920, 1080, 1, 3, 0, 0x4, 0x1], [4, 28, 1920, 1080, 1, 3, 0, 0x1]),
        ([0, 4, 41, 1920, 1080, 6, 3, 0, 0x2, 0], [4, 28, 1920, 1080, 6, 3, 0, 0]),
        ([0, 4, 41, 1920, 1080, 6, 3, 0, 0x2, 0x1], [4, 28, 1920, 1080, 6, 3, 0, 0x1]),
        ([0, 4, 41, 1920, 1080, 1, 3, 0x4, 0x4, 0], [4, 28, 1920, 1080, 1, 3, 0, 0x2]),
        ([0, 4, 41, 1920, 1080, 1, 3, 0x4, 0x4, 0x1], [4, 28, 1920, 1080, 1, 3, 0, 0x3]),
        ([0, 4, 41, 1920, 1080, 6, 3, 0x4, 0x2, 0], [4, 28, 1920, 1080, 6, 3, 0, 0x2]),
        ([0, 4, 41, 1920, 1080, 6, 3, 0x4, 0x2, 0x1], [4, 28, 1920, 1080, 6, 3, 0, 0x3]),
        ([0, 4, 41, 1920, 1080, 1, 3, 0x5, 0x4, 0], [4, 28, 1920, 1080, 1, 3, 0, 0x2]),
        ([0, 4, 41, 1920, 1080, 1, 3, 0x5, 0x4, 0x1], [4, 28, 1920, 1080, 1, 3, 0, 0x3]),
        ([0, 4, 41, 1920, 1080, 6, 3, 0x5, 0x2, 0], [4, 28, 1920, 1080, 6, 3, 0, 0x2]),
        ([0, 4, 41, 1920, 1080, 6, 3, 0x5, 0x2, 0x1], [4, 28, 1920, 1080, 6, 3, 0, 0x3]),
        ([0, 4, 41, 1920, 1080, 1, 3, 0x2, 0x4, 0], [4, 28, 1920, 1080, 1, 3, 0, 0]),
        ([0, 4, 41, 1920, 1080, 1, 3, 0x2, 0x4, 0x1], [4, 28, 1920, 1080, 1, 3, 0, 0x1]),
        ([0, 4, 41, 1920, 1080, 6, 3, 0x2, 0x2, 0], [4, 28, 1920, 1080, 6, 3, 0, 0]),
        ([0, 4, 41, 1920, 1080, 6, 3, 0x2, 0x2, 0x1], [4, 28, 1920, 1080, 6, 3, 0, 0x1]),
        ([0, 4, 61, 1920, 1080, 1, 3, 0, 0x4, 0], [4, 25, 1920, 1080, 1, 3, 0, 0]),
        ([0, 4, 61, 1920, 1080, 1, 3, 0, 0x4, 0x1], [4, 25, 1920, 1080, 1, 3, 0, 0x1]),
        ([0, 4, 61, 1920, 1080, 6, 3, 0, 0x2, 0], [4, 25, 1920, 1080, 6, 3, 0, 0]),
        ([0, 4, 61, 1920, 1080, 6, 3, 0, 0x2, 0x1], [4, 25, 1920, 1080, 6, 3, 0, 0x1]),
        ([0, 4, 61, 1920, 1080, 1, 3, 0x4, 0x4, 0], [4, 25, 1920, 1080, 1, 3, 0, 0x2]),
        ([0, 4, 61, 1920, 1080, 1, 3, 0x4, 0x4, 0x1], [4, 25, 1920, 1080, 1, 3, 0, 0x3]),
        ([0, 4, 61, 1920, 1080, 6, 3, 0x4, 0x2, 0], [4, 25, 1920, 1080, 6, 3, 0, 0x2]),
        ([0, 4, 61, 1920, 1080, 6, 3, 0x4, 0x2, 0x1], [4, 25, 1920, 1080, 6, 3, 0, 0x3]),
        ([0, 4, 61, 1920, 1080, 1, 3, 0x5, 0x4, 0], [4, 25, 1920, 1080, 1, 3, 0, 0x2]),
        ([0, 4, 61, 1920, 1080, 1, 3, 0x5, 0x4, 0x1], [4, 25, 1920, 1080, 1, 3, 0, 0x3]),
        ([0, 4, 61, 1920, 1080, 6, 3, 0x5, 0x2, 0], [4, 25, 1920, 1080, 6, 3, 0, 0x2]),
        ([0, 4, 61, 1920, 1080, 6, 3, 0x5, 0x2, 0x1], [4, 25, 1920, 1080, 6, 3, 0, 0x3]),
        ([0, 4, 61, 1920, 1080, 1, 3, 0x2, 0x4, 0], [4, 25, 1920, 1080, 1, 3, 0, 0]),
        ([0, 4, 61, 1920, 1080, 1, 3, 0x2, 0x4, 0x1], [4, 25, 1920, 1080, 1, 3, 0, 0x1]),
        ([0, 4, 61, 1920, 1080, 6, 3, 0x2, 0x2, 0], [4, 25, 1920, 1080, 6, 3, 0, 0]),
        ([0, 4, 61, 1920, 1080, 6, 3, 0x2, 0x2, 0x1], [4, 25, 1920, 1080, 6, 3, 0, 0x1]),
        ([0, 4, 34, 1920, 1080, 1, 3, 0, 0x4, 0], [4, 18, 1920, 1080, 1, 3, 0, 0]),
        ([0, 4, 34, 1920, 1080, 1, 3, 0, 0x4, 0x1], [4, 18, 1920, 1080, 1, 3, 0, 0x1]),
        ([0, 4, 34, 1920, 1080, 6, 3, 0, 0x2, 0], [4, 18, 1920, 1080, 6, 3, 0, 0]),
        ([0, 4, 34, 1920, 1080, 6, 3, 0, 0x2, 0x1], [4, 18, 1920, 1080, 6, 3, 0, 0x1]),
        ([0, 4, 34, 1920, 1080, 1, 3, 0x4, 0x4, 0], [4, 18, 1920, 1080, 1, 3, 0, 0x2]),
        ([0, 4, 34, 1920, 1080, 1, 3, 0x4, 0x4, 0x1], [4, 18, 1920, 1080, 1, 3, 0, 0x3]),
        ([0, 4, 34, 1920, 1080, 6, 3, 0x4, 0x2, 0], [4, 18, 1920, 1080, 6, 3, 0, 0x2]),
        ([0, 4, 34, 1920, 1080, 6, 3, 0x4, 0x2, 0x1], [4, 18, 1920, 1080, 6, 3, 0, 0x3]),
        ([0, 4, 34, 1920, 1080, 1, 3, 0x5, 0x4, 0], [4, 18, 1920, 1080, 1, 3, 0, 0x2]),
        ([0, 4, 34, 1920, 1080, 1, 3, 0x5, 0x4, 0x1], [4, 18, 1920, 1080, 1, 3, 0, 0x3]),
        ([0, 4, 34, 1920, 1080, 6, 3, 0x5, 0x2, 0], [4, 18, 1920, 1080, 6, 3, 0, 0x2]),
        ([0, 4, 34, 1920, 1080, 6, 3, 0x5, 0x2, 0x1], [4, 18, 1920, 1080, 6, 3, 0, 0x3]),
        ([0, 4, 34, 1920, 1080, 1, 3, 0x2, 0x4, 0], [4, 18, 1920, 1080, 1, 3, 0, 0]),
        ([0, 4, 34, 1920, 1080, 1, 3, 0x2, 0x4, 0x1], [4, 18, 1920, 1080, 1, 3, 0, 0x1]),
        ([0, 4, 34, 1920, 1080, 6, 3, 0x2, 0x2, 0], [4, 18, 1920, 1080, 6, 3, 0, 0]),
        ([0, 4, 34, 1920, 1080, 6, 3, 0x2, 0x2, 0x1], [4, 18, 1920, 1080, 6, 3, 0, 0x1]),
        ([0, 4, 39, 1920, 1080, 1, 3, 0, 0x4, 0], [4, 37, 1920, 1080, 1, 3, 0, 0]),
        ([0, 4, 39, 1920, 1080, 1, 3, 0, 0x4, 0x1], [4, 37, 1920, 1080, 1, 3, 0, 0x1]),
        ([0, 4, 39, 1920, 1080, 6, 3, 0, 0x2, 0], [4, 37, 1920, 1080, 6, 3, 0, 0]),
        ([0, 4, 39, 1920, 1080, 6, 3, 0, 0x2, 0x1], [4, 37, 1920, 1080, 6, 3, 0, 0x1]),
        ([0, 4, 39, 1920, 1080, 1, 3, 0x4, 0x4, 0], [4, 37, 1920, 1080, 1, 3, 0, 0x2]),
        ([0, 4, 39, 1920, 1080, 1, 3, 0x4, 0x4, 0x1], [4, 37, 1920, 1080, 1, 3, 0, 0x3]),
        ([0, 4, 39, 1920, 1080, 6, 3, 0x4, 0x2, 0], [4, 37, 1920, 1080, 6, 3, 0, 0x2]),
        ([0, 4, 39, 1920, 1080, 6, 3, 0x4, 0x2, 0x1], [4, 37, 1920, 1080, 6, 3, 0, 0x3]),
        ([0, 4, 39, 1920, 1080, 1, 3, 0x5, 0x4, 0], [4, 37, 1920, 1080, 1, 3, 0, 0x2]),
        ([0, 4, 39, 1920, 1080, 1, 3, 0x5, 0x4, 0x1], [4, 37, 1920, 1080, 1, 3, 0, 0x3]),
        ([0, 4, 39, 1920, 1080, 6, 3, 0x5, 0x2, 0], [4, 37, 1920, 1080, 6, 3, 0, 0x2]),
        ([0, 4, 39, 1920, 1080, 6, 3, 0x5, 0x2, 0x1], [4, 37, 1920, 1080, 6, 3, 0, 0x3]),
        ([0, 4, 39, 1920, 1080, 1, 3, 0x2, 0x4, 0], [4, 37, 1920, 1080, 1, 3, 0, 0]),
        ([0, 4, 39, 1920, 1080, 1, 3, 0x2, 0x4, 0x1], [4, 37, 1920, 1080, 1, 3, 0, 0x1]),
        ([0, 4, 39, 1920, 1080, 6, 3, 0x2, 0x2, 0], [4, 37, 1920, 1080, 6, 3, 0, 0]),
        ([0, 4, 39, 1920, 1080, 6, 3, 0x2, 0x2, 0x1], [4, 37, 1920, 1080, 6, 3, 0, 0x1]),
        ([1, 3, 10, 1920, 1080, 0, 0, 0, 0x4, 0x2], [0, 0, 0, 0, 0, 0, 0, 0]),
        ([0, 1, 0, 4294971392, 1, 1, 1, 0, 0x2, 0], [0, 0, 4096, 1, 0, 0, 0, 0x2]),
    ];
    let mut dummy = 0u8;
    for (input, output) in CASES.iter().copied() {
        let [null, dimension, format, width, height, depth, mips, flags, state, additional] = input;
        let desc = ResourceDescDX12 {
            dimension: dimension as u32,
            format: format as u32,
            width,
            height: height as u32,
            depth_or_array_size: depth as u16,
            mip_levels: mips as u16,
            flags: flags as u32,
        };
        let pointer: *mut std::ffi::c_void =
            if null == 1 { std::ptr::null_mut() } else { (&raw mut dummy).cast() };
        let r = ffxApiGetResourceDX12(pointer, &desc, state as u32, additional as u32);
        assert_eq!(r.resource, pointer, "{input:?}");
        assert_eq!(r.state, state as u32, "{input:?}");
        let d = r.description;
        let actual = [d.type_, d.format, d.width, d.height, d.depth, d.mipCount, d.flags, d.usage];
        assert_eq!(actual, output, "{input:?}");
    }
}

#[test]
fn matrix_conversion() {
    let mut src = [0.0f32; 16];
    for (i, value) in src.iter_mut().enumerate() {
        *value = (i + 1) as f32;
    }
    // Layout, vector convention, the 16 floats the header's ffxConvertToMatrix4x4 returns.
    #[rustfmt::skip]
    const CASES: [(u32, u32, [u8; 16]); 4] = [
        (0, 0, [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16]),
        (0, 1, [1, 5, 9, 13, 2, 6, 10, 14, 3, 7, 11, 15, 4, 8, 12, 16]),
        (1, 0, [1, 5, 9, 13, 2, 6, 10, 14, 3, 7, 11, 15, 4, 8, 12, 16]),
        (1, 1, [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16]),
    ];
    for (layout, convention, expected) in CASES {
        let m = ffxConvertToMatrix4x4(&src, layout, convention);
        let mut actual = [0.0f32; 16];
        for (row, chunk) in m.rows.iter().zip(actual.as_chunks_mut::<4>().0) {
            chunk.copy_from_slice(&[row.x, row.y, row.z, row.w]);
        }
        let expected = expected.map(f32::from);
        assert_eq!(actual, expected, "layout {layout}, convention {convention}");
    }
}
