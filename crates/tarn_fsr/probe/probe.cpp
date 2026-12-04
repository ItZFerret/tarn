// Layout probe for the `tarn_fsr::sys` bindings.
//
// This program includes the real AMD FidelityFX SDK headers and prints the size,
// alignment and field offsets of every structure mirrored in `src/sys.rs`, plus
// the value of every mirrored constant, descriptor type id and inline helper.
//
//   probe.exe          prints a simple line format (one fact per line)
//   probe.exe --rust   prints the complete source of `tests/layout.rs`
//
// `tests/layout.rs` is the `--rust` output, unmodified. See README.md in this
// folder for how to rebuild and rerun it. Never edit the numbers by hand.

#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>

#include <d3d12.h>
#include <dxgi1_5.h>

#include <cstddef>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <string>

#include <fcntl.h>
#include <io.h>

#include "dx12/ffx_api_dx12.hpp"
#include "ffx_api.hpp"
#include "ffx_api_matrix_helpers.h"
#include "ffx_api_types.h"

#include "ffx_upscale.hpp"

#include "dx12/ffx_api_framegeneration_dx12.hpp"
#include "ffx_framegeneration.hpp"

#include "ffx_denoiser.hpp"

#include "ffx_radiancecache.hpp"

// The deprecated structures are mirrored too, so referring to them is intended.
#pragma warning(disable : 4996)

// -------------------------------------------------------------------------------------------------
// C++ type -> Rust type name
// -------------------------------------------------------------------------------------------------

// `ptr` stands for "any raw pointer or nullable `unsafe extern "C" fn` pointer".
template <class T>
struct RustTy;

#define RUST_TY(cpp, rust)                                                                         \
    template <>                                                                                    \
    struct RustTy<cpp>                                                                             \
    {                                                                                              \
        static std::string name() { return rust; }                                                 \
    }

RUST_TY(uint32_t, "u32");
RUST_TY(int32_t, "i32");
RUST_TY(uint64_t, "u64");
RUST_TY(float, "f32");
RUST_TY(bool, "bool");
RUST_TY(ffxApiHeader, "ffxApiHeader");
RUST_TY(FfxApiDimensions2D, "FfxApiDimensions2D");
RUST_TY(FfxApiFloatCoords2D, "FfxApiFloatCoords2D");
RUST_TY(FfxApiFloatCoords3D, "FfxApiFloatCoords3D");
RUST_TY(FfxApiRect2D, "FfxApiRect2D");
RUST_TY(FfxApiResourceDescription, "FfxApiResourceDescription");
RUST_TY(FfxApiResource, "FfxApiResource");
RUST_TY(FfxApiFloat4, "FfxApiFloat4");
RUST_TY(FfxApiMatrix4x4, "FfxApiMatrix4x4");
RUST_TY(FfxApiFloatBounds, "FfxApiFloatBounds");
RUST_TY(FfxApiDenoiserSignal, "FfxApiDenoiserSignal");

// The anonymous `overrides` struct of ffxDispatchDescRadianceCache gets a name in Rust.
typedef decltype(ffxDispatchDescRadianceCache::overrides) ffxDispatchDescRadianceCacheOverrides;
RUST_TY(ffxDispatchDescRadianceCacheOverrides, "ffxDispatchDescRadianceCacheOverrides");

template <class T>
struct RustTy<T*>
{
    static std::string name() { return "ptr"; }
};

template <class T, size_t N>
struct RustTy<T[N]>
{
    static std::string name() { return "[" + RustTy<T>::name() + "; " + std::to_string(N) + "]"; }
};

// The anonymous unions of FfxApiResourceDescription are flattened in Rust to their texture member
// names. Make sure the buffer aliases really are plain aliases.
static_assert(offsetof(FfxApiResourceDescription, size) == offsetof(FfxApiResourceDescription, width), "");
static_assert(offsetof(FfxApiResourceDescription, stride) == offsetof(FfxApiResourceDescription, height), "");
static_assert(offsetof(FfxApiResourceDescription, alignment) == offsetof(FfxApiResourceDescription, depth), "");
static_assert(sizeof(wchar_t) == 2, "ffxApiMessage is mirrored with *const u16");

// -------------------------------------------------------------------------------------------------
// Output
// -------------------------------------------------------------------------------------------------

static bool g_rust = false;

static void beginStruct(const char* name, size_t size, size_t align)
{
    if (g_rust)
        printf("layout! {\n    %s, size = %zu, align = %zu,\n", name, size, align);
    else
        printf("struct %s size %zu align %zu\n", name, size, align);
}

static void field(const char* structName, const char* cName, const char* rustName, size_t offset, size_t size, const std::string& type)
{
    if (g_rust)
        printf("    %s: [%s] => %zu,\n", rustName, type.c_str(), offset);
    else
        printf("field %s.%s offset %zu size %zu type %s\n", structName, cName, offset, size, type.c_str());
}

static void endStruct()
{
    if (g_rust)
        printf("}\n\n");
}

#define BEGIN(T)                                                                                   \
    {                                                                                              \
        typedef T Cur;                                                                             \
        const char* curName = #T;                                                                  \
        beginStruct(curName, sizeof(Cur), alignof(Cur));
// A field whose Rust name equals its C name.
#define F(f) FR(f, f)
// A field that is renamed in Rust (`type` is a keyword).
#define FR(cf, rf)                                                                                 \
    field(curName, #cf, #rf, offsetof(Cur, cf), sizeof(((Cur*)0)->cf), RustTy<decltype(Cur::cf)>::name());
#define END()                                                                                      \
        endStruct();                                                                               \
    }

static void beginConsts(const char* fnName)
{
    if (g_rust)
        printf("consts! {\n    fn %s;\n", fnName);
    else
        printf("# %s\n", fnName);
}

static void constant(const char* type, const char* name, unsigned long long value)
{
    if (g_rust)
        printf("    %s %s = %#llx;\n", type, name, value);
    else
        printf("const %s %s %#llx\n", name, type, value);
}

static void endConsts()
{
    if (g_rust)
        printf("}\n\n");
}

// A constant mirrored as `u32`.
#define C(name) constant("u32", #name, (unsigned long long)(name))
// A constant mirrored as `u64` (descriptor type ids, keys and bits stored in uint64_t fields).
#define C64(name) constant("u64", #name, (unsigned long long)(name))

static void beginDescTypes(const char* fnName)
{
    if (g_rust)
        printf("default_types! {\n    fn %s;\n", fnName);
    else
        printf("# %s\n", fnName);
}

static void descType(const char* name, unsigned long long value)
{
    if (g_rust)
        printf("    %s = %#llx;\n", name, value);
    else
        printf("desctype %s %#llx\n", name, value);
}

// The descriptor type id the SDK's C++ helpers (ffx::InitHelper) put in the header of T.
#define DT(T) descType(#T, (unsigned long long)ffx::struct_type<T>::value)
// The SDK has no ffx::struct_type for T; the id is the #define next to the struct in the C header.
#define DT_MANUAL(T, id) descType(#T, (unsigned long long)(id))

// A Rust expression (calling one of the `const fn` ports of a C macro) and the value the C macro
// produces for the same arguments.
static void expr(const char* rustExpr, unsigned long long value)
{
    if (g_rust)
        printf("    %s => %#llx;\n", rustExpr, value);
    else
        printf("expr %s %#llx\n", rustExpr, value);
}

// -------------------------------------------------------------------------------------------------
// A fake ID3D12Resource, so the real ffxApiGetResourceDX12 can be run without a GPU.
// -------------------------------------------------------------------------------------------------

struct FakeResource final : ID3D12Resource
{
    D3D12_RESOURCE_DESC desc{};

    HRESULT STDMETHODCALLTYPE QueryInterface(REFIID, void**) override { return E_NOINTERFACE; }
    ULONG STDMETHODCALLTYPE   AddRef() override { return 1; }
    ULONG STDMETHODCALLTYPE   Release() override { return 1; }
    HRESULT STDMETHODCALLTYPE GetPrivateData(REFGUID, UINT*, void*) override { return E_NOTIMPL; }
    HRESULT STDMETHODCALLTYPE SetPrivateData(REFGUID, UINT, const void*) override { return E_NOTIMPL; }
    HRESULT STDMETHODCALLTYPE SetPrivateDataInterface(REFGUID, const IUnknown*) override { return E_NOTIMPL; }
    HRESULT STDMETHODCALLTYPE SetName(LPCWSTR) override { return E_NOTIMPL; }
    HRESULT STDMETHODCALLTYPE GetDevice(REFIID, void**) override { return E_NOTIMPL; }
    HRESULT STDMETHODCALLTYPE Map(UINT, const D3D12_RANGE*, void**) override { return E_NOTIMPL; }
    void STDMETHODCALLTYPE    Unmap(UINT, const D3D12_RANGE*) override {}
    D3D12_RESOURCE_DESC STDMETHODCALLTYPE       GetDesc() override { return desc; }
    D3D12_GPU_VIRTUAL_ADDRESS STDMETHODCALLTYPE GetGPUVirtualAddress() override { return 0; }
    HRESULT STDMETHODCALLTYPE WriteToSubresource(UINT, const D3D12_BOX*, const void*, UINT, UINT) override { return E_NOTIMPL; }
    HRESULT STDMETHODCALLTYPE ReadFromSubresource(void*, UINT, UINT, UINT, const D3D12_BOX*) override { return E_NOTIMPL; }
    HRESULT STDMETHODCALLTYPE GetHeapProperties(D3D12_HEAP_PROPERTIES*, D3D12_HEAP_FLAGS*) override { return E_NOTIMPL; }
};

static void resourceCase(bool nullResource, const D3D12_RESOURCE_DESC& d, uint32_t state, uint32_t additionalUsages)
{
    FakeResource fake;
    fake.desc = d;
    const FfxApiResource r = ffxApiGetResourceDX12(nullResource ? nullptr : &fake, state, additionalUsages);
    if ((r.resource != nullptr) == nullResource || r.state != state)
    {
        fprintf(stderr, "unexpected ffxApiGetResourceDX12 behaviour\n");
        exit(1);
    }
    const FfxApiResourceDescription& o = r.description;
    if (g_rust)
        printf("        ([%d, %d, %d, %llu, %u, %u, %u, %#x, %#x, %#x], [%u, %u, %u, %u, %u, %u, %#x, %#x]),\n",
               nullResource ? 1 : 0, (int)d.Dimension, (int)d.Format, (unsigned long long)d.Width, d.Height, d.DepthOrArraySize, d.MipLevels,
               (unsigned)d.Flags, state, additionalUsages, o.type, o.format, o.width, o.height, o.depth, o.mipCount, o.flags, o.usage);
    else
        printf("resource null %d dimension %d format %d width %llu height %u depth %u mips %u flags %#x state %#x additional %#x"
               " -> type %u format %u width %u height %u depth %u mipCount %u flags %#x usage %#x\n",
               nullResource ? 1 : 0, (int)d.Dimension, (int)d.Format, (unsigned long long)d.Width, d.Height, d.DepthOrArraySize, d.MipLevels,
               (unsigned)d.Flags, state, additionalUsages, o.type, o.format, o.width, o.height, o.depth, o.mipCount, o.flags, o.usage);
}

static unsigned countResourceCases(bool print)
{
    static const D3D12_RESOURCE_DIMENSION dimensions[] = {
        D3D12_RESOURCE_DIMENSION_UNKNOWN,   D3D12_RESOURCE_DIMENSION_BUFFER,    D3D12_RESOURCE_DIMENSION_TEXTURE1D,
        D3D12_RESOURCE_DIMENSION_TEXTURE2D, D3D12_RESOURCE_DIMENSION_TEXTURE3D,
    };
    static const DXGI_FORMAT formats[] = {
        DXGI_FORMAT_UNKNOWN,   DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_D32_FLOAT,         DXGI_FORMAT_D16_UNORM, DXGI_FORMAT_D24_UNORM_S8_UINT,
        DXGI_FORMAT_D32_FLOAT_S8X24_UINT, DXGI_FORMAT_R32_FLOAT, DXGI_FORMAT_R8_UNORM, DXGI_FORMAT_R16G16_FLOAT, DXGI_FORMAT_R32_TYPELESS,
    };
    static const D3D12_RESOURCE_FLAGS flags[] = {
        D3D12_RESOURCE_FLAG_NONE,
        D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET | D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL,
    };
    static const UINT16   depths[]     = {1, 6};
    static const uint32_t additional[] = {0, FFX_API_RESOURCE_USAGE_RENDERTARGET};

    unsigned count = 0;
    for (D3D12_RESOURCE_DIMENSION dimension : dimensions)
        for (DXGI_FORMAT format : formats)
            for (D3D12_RESOURCE_FLAGS flag : flags)
                for (UINT16 depth : depths)
                    for (uint32_t add : additional)
                    {
                        D3D12_RESOURCE_DESC d{};
                        d.Dimension        = dimension;
                        d.Format           = format;
                        d.Width            = dimension == D3D12_RESOURCE_DIMENSION_BUFFER ? 4096 : 1920;
                        d.Height           = dimension == D3D12_RESOURCE_DIMENSION_BUFFER ? 1 : 1080;
                        d.DepthOrArraySize = dimension == D3D12_RESOURCE_DIMENSION_BUFFER ? 1 : depth;
                        d.MipLevels        = dimension == D3D12_RESOURCE_DIMENSION_BUFFER ? 1 : 3;
                        d.Flags            = flag;
                        if (print)
                            resourceCase(false, d, depth == 1 ? FFX_API_RESOURCE_STATE_COMPUTE_READ : FFX_API_RESOURCE_STATE_UNORDERED_ACCESS, add);
                        ++count;
                    }
    {
        // A null resource: only the state is filled in.
        D3D12_RESOURCE_DESC d{};
        d.Dimension = D3D12_RESOURCE_DIMENSION_TEXTURE2D;
        d.Format    = DXGI_FORMAT_R16G16B16A16_FLOAT;
        d.Width     = 1920;
        d.Height    = 1080;
        if (print)
            resourceCase(true, d, FFX_API_RESOURCE_STATE_COMPUTE_READ, FFX_API_RESOURCE_USAGE_UAV);
        ++count;
    }
    {
        // A width that does not fit in 32 bits is truncated by the header.
        D3D12_RESOURCE_DESC d{};
        d.Dimension        = D3D12_RESOURCE_DIMENSION_BUFFER;
        d.Width            = 0x1'0000'1000ull;
        d.Height           = 1;
        d.DepthOrArraySize = 1;
        d.MipLevels        = 1;
        if (print)
            resourceCase(false, d, FFX_API_RESOURCE_STATE_UNORDERED_ACCESS, 0);
        ++count;
    }
    return count;
}

// -------------------------------------------------------------------------------------------------
// The Rust test harness that the facts are printed into.
// -------------------------------------------------------------------------------------------------

static const char* const kRustPreamble = R"RS(//! Layout test for `tarn_fsr::sys`.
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

)RS";

// -------------------------------------------------------------------------------------------------
// The facts
// -------------------------------------------------------------------------------------------------

static void coreApi()
{
    // ---- ffx_api.h ----
    BEGIN(ffxApiHeader)
    FR(type, type_)
    F(pNext)
    END()

    BEGIN(ffxConfigureDescGlobalDebug)
    F(header)
    F(effectId)
    F(fpMessage)
    F(debugLevel)
    END()

    BEGIN(ffxQueryDescGetVersions)
    F(header)
    F(createDescType)
    F(device)
    F(outputCount)
    F(versionIds)
    F(versionNames)
    END()

    BEGIN(ffxOverrideVersion)
    F(header)
    F(versionId)
    END()

    BEGIN(ffxQueryGetProviderVersion)
    F(header)
    F(versionId)
    F(versionName)
    END()

    BEGIN(ffxAllocationCallbacks)
    F(pUserData)
    F(alloc)
    F(dealloc)
    END()

    BEGIN(ffxConfigureDescGlobalDebug1)
    F(header)
    F(fpMessage)
    F(debugLevel)
    END()

    // ---- ffx_api_types.h ----
    BEGIN(FfxApiDimensions2D)
    F(width)
    F(height)
    END()

    BEGIN(FfxApiFloatCoords2D)
    F(x)
    F(y)
    END()

    BEGIN(FfxApiFloatCoords3D)
    F(x)
    F(y)
    F(z)
    END()

    BEGIN(FfxApiRect2D)
    F(left)
    F(top)
    F(width)
    F(height)
    END()

    BEGIN(FfxApiResourceDescription)
    FR(type, type_)
    F(format)
    F(width)
    F(height)
    F(depth)
    F(mipCount)
    F(flags)
    F(usage)
    END()

    BEGIN(FfxApiResource)
    F(resource)
    F(description)
    F(state)
    END()

    BEGIN(FfxApiEffectMemoryUsage)
    F(totalUsageInBytes)
    F(aliasableUsageInBytes)
    END()

    BEGIN(FfxApiConstantBufferAllocation)
    F(resource)
    F(handle)
    END()

    BEGIN(FfxApiFloat4)
    F(x)
    F(y)
    F(z)
    F(w)
    END()

    BEGIN(FfxApiMatrix4x4)
    F(rows)
    END()

    BEGIN(FfxApiFloatBounds)
    F(min)
    F(max)
    END()

    // ---- dx12/ffx_api_dx12.h ----
    BEGIN(ffxCreateBackendDX12Desc)
    F(header)
    F(device)
    END()

    BEGIN(ffxCreateBackendDX12AllocationCallbacksDesc)
    F(header)
    F(pfnFfxResourceAllocator)
    F(pfnFfxResourceDeallocator)
    F(pfnFfxHeapAllocator)
    F(pfnFfxHeapDeallocator)
    F(pfnFfxConstantBufferAllocator)
    END()

    beginConsts("core_constants");
    C(FFX_API_RETURN_OK);
    C(FFX_API_RETURN_ERROR);
    C(FFX_API_RETURN_ERROR_UNKNOWN_DESCTYPE);
    C(FFX_API_RETURN_ERROR_RUNTIME_ERROR);
    C(FFX_API_RETURN_NO_PROVIDER);
    C(FFX_API_RETURN_ERROR_MEMORY);
    C(FFX_API_RETURN_ERROR_PARAMETER);
    C(FFX_API_RETURN_PROVIDER_NO_SUPPORT_NEW_DESCTYPE);

    C(FFX_API_EFFECT_MASK);
    C(FFX_API_BACKEND_MASK);
    C(FFX_API_EFFECT_ID_GENERAL);
    C(FFX_API_EFFECT_ID_UPSCALE);
    C(FFX_API_EFFECT_ID_FRAMEGENERATION);
    C(FFX_API_EFFECT_ID_FRAMEGENERATIONSWAPCHAIN);
    C(FFX_API_EFFECT_ID_FRAMEGENERATIONSWAPCHAIN_VK);
    C(FFX_API_EFFECT_ID_DENOISER);
    C(FFX_API_EFFECT_ID_RADIANCECACHE);
    C(FFX_API_EFFECT_COUNT);
    C(FFX_API_BACKEND_ID_DX12);
    C(FFX_API_BACKEND_ID_VK);
    C(FFX_API_BACKEND_ID_XBOX);

    C(FFX_API_CONFIGURE_GLOBALDEBUG_LEVEL_SILENCE);
    C(FFX_API_CONFIGURE_GLOBALDEBUG_LEVEL_ERRORS);
    C(FFX_API_CONFIGURE_GLOBALDEBUG_LEVEL_WARNINGS);
    C(FFX_API_CONFIGURE_GLOBALDEBUG_LEVEL_VERBOSE);
    C(FFX_API_MESSAGE_TYPE_ERROR);
    C(FFX_API_MESSAGE_TYPE_WARNING);
    C(FFX_API_MESSAGE_TYPE_COUNT);

    C64(FFX_API_CONFIGURE_DESC_TYPE_GLOBALDEBUG1);
    C64(FFX_API_QUERY_DESC_TYPE_GET_VERSIONS);
    C64(FFX_API_DESC_TYPE_OVERRIDE_VERSION);
    C64(FFX_API_QUERY_DESC_TYPE_GET_PROVIDER_VERSION);
    C64(FFX_API_CONFIGURE_DESC_TYPE_GLOBALDEBUG);
    C64(FFX_API_CREATE_CONTEXT_DESC_TYPE_BACKEND_DX12);
    C64(FFX_API_CREATE_CONTEXT_DESC_TYPE_BACKEND_DX12_ALLOCATION_CALLBACKS);
    endConsts();

    beginConsts("type_constants");
    C(FFX_API_SURFACE_FORMAT_UNKNOWN);
    C(FFX_API_SURFACE_FORMAT_R32G32B32A32_TYPELESS);
    C(FFX_API_SURFACE_FORMAT_R32G32B32A32_UINT);
    C(FFX_API_SURFACE_FORMAT_R32G32B32A32_FLOAT);
    C(FFX_API_SURFACE_FORMAT_R16G16B16A16_FLOAT);
    C(FFX_API_SURFACE_FORMAT_R32G32B32_FLOAT);
    C(FFX_API_SURFACE_FORMAT_R32G32_FLOAT);
    C(FFX_API_SURFACE_FORMAT_R8_UINT);
    C(FFX_API_SURFACE_FORMAT_R32_UINT);
    C(FFX_API_SURFACE_FORMAT_R8G8B8A8_TYPELESS);
    C(FFX_API_SURFACE_FORMAT_R8G8B8A8_UNORM);
    C(FFX_API_SURFACE_FORMAT_R8G8B8A8_SNORM);
    C(FFX_API_SURFACE_FORMAT_R8G8B8A8_SRGB);
    C(FFX_API_SURFACE_FORMAT_B8G8R8A8_TYPELESS);
    C(FFX_API_SURFACE_FORMAT_B8G8R8A8_UNORM);
    C(FFX_API_SURFACE_FORMAT_B8G8R8A8_SRGB);
    C(FFX_API_SURFACE_FORMAT_R11G11B10_FLOAT);
    C(FFX_API_SURFACE_FORMAT_R10G10B10A2_UNORM);
    C(FFX_API_SURFACE_FORMAT_R16G16_FLOAT);
    C(FFX_API_SURFACE_FORMAT_R16G16_UINT);
    C(FFX_API_SURFACE_FORMAT_R16G16_SINT);
    C(FFX_API_SURFACE_FORMAT_R16_FLOAT);
    C(FFX_API_SURFACE_FORMAT_R16_UINT);
    C(FFX_API_SURFACE_FORMAT_R16_UNORM);
    C(FFX_API_SURFACE_FORMAT_R16_SNORM);
    C(FFX_API_SURFACE_FORMAT_R8_UNORM);
    C(FFX_API_SURFACE_FORMAT_R8G8_UNORM);
    C(FFX_API_SURFACE_FORMAT_R8G8_UINT);
    C(FFX_API_SURFACE_FORMAT_R32_FLOAT);
    C(FFX_API_SURFACE_FORMAT_R9G9B9E5_SHAREDEXP);
    C(FFX_API_SURFACE_FORMAT_R16G16B16A16_TYPELESS);
    C(FFX_API_SURFACE_FORMAT_R32G32_TYPELESS);
    C(FFX_API_SURFACE_FORMAT_R10G10B10A2_TYPELESS);
    C(FFX_API_SURFACE_FORMAT_R16G16_TYPELESS);
    C(FFX_API_SURFACE_FORMAT_R16_TYPELESS);
    C(FFX_API_SURFACE_FORMAT_R8_TYPELESS);
    C(FFX_API_SURFACE_FORMAT_R8G8_TYPELESS);
    C(FFX_API_SURFACE_FORMAT_R32_TYPELESS);
    C(FFX_API_SURFACE_FORMAT_R32G32_UINT);
    C(FFX_API_SURFACE_FORMAT_R8_SNORM);

    C(FFX_API_RESOURCE_USAGE_READ_ONLY);
    C(FFX_API_RESOURCE_USAGE_RENDERTARGET);
    C(FFX_API_RESOURCE_USAGE_UAV);
    C(FFX_API_RESOURCE_USAGE_DEPTHTARGET);
    C(FFX_API_RESOURCE_USAGE_INDIRECT);
    C(FFX_API_RESOURCE_USAGE_ARRAYVIEW);
    C(FFX_API_RESOURCE_USAGE_STENCILTARGET);
    C(FFX_API_RESOURCE_USAGE_DCC_RENDERTARGET);

    C(FFX_API_RESOURCE_STATE_COMMON);
    C(FFX_API_RESOURCE_STATE_UNORDERED_ACCESS);
    C(FFX_API_RESOURCE_STATE_COMPUTE_READ);
    C(FFX_API_RESOURCE_STATE_PIXEL_READ);
    C(FFX_API_RESOURCE_STATE_PIXEL_COMPUTE_READ);
    C(FFX_API_RESOURCE_STATE_COPY_SRC);
    C(FFX_API_RESOURCE_STATE_COPY_DEST);
    C(FFX_API_RESOURCE_STATE_GENERIC_READ);
    C(FFX_API_RESOURCE_STATE_INDIRECT_ARGUMENT);
    C(FFX_API_RESOURCE_STATE_PRESENT);
    C(FFX_API_RESOURCE_STATE_RENDER_TARGET);
    C(FFX_API_RESOURCE_STATE_DEPTH_ATTACHMENT);

    C(FFX_API_RESOURCE_DIMENSION_TEXTURE_1D);
    C(FFX_API_RESOURCE_DIMENSION_TEXTURE_2D);

    C(FFX_API_RESOURCE_FLAGS_NONE);
    C(FFX_API_RESOURCE_FLAGS_ALIASABLE);
    C(FFX_API_RESOURCE_FLAGS_UNDEFINED);

    C(FFX_API_RESOURCE_TYPE_BUFFER);
    C(FFX_API_RESOURCE_TYPE_TEXTURE1D);
    C(FFX_API_RESOURCE_TYPE_TEXTURE2D);
    C(FFX_API_RESOURCE_TYPE_TEXTURE_CUBE);
    C(FFX_API_RESOURCE_TYPE_TEXTURE3D);

    C(FFX_API_BACKBUFFER_TRANSFER_FUNCTION_SRGB);
    C(FFX_API_BACKBUFFER_TRANSFER_FUNCTION_PQ);
    C(FFX_API_BACKBUFFER_TRANSFER_FUNCTION_SCRGB);

    C(FFX_RESOURCE_NAME_SIZE);

    C(FFX_API_MATRIX_ROW_MAJOR);
    C(FFX_API_MATRIX_COLUMN_MAJOR);
    C(FFX_API_MATRIX_ROW_VECTORS);
    C(FFX_API_MATRIX_COLUMN_VECTORS);
    endConsts();

    beginDescTypes("core_default_types");
    DT(ffxConfigureDescGlobalDebug);
    DT(ffxConfigureDescGlobalDebug1);
    DT(ffxQueryDescGetVersions);
    DT(ffxOverrideVersion);
    DT(ffxQueryGetProviderVersion);
    DT(ffxCreateBackendDX12Desc);
    DT(ffxCreateBackendDX12AllocationCallbacksDesc);
    endConsts();
}

static void upscale()
{
    BEGIN(ffxCreateContextDescUpscale)
    F(header)
    F(flags)
    F(maxRenderSize)
    F(maxUpscaleSize)
    F(fpMessage)
    END()

    BEGIN(ffxDispatchDescUpscale)
    F(header)
    F(commandList)
    F(color)
    F(depth)
    F(motionVectors)
    F(exposure)
    F(reactive)
    F(transparencyAndComposition)
    F(output)
    F(jitterOffset)
    F(motionVectorScale)
    F(renderSize)
    F(upscaleSize)
    F(enableSharpening)
    F(sharpness)
    F(frameTimeDelta)
    F(preExposure)
    F(reset)
    F(cameraNear)
    F(cameraFar)
    F(cameraFovAngleVertical)
    F(viewSpaceToMetersFactor)
    F(flags)
    END()

    BEGIN(ffxQueryDescUpscaleGetUpscaleRatioFromQualityMode)
    F(header)
    F(qualityMode)
    F(pOutUpscaleRatio)
    END()

    BEGIN(ffxQueryDescUpscaleGetRenderResolutionFromQualityMode)
    F(header)
    F(displayWidth)
    F(displayHeight)
    F(qualityMode)
    F(pOutRenderWidth)
    F(pOutRenderHeight)
    END()

    BEGIN(ffxQueryDescUpscaleGetJitterPhaseCount)
    F(header)
    F(renderWidth)
    F(displayWidth)
    F(pOutPhaseCount)
    END()

    BEGIN(ffxQueryDescUpscaleGetJitterOffset)
    F(header)
    F(index)
    F(phaseCount)
    F(pOutX)
    F(pOutY)
    END()

    BEGIN(ffxDispatchDescUpscaleGenerateReactiveMask)
    F(header)
    F(commandList)
    F(colorOpaqueOnly)
    F(colorPreUpscale)
    F(outReactive)
    F(renderSize)
    F(scale)
    F(cutoffThreshold)
    F(binaryValue)
    F(flags)
    END()

    BEGIN(ffxConfigureDescUpscaleKeyValue)
    F(header)
    F(key)
    F(u64)
    F(ptr)
    END()

    BEGIN(ffxQueryDescUpscaleGetGPUMemoryUsage)
    F(header)
    F(gpuMemoryUsageUpscaler)
    END()

    BEGIN(ffxQueryDescUpscaleGetGPUMemoryUsageV2)
    F(header)
    F(device)
    F(maxRenderSize)
    F(maxUpscaleSize)
    F(flags)
    F(gpuMemoryUsageUpscaler)
    END()

    BEGIN(ffxQueryDescUpscaleGetResourceRequirements)
    F(header)
    F(required_resources)
    F(optional_resources)
    END()

    BEGIN(ffxCreateContextDescUpscaleVersion)
    F(header)
    F(version)
    END()

    beginConsts("upscale_constants");
    C(FFX_UPSCALER_VERSION_MAJOR);
    C(FFX_UPSCALER_VERSION_MINOR);
    C(FFX_UPSCALER_VERSION_PATCH);
    C(FFX_UPSCALER_VERSION);

    C(FFX_UPSCALE_QUALITY_MODE_NATIVEAA);
    C(FFX_UPSCALE_QUALITY_MODE_QUALITY);
    C(FFX_UPSCALE_QUALITY_MODE_BALANCED);
    C(FFX_UPSCALE_QUALITY_MODE_PERFORMANCE);
    C(FFX_UPSCALE_QUALITY_MODE_ULTRA_PERFORMANCE);

    C(FFX_UPSCALE_ENABLE_HIGH_DYNAMIC_RANGE);
    C(FFX_UPSCALE_ENABLE_DISPLAY_RESOLUTION_MOTION_VECTORS);
    C(FFX_UPSCALE_ENABLE_MOTION_VECTORS_JITTER_CANCELLATION);
    C(FFX_UPSCALE_ENABLE_DEPTH_INVERTED);
    C(FFX_UPSCALE_ENABLE_DEPTH_INFINITE);
    C(FFX_UPSCALE_ENABLE_AUTO_EXPOSURE);
    C(FFX_UPSCALE_ENABLE_DYNAMIC_RESOLUTION);
    C(FFX_UPSCALE_ENABLE_DEBUG_CHECKING);
    C(FFX_UPSCALE_ENABLE_NON_LINEAR_COLORSPACE);
    C(FFX_UPSCALE_ENABLE_DEBUG_VISUALIZATION);

    C(FFX_UPSCALE_FLAG_DRAW_DEBUG_VIEW);
    C(FFX_UPSCALE_FLAG_NON_LINEAR_COLOR_SRGB);
    C(FFX_UPSCALE_FLAG_NON_LINEAR_COLOR_PQ);

    C(FFX_UPSCALE_AUTOREACTIVEFLAGS_APPLY_TONEMAP);
    C(FFX_UPSCALE_AUTOREACTIVEFLAGS_APPLY_INVERSETONEMAP);
    C(FFX_UPSCALE_AUTOREACTIVEFLAGS_APPLY_THRESHOLD);
    C(FFX_UPSCALE_AUTOREACTIVEFLAGS_USE_COMPONENTS_MAX);

    C64(FFX_API_CONFIGURE_UPSCALE_KEY_FVELOCITYFACTOR);
    C64(FFX_API_CONFIGURE_UPSCALE_KEY_FREACTIVENESSSCALE);
    C64(FFX_API_CONFIGURE_UPSCALE_KEY_FSHADINGCHANGESCALE);
    C64(FFX_API_CONFIGURE_UPSCALE_KEY_FACCUMULATIONADDEDPERFRAME);
    C64(FFX_API_CONFIGURE_UPSCALE_KEY_FMINDISOCCLUSIONACCUMULATION);

    C64(FFX_API_QUERY_RESOURCE_INPUT_COLOR);
    C64(FFX_API_QUERY_RESOURCE_INPUT_DEPTH);
    C64(FFX_API_QUERY_RESOURCE_INPUT_MV);
    C64(FFX_API_QUERY_RESOURCE_INPUT_EXPOSURE);
    C64(FFX_API_QUERY_RESOURCE_INPUT_REACTIVEMASK);
    C64(FFX_API_QUERY_RESOURCE_INPUT_TRANSPARENCYCOMPOSITION);

    C64(FFX_API_CREATE_CONTEXT_DESC_TYPE_UPSCALE);
    C64(FFX_API_DISPATCH_DESC_TYPE_UPSCALE);
    C64(FFX_API_QUERY_DESC_TYPE_UPSCALE_GETUPSCALERATIOFROMQUALITYMODE);
    C64(FFX_API_QUERY_DESC_TYPE_UPSCALE_GETRENDERRESOLUTIONFROMQUALITYMODE);
    C64(FFX_API_QUERY_DESC_TYPE_UPSCALE_GETJITTERPHASECOUNT);
    C64(FFX_API_QUERY_DESC_TYPE_UPSCALE_GETJITTEROFFSET);
    C64(FFX_API_DISPATCH_DESC_TYPE_UPSCALE_GENERATEREACTIVEMASK);
    C64(FFX_API_CONFIGURE_DESC_TYPE_UPSCALE_KEYVALUE);
    C64(FFX_API_QUERY_DESC_TYPE_UPSCALE_GPU_MEMORY_USAGE);
    C64(FFX_API_QUERY_DESC_TYPE_UPSCALE_GPU_MEMORY_USAGE_V2);
    C64(FFX_API_QUERY_DESC_TYPE_UPSCALE_GET_RESOURCE_REQUIREMENTS);
    C64(FFX_API_CREATE_CONTEXT_DESC_TYPE_UPSCALE_VERSION);
    endConsts();

    beginDescTypes("upscale_default_types");
    DT(ffxCreateContextDescUpscale);
    DT(ffxDispatchDescUpscale);
    DT(ffxQueryDescUpscaleGetUpscaleRatioFromQualityMode);
    DT(ffxQueryDescUpscaleGetRenderResolutionFromQualityMode);
    DT(ffxQueryDescUpscaleGetJitterPhaseCount);
    DT(ffxQueryDescUpscaleGetJitterOffset);
    DT(ffxDispatchDescUpscaleGenerateReactiveMask);
    DT(ffxConfigureDescUpscaleKeyValue);
    DT(ffxQueryDescUpscaleGetGPUMemoryUsage);
    DT(ffxQueryDescUpscaleGetGPUMemoryUsageV2);
    DT(ffxQueryDescUpscaleGetResourceRequirements);
    DT(ffxCreateContextDescUpscaleVersion);
    endConsts();
}

static void frameGeneration()
{
    BEGIN(ffxCreateContextDescFrameGeneration)
    F(header)
    F(flags)
    F(displaySize)
    F(maxRenderSize)
    F(backBufferFormat)
    END()

    BEGIN(ffxCallbackDescFrameGenerationPresent)
    F(header)
    F(device)
    F(commandList)
    F(currentBackBuffer)
    F(currentUI)
    F(outputSwapChainBuffer)
    F(isGeneratedFrame)
    F(frameID)
    END()

    BEGIN(ffxDispatchDescFrameGeneration)
    F(header)
    F(commandList)
    F(presentColor)
    F(outputs)
    F(numGeneratedFrames)
    F(reset)
    F(backbufferTransferFunction)
    F(minMaxLuminance)
    F(generationRect)
    F(frameID)
    END()

    BEGIN(ffxConfigureDescFrameGeneration)
    F(header)
    F(swapChain)
    F(presentCallback)
    F(presentCallbackUserContext)
    F(frameGenerationCallback)
    F(frameGenerationCallbackUserContext)
    F(frameGenerationEnabled)
    F(allowAsyncWorkloads)
    F(HUDLessColor)
    F(flags)
    F(onlyPresentGenerated)
    F(generationRect)
    F(frameID)
    END()

    BEGIN(ffxDispatchDescFrameGenerationPrepare)
    F(header)
    F(frameID)
    F(flags)
    F(commandList)
    F(renderSize)
    F(jitterOffset)
    F(motionVectorScale)
    F(frameTimeDelta)
    F(unused_reset)
    F(cameraNear)
    F(cameraFar)
    F(cameraFovAngleVertical)
    F(viewSpaceToMetersFactor)
    F(depth)
    F(motionVectors)
    END()

    BEGIN(ffxConfigureDescFrameGenerationKeyValue)
    F(header)
    F(key)
    F(u64)
    F(ptr)
    END()

    BEGIN(ffxQueryDescFrameGenerationGetGPUMemoryUsage)
    F(header)
    F(gpuMemoryUsageFrameGeneration)
    END()

    BEGIN(ffxConfigureDescFrameGenerationRegisterDistortionFieldResource)
    F(header)
    F(distortionField)
    END()

    BEGIN(ffxCreateContextDescFrameGenerationHudless)
    F(header)
    F(hudlessBackBufferFormat)
    END()

    BEGIN(ffxDispatchDescFrameGenerationPrepareCameraInfo)
    F(header)
    F(cameraPosition)
    F(cameraUp)
    F(cameraRight)
    F(cameraForward)
    END()

    BEGIN(ffxQueryDescFrameGenerationGetGPUMemoryUsageV2)
    F(header)
    F(device)
    F(maxRenderSize)
    F(displaySize)
    F(createFlags)
    F(dispatchFlags)
    F(backBufferFormat)
    F(hudlessBackBufferFormat)
    F(gpuMemoryUsageFrameGeneration)
    END()

    BEGIN(ffxDispatchDescFrameGenerationPrepareV2)
    F(header)
    F(frameID)
    F(flags)
    F(commandList)
    F(renderSize)
    F(jitterOffset)
    F(motionVectorScale)
    F(frameTimeDelta)
    F(reset)
    F(cameraNear)
    F(cameraFar)
    F(cameraFovAngleVertical)
    F(viewSpaceToMetersFactor)
    F(depth)
    F(motionVectors)
    F(cameraPosition)
    F(cameraUp)
    F(cameraRight)
    F(cameraForward)
    END()

    BEGIN(ffxCallbackDescFrameGenerationPresentPremulAlpha)
    F(header)
    F(usePremulAlpha)
    END()

    BEGIN(ffxCreateContextDescFrameGenerationVersion)
    F(header)
    F(version)
    END()

    BEGIN(FfxFrameGenerationConfig)
    F(header)
    F(swapChain)
    F(presentCallback)
    F(presentCallbackContext)
    F(frameGenerationCallback)
    F(frameGenerationCallbackContext)
    F(frameGenerationEnabled)
    F(allowAsyncWorkloads)
    F(allowAsyncPresent)
    F(HUDLessColor)
    F(flags)
    F(onlyPresentInterpolated)
    F(interpolationRect)
    F(frameID)
    F(drawDebugPacingLines)
    END()

    // ---- ffx_framegeneration_api_types.h ----
    BEGIN(FfxApiSwapchainFramePacingTuning)
    F(safetyMarginInMs)
    F(varianceFactor)
    F(allowHybridSpin)
    F(hybridSpinTime)
    F(allowWaitForSingleObjectOnFence)
    END()

    // ---- dx12/ffx_api_framegeneration_dx12.h ----
    BEGIN(ffxCreateContextDescFrameGenerationSwapChainWrapDX12)
    F(header)
    F(swapchain)
    F(gameQueue)
    END()

    BEGIN(ffxCreateContextDescFrameGenerationSwapChainNewDX12)
    F(header)
    F(swapchain)
    F(desc)
    F(dxgiFactory)
    F(gameQueue)
    END()

    BEGIN(ffxCreateContextDescFrameGenerationSwapChainForHwndDX12)
    F(header)
    F(swapchain)
    F(hwnd)
    F(desc)
    F(fullscreenDesc)
    F(dxgiFactory)
    F(gameQueue)
    END()

    BEGIN(ffxConfigureDescFrameGenerationSwapChainRegisterUiResourceDX12)
    F(header)
    F(uiResource)
    F(flags)
    END()

    BEGIN(ffxQueryDescFrameGenerationSwapChainInterpolationCommandListDX12)
    F(header)
    F(pOutCommandList)
    END()

    BEGIN(ffxQueryDescFrameGenerationSwapChainInterpolationTextureDX12)
    F(header)
    F(pOutTexture)
    END()

    BEGIN(ffxDispatchDescFrameGenerationSwapChainWaitForPresentsDX12)
    F(header)
    END()

    BEGIN(ffxConfigureDescFrameGenerationSwapChainKeyValueDX12)
    F(header)
    F(key)
    F(u64)
    F(ptr)
    END()

    BEGIN(ffxQueryFrameGenerationSwapChainGetGPUMemoryUsageDX12)
    F(header)
    F(gpuMemoryUsageFrameGenerationSwapchain)
    END()

    BEGIN(ffxQueryFrameGenerationSwapChainGetGPUMemoryUsageDX12V2)
    F(header)
    F(device)
    F(displaySize)
    F(backBufferFormat)
    F(backBufferCount)
    F(uiResourceSize)
    F(uiResourceFormat)
    F(flags)
    F(gpuMemoryUsageFrameGenerationSwapchain)
    END()

    BEGIN(ffxCreateContextDescFrameGenerationSwapChainVersionDX12)
    F(header)
    F(version)
    END()

    beginConsts("framegeneration_constants");
    C(FFX_FRAMEGENERATION_VERSION_MAJOR);
    C(FFX_FRAMEGENERATION_VERSION_MINOR);
    C(FFX_FRAMEGENERATION_VERSION_PATCH);
    C(FFX_FRAMEGENERATION_VERSION);

    C(FFX_FRAMEGENERATION_ENABLE_ASYNC_WORKLOAD_SUPPORT);
    C(FFX_FRAMEGENERATION_ENABLE_DISPLAY_RESOLUTION_MOTION_VECTORS);
    C(FFX_FRAMEGENERATION_ENABLE_MOTION_VECTORS_JITTER_CANCELLATION);
    C(FFX_FRAMEGENERATION_ENABLE_DEPTH_INVERTED);
    C(FFX_FRAMEGENERATION_ENABLE_DEPTH_INFINITE);
    C(FFX_FRAMEGENERATION_ENABLE_HIGH_DYNAMIC_RANGE);
    C(FFX_FRAMEGENERATION_ENABLE_DEBUG_CHECKING);

    C(FFX_FRAMEGENERATION_FLAG_DRAW_DEBUG_TEAR_LINES);
    C(FFX_FRAMEGENERATION_FLAG_DRAW_DEBUG_RESET_INDICATORS);
    C(FFX_FRAMEGENERATION_FLAG_DRAW_DEBUG_VIEW);
    C(FFX_FRAMEGENERATION_FLAG_NO_SWAPCHAIN_CONTEXT_NOTIFY);
    C(FFX_FRAMEGENERATION_FLAG_DRAW_DEBUG_PACING_LINES);
    C(FFX_FRAMEGENERATION_FLAG_RESERVED_1);
    C(FFX_FRAMEGENERATION_FLAG_RESERVED_2);

    C(FFX_FRAMEGENERATION_UI_COMPOSITION_FLAG_USE_PREMUL_ALPHA);
    C(FFX_FRAMEGENERATION_UI_COMPOSITION_FLAG_ENABLE_INTERNAL_UI_DOUBLE_BUFFERING);

    C64(FFX_API_CONFIGURE_FRAMEGENERATION_KEY_DEBUG_VIEW_MODE);
    C64(FFX_API_CONFIGURE_FRAMEGENERATION_KEY_DEBUG_VIEW_FLOW_SCALE);

    C64(FFX_API_CREATE_CONTEXT_DESC_TYPE_FRAMEGENERATION);
    C64(FFX_API_CONFIGURE_DESC_TYPE_FRAMEGENERATION);
    C64(FFX_API_DISPATCH_DESC_TYPE_FRAMEGENERATION);
    C64(FFX_API_DISPATCH_DESC_TYPE_FRAMEGENERATION_PREPARE);
    C64(FFX_API_CALLBACK_DESC_TYPE_FRAMEGENERATION_PRESENT);
    C64(FFX_API_CONFIGURE_DESC_TYPE_FRAMEGENERATION_KEYVALUE);
    C64(FFX_API_QUERY_DESC_TYPE_FRAMEGENERATION_GPU_MEMORY_USAGE);
    C64(FFX_API_CONFIGURE_DESC_TYPE_FRAMEGENERATION_REGISTERDISTORTIONRESOURCE);
    C64(FFX_API_CREATE_CONTEXT_DESC_TYPE_FRAMEGENERATION_HUDLESS);
    C64(FFX_API_DISPATCH_DESC_TYPE_FRAMEGENERATION_PREPARE_CAMERAINFO);
    C64(FFX_API_QUERY_DESC_TYPE_FRAMEGENERATION_GPU_MEMORY_USAGE_V2);
    C64(FFX_API_DISPATCH_DESC_TYPE_FRAMEGENERATION_PREPARE_V2);
    C64(FFX_API_CALLBACK_DESC_TYPE_FRAMEGENERATION_PRESENT_PREMUL_ALPHA);
    C64(FFX_API_CREATE_CONTEXT_DESC_TYPE_FRAMEGENERATION_VERSION);
    C64(FFX_API_FRAME_GENERATION_CONFIG);
    endConsts();

    beginConsts("framegeneration_swapchain_constants");
    C(FFX_FRAMEGENERATION_SWAPCHAIN_DX12_VERSION_MAJOR);
    C(FFX_FRAMEGENERATION_SWAPCHAIN_DX12_VERSION_MINOR);
    C(FFX_FRAMEGENERATION_SWAPCHAIN_DX12_VERSION_PATCH);
    C(FFX_FRAMEGENERATION_SWAPCHAIN_DX12_VERSION);

    C64(FFX_API_CONFIGURE_FG_SWAPCHAIN_KEY_WAITCALLBACK);
    C64(FFX_API_CONFIGURE_FG_SWAPCHAIN_KEY_FRAMEPACINGTUNING);

    C64(FFX_API_CREATE_CONTEXT_DESC_TYPE_FRAMEGENERATIONSWAPCHAIN_WRAP_DX12);
    C64(FFX_API_CONFIGURE_DESC_TYPE_FRAMEGENERATIONSWAPCHAIN_REGISTERUIRESOURCE_DX12);
    C64(FFX_API_QUERY_DESC_TYPE_FRAMEGENERATIONSWAPCHAIN_INTERPOLATIONCOMMANDLIST_DX12);
    C64(FFX_API_QUERY_DESC_TYPE_FRAMEGENERATIONSWAPCHAIN_INTERPOLATIONTEXTURE_DX12);
    C64(FFX_API_CREATE_CONTEXT_DESC_TYPE_FRAMEGENERATIONSWAPCHAIN_NEW_DX12);
    C64(FFX_API_CREATE_CONTEXT_DESC_TYPE_FRAMEGENERATIONSWAPCHAIN_FOR_HWND_DX12);
    C64(FFX_API_DISPATCH_DESC_TYPE_FRAMEGENERATIONSWAPCHAIN_WAIT_FOR_PRESENTS_DX12);
    C64(FFX_API_CONFIGURE_DESC_TYPE_FRAMEGENERATIONSWAPCHAIN_KEYVALUE_DX12);
    C64(FFX_API_QUERY_DESC_TYPE_FRAMEGENERATIONSWAPCHAIN_GPU_MEMORY_USAGE_DX12);
    C64(FFX_API_QUERY_DESC_TYPE_FRAMEGENERATIONSWAPCHAIN_GPU_MEMORY_USAGE_DX12_V2);
    C64(FFX_API_CREATE_CONTEXT_DESC_TYPE_FRAMEGENERATIONSWAPCHAIN_VERSION_DX12);
    endConsts();

    beginDescTypes("framegeneration_default_types");
    DT(ffxCreateContextDescFrameGeneration);
    DT(ffxConfigureDescFrameGeneration);
    DT(ffxDispatchDescFrameGeneration);
    DT(ffxDispatchDescFrameGenerationPrepare);
    DT_MANUAL(ffxCallbackDescFrameGenerationPresent, FFX_API_CALLBACK_DESC_TYPE_FRAMEGENERATION_PRESENT);
    DT(ffxConfigureDescFrameGenerationKeyValue);
    DT(ffxQueryDescFrameGenerationGetGPUMemoryUsage);
    DT(ffxConfigureDescFrameGenerationRegisterDistortionFieldResource);
    DT(ffxCreateContextDescFrameGenerationHudless);
    DT(ffxDispatchDescFrameGenerationPrepareCameraInfo);
    DT(ffxQueryDescFrameGenerationGetGPUMemoryUsageV2);
    DT(ffxDispatchDescFrameGenerationPrepareV2);
    DT(ffxCallbackDescFrameGenerationPresentPremulAlpha);
    DT(ffxCreateContextDescFrameGenerationVersion);
    DT_MANUAL(FfxFrameGenerationConfig, FFX_API_FRAME_GENERATION_CONFIG);
    DT(ffxCreateContextDescFrameGenerationSwapChainWrapDX12);
    DT(ffxCreateContextDescFrameGenerationSwapChainNewDX12);
    DT(ffxCreateContextDescFrameGenerationSwapChainForHwndDX12);
    DT(ffxConfigureDescFrameGenerationSwapChainRegisterUiResourceDX12);
    DT(ffxQueryDescFrameGenerationSwapChainInterpolationCommandListDX12);
    DT(ffxQueryDescFrameGenerationSwapChainInterpolationTextureDX12);
    DT(ffxDispatchDescFrameGenerationSwapChainWaitForPresentsDX12);
    DT(ffxConfigureDescFrameGenerationSwapChainKeyValueDX12);
    DT(ffxQueryFrameGenerationSwapChainGetGPUMemoryUsageDX12);
    DT(ffxQueryFrameGenerationSwapChainGetGPUMemoryUsageDX12V2);
    DT(ffxCreateContextDescFrameGenerationSwapChainVersionDX12);
    endConsts();
}

static void denoiser()
{
    BEGIN(ffxCreateContextDescDenoiser)
    F(header)
    F(version)
    F(maxRenderSize)
    F(signalFlags)
    F(checkerboardSignalFlags)
    F(flags)
    END()

    BEGIN(ffxConfigureDescDenoiserKeyValue)
    F(header)
    F(key)
    F(count)
    F(data)
    END()

    BEGIN(FfxApiDenoiserSignal)
    F(input)
    F(output)
    F(checkerboardOrigin)
    END()

    BEGIN(ffxDispatchDescDenoiser)
    F(header)
    F(commandList)
    F(linearDepth)
    F(motionVectors)
    F(normals)
    F(specularAlbedo)
    F(diffuseAlbedo)
    F(motionVectorScale)
    F(jitterOffsets)
    F(cameraPositionDelta)
    F(view)
    F(projection)
    F(linearDepthBounds)
    F(renderSize)
    F(frameIndex)
    F(flags)
    END()

    BEGIN(ffxDispatchDescDenoiserDebugView)
    F(header)
    F(output)
    F(outputSize)
    F(mode)
    F(viewportIndex)
    END()

    BEGIN(ffxDispatchDescDenoiserAmbientOcclusion)
    F(header)
    F(signal)
    END()

    BEGIN(ffxDispatchDescDenoiserDirectDiffuse)
    F(header)
    F(signal)
    END()

    BEGIN(ffxDispatchDescDenoiserDirectSpecular)
    F(header)
    F(signal)
    END()

    BEGIN(ffxDispatchDescDenoiserDominantLight)
    F(header)
    F(signal)
    F(direction)
    F(emission)
    F(angularRadius)
    END()

    BEGIN(ffxDispatchDescDenoiserIndirectDiffuse)
    F(header)
    F(signal)
    END()

    BEGIN(ffxDispatchDescDenoiserIndirectSpecular)
    F(header)
    F(signal)
    END()

    BEGIN(ffxDispatchDescDenoiserSpecularOcclusion)
    F(header)
    F(signal)
    END()

    BEGIN(ffxQueryDescDenoiserGetDefaultKeyValue)
    F(header)
    F(key)
    F(count)
    F(data)
    END()

    BEGIN(ffxQueryDescDenoiserGetGPUMemoryUsage)
    F(header)
    F(device)
    F(maxRenderSize)
    F(signalFlags)
    F(checkerboardSignalFlags)
    F(flags)
    F(gpuMemoryUsage)
    END()

    beginConsts("denoiser_constants");
    C(FFX_DENOISER_VERSION_MAJOR);
    C(FFX_DENOISER_VERSION_MINOR);
    C(FFX_DENOISER_VERSION_PATCH);
    C(FFX_DENOISER_VERSION);
    C(FFX_API_DENOISER_DEBUG_VIEW_MAX_VIEWPORTS);

    C(FFX_DENOISER_ENABLE_DEBUGGING);
    C(FFX_DENOISER_ENABLE_VALIDATION);

    C64(FFX_API_CONFIGURE_DENOISER_KEY_CROSS_BILATERAL_NORMAL_STRENGTH);
    C64(FFX_API_CONFIGURE_DENOISER_KEY_STABILITY_BIAS);
    C64(FFX_API_CONFIGURE_DENOISER_KEY_MAX_RADIANCE);
    C64(FFX_API_CONFIGURE_DENOISER_KEY_RADIANCE_CLIP_STD_K);
    C64(FFX_API_CONFIGURE_DENOISER_KEY_GAUSSIAN_KERNEL_RELAXATION);
    C64(FFX_API_CONFIGURE_DENOISER_KEY_DISOCCLUSION_THRESHOLD);
    C64(FFX_API_CONFIGURE_DENOISER_KEY_DEBUG_VIEW_LINEAR_DEPTH_BOUNDS);

    C(FFX_API_DENOISER_DEBUG_VIEW_MODE_OVERVIEW);
    C(FFX_API_DENOISER_DEBUG_VIEW_MODE_FULLSCREEN_VIEWPORT);

    C(FFX_DENOISER_SIGNAL_NONE);
    C(FFX_DENOISER_SIGNAL_AMBIENT_OCCLUSION);
    C(FFX_DENOISER_SIGNAL_DIRECT_DIFFUSE);
    C(FFX_DENOISER_SIGNAL_DIRECT_SPECULAR);
    C(FFX_DENOISER_SIGNAL_DOMINANT_LIGHT_VISIBILITY);
    C(FFX_DENOISER_SIGNAL_INDIRECT_DIFFUSE);
    C(FFX_DENOISER_SIGNAL_INDIRECT_SPECULAR);
    C(FFX_DENOISER_SIGNAL_SPECULAR_OCCLUSION);

    C(FFX_DENOISER_DISPATCH_RESET);
    C(FFX_DENOISER_DISPATCH_NON_ENCODED_ALBEDO);
    C(FFX_DENOISER_DISPATCH_NON_GAMMA_ALBEDO);

    C64(FFX_API_CREATE_CONTEXT_DESC_TYPE_DENOISER);
    C64(FFX_API_CONFIGURE_DESC_TYPE_DENOISER_KEYVALUE);
    C64(FFX_API_DISPATCH_DESC_TYPE_DENOISER);
    C64(FFX_API_DISPATCH_DESC_TYPE_DENOISER_DEBUG_VIEW);
    C64(FFX_API_DISPATCH_DESC_TYPE_DENOISER_AMBIENT_OCCLUSION);
    C64(FFX_API_DISPATCH_DESC_TYPE_DENOISER_DIRECT_DIFFUSE);
    C64(FFX_API_DISPATCH_DESC_TYPE_DENOISER_DIRECT_SPECULAR);
    C64(FFX_API_DISPATCH_DESC_TYPE_DENOISER_DOMINANT_LIGHT);
    C64(FFX_API_DISPATCH_DESC_TYPE_DENOISER_INDIRECT_DIFFUSE);
    C64(FFX_API_DISPATCH_DESC_TYPE_DENOISER_INDIRECT_SPECULAR);
    C64(FFX_API_DISPATCH_DESC_TYPE_DENOISER_SPECULAR_OCCLUSION);
    C64(FFX_API_QUERY_DESC_TYPE_DENOISER_GET_DEFAULT_KEYVALUE);
    C64(FFX_API_QUERY_DESC_TYPE_DENOISER_GPU_MEMORY_USAGE);
    endConsts();

    beginDescTypes("denoiser_default_types");
    DT(ffxCreateContextDescDenoiser);
    DT(ffxConfigureDescDenoiserKeyValue);
    DT(ffxDispatchDescDenoiser);
    DT(ffxDispatchDescDenoiserDebugView);
    DT(ffxDispatchDescDenoiserAmbientOcclusion);
    DT(ffxDispatchDescDenoiserDirectDiffuse);
    DT(ffxDispatchDescDenoiserDirectSpecular);
    DT(ffxDispatchDescDenoiserDominantLight);
    DT(ffxDispatchDescDenoiserIndirectDiffuse);
    DT(ffxDispatchDescDenoiserIndirectSpecular);
    DT(ffxDispatchDescDenoiserSpecularOcclusion);
    DT(ffxQueryDescDenoiserGetDefaultKeyValue);
    DT(ffxQueryDescDenoiserGetGPUMemoryUsage);
    endConsts();
}

static void radianceCache()
{
    BEGIN(ffxCreateContextDescRadianceCache)
    F(header)
    F(flags)
    F(version)
    F(maxInferenceSampleCount)
    F(maxTrainingSampleCount)
    END()

    BEGIN(ffxDispatchDescRadianceCacheOverrides)
    F(learningRate)
    F(weightSmoothing)
    END()

    BEGIN(ffxDispatchDescRadianceCache)
    F(header)
    F(commandList)
    F(predictionInputs)
    F(predictionOutputs)
    F(trainInputs)
    F(trainTargets)
    F(sampleCounters)
    F(flags)
    F(overrides)
    END()

    BEGIN(ffxDebugDispatchDescRadianceCache)
    F(header)
    F(commandList)
    F(debugTexture)
    F(debugPixelInfo)
    END()

    beginConsts("radiancecache_constants");
    C(FFX_RADIANCECACHE_VERSION_MAJOR);
    C(FFX_RADIANCECACHE_VERSION_MINOR);
    C(FFX_RADIANCECACHE_VERSION_PATCH);
    C(FFX_RADIANCECACHE_VERSION);

    C(FFX_RADIANCE_CACHE_CONTEXT_TRY_FORCE_WMMA);

    C(FFX_RADIANCE_CACHE_DISPATCH_INFERENCE);
    C(FFX_RADIANCE_CACHE_DISPATCH_TRAINING);
    C(FFX_RADIANCE_CACHE_CLEAR_INFERENCE_COUNTER);
    C(FFX_RADIANCE_CACHE_CLEAR_TRAINING_COUNTER);
    C(FFX_RADIANCE_CACHE_CLEAR_ALL_COUNTERS);
    C(FFX_RADIANCE_CACHE_RESET);
    C(FFX_RADIANCE_CACHE_OVERRIDE_LEARNING_RATE);
    C(FFX_RADIANCE_CACHE_OVERRIDE_WEIGHT_SMOOTHING);

    C64(FFX_API_CREATE_CONTEXT_DESC_TYPE_RADIANCECACHE);
    C64(FFX_API_DISPATCH_DESC_TYPE_RADIANCECACHE);
    C64(FFX_API_DEBUG_DISPATCH_DESC_TYPE_RADIANCECACHE);
    endConsts();

    beginDescTypes("radiancecache_default_types");
    DT(ffxCreateContextDescRadianceCache);
    DT(ffxDispatchDescRadianceCache);
    DT(ffxDebugDispatchDescRadianceCache);
    endConsts();
}

// The C macros that are ported to `const fn`s, evaluated for a few argument sets. The arguments are
// written without a suffix so the same text is a valid Rust literal; the C side appends `u`.
static void macros()
{
    if (g_rust)
        printf("exprs! {\n    fn macro_ports;\n");

#define E_SUB(effect, sub) expr("FFX_API_MAKE_EFFECT_SUB_ID(" #effect ", " #sub ")", FFX_API_MAKE_EFFECT_SUB_ID(effect##u, sub##u))
    E_SUB(0x00010000, 0x0b);
    E_SUB(0x00050000, 0x81);
    E_SUB(0xffffffff, 0xffffffff);
    E_SUB(0x12345678, 0x9abcdef0);
#define E_BACK(backend, sub) expr("FFX_API_MAKE_BACKEND_SUB_ID(" #backend ", " #sub ")", FFX_API_MAKE_BACKEND_SUB_ID(backend##u, sub##u))
    E_BACK(0x00000000, 0x02);
    E_BACK(0x01000000, 0x03);
    E_BACK(0xffffffff, 0xffffffff);
    E_BACK(0x12345678, 0x9abcdef0);
#define E_BOTH(backend, effect, sub)                                                               \
    expr("FFX_API_MAKE_BACKEND_EFFECT_SUB_ID(" #backend ", " #effect ", " #sub ")",                \
         FFX_API_MAKE_BACKEND_EFFECT_SUB_ID(backend##u, effect##u, sub##u))
    E_BOTH(0x00000000, 0x00030000, 0x0b);
    E_BOTH(0x01000000, 0x00040000, 0x07);
    E_BOTH(0xffffffff, 0xffffffff, 0xffffffff);
    E_BOTH(0x12345678, 0x9abcdef0, 0x0fedcba9);
    E_BOTH(0x02000000, 0x00030000, 0xffffffff);
#define E_VER(name, major, minor, patch) expr(#name "(" #major ", " #minor ", " #patch ")", name(major##u, minor##u, patch##u))
    E_VER(FFX_UPSCALER_MAKE_VERSION, 4, 1, 2);
    E_VER(FFX_UPSCALER_MAKE_VERSION, 1, 1023, 4095);
    E_VER(FFX_FRAMEGENERATION_MAKE_VERSION, 4, 0, 2);
    E_VER(FFX_FRAMEGENERATION_SWAPCHAIN_DX12_MAKE_VERSION, 4, 0, 0);
    E_VER(FFX_DENOISER_MAKE_VERSION, 1, 2, 1);
    E_VER(FFX_RADIANCECACHE_MAKE_VERSION, 0, 9, 0);

    if (g_rust)
        printf("}\n\n");
}

// ffxApiGetSurfaceFormatDX12 for every DXGI_FORMAT value below 256.
static void surfaceFormats()
{
    if (g_rust)
    {
        printf("#[test]\nfn surface_format_from_dxgi_format() {\n");
        printf("    // Index: DXGI_FORMAT value. Element: what the header's ffxApiGetSurfaceFormatDX12 returns.\n");
        printf("    #[rustfmt::skip]\n");
        printf("    const EXPECTED: [u32; 256] = [");
        for (int i = 0; i < 256; ++i)
            printf("%s%u,", i % 16 == 0 ? "\n        " : " ", ffxApiGetSurfaceFormatDX12((DXGI_FORMAT)i));
        printf("\n    ];\n");
        printf("    for (format, expected) in EXPECTED.iter().enumerate() {\n");
        printf("        let actual = ffxApiGetSurfaceFormatDX12(format as u32);\n");
        printf("        assert_eq!(actual, *expected, \"DXGI_FORMAT {format}\");\n");
        printf("    }\n");
        printf("    assert_eq!(ffxApiGetSurfaceFormatDX12(u32::MAX), %u);\n", ffxApiGetSurfaceFormatDX12((DXGI_FORMAT)0xffffffff));
        printf("}\n\n");
    }
    else
    {
        for (int i = 0; i < 256; ++i)
            printf("surfaceformat dxgi %d -> %u\n", i, ffxApiGetSurfaceFormatDX12((DXGI_FORMAT)i));
    }
}

// ffxApiGetResourceDX12 for a grid of D3D12_RESOURCE_DESC values.
static void resources()
{
    if (g_rust)
    {
        printf("#[test]\nfn resource_from_d3d12_desc() {\n");
        printf("    // Input: null resource?, Dimension, Format, Width, Height, DepthOrArraySize, MipLevels,\n");
        printf("    // Flags, state, additionalUsages.\n");
        printf("    // Output of the header's ffxApiGetResourceDX12: description.type, format, width, height,\n");
        printf("    // depth, mipCount, flags, usage.\n");
        printf("    #[rustfmt::skip]\n");
        printf("    const CASES: [([u64; 10], [u32; 8]); %u] = [\n", countResourceCases(false));
    }
    countResourceCases(true);
    if (g_rust)
    {
        printf("    ];\n");
        printf("    let mut dummy = 0u8;\n");
        printf("    for (input, output) in CASES {\n");
        printf("        let [null, dimension, format, width, height, depth, mips, flags, state, additional] = input;\n");
        printf("        let desc = ResourceDescDX12 {\n");
        printf("            dimension: dimension as u32,\n");
        printf("            format: format as u32,\n");
        printf("            width,\n");
        printf("            height: height as u32,\n");
        printf("            depth_or_array_size: depth as u16,\n");
        printf("            mip_levels: mips as u16,\n");
        printf("            flags: flags as u32,\n");
        printf("        };\n");
        printf("        let pointer: *mut std::ffi::c_void =\n");
        printf("            if null == 1 { std::ptr::null_mut() } else { (&raw mut dummy).cast() };\n");
        printf("        let r = ffxApiGetResourceDX12(pointer, &desc, state as u32, additional as u32);\n");
        printf("        assert_eq!(r.resource, pointer, \"{input:?}\");\n");
        printf("        assert_eq!(r.state, state as u32, \"{input:?}\");\n");
        printf("        let d = r.description;\n");
        printf("        let actual = [d.type_, d.format, d.width, d.height, d.depth, d.mipCount, d.flags, d.usage];\n");
        printf("        assert_eq!(actual, output, \"{input:?}\");\n");
        printf("    }\n");
        printf("}\n\n");
    }
}

// ffxConvertToMatrix4x4 for the four layout / vector convention combinations.
static void matrices()
{
    float src[16];
    for (int i = 0; i < 16; ++i)
        src[i] = (float)(i + 1);

    if (g_rust)
    {
        printf("#[test]\nfn matrix_conversion() {\n");
        printf("    let mut src = [0.0f32; 16];\n");
        printf("    for (i, value) in src.iter_mut().enumerate() {\n");
        printf("        *value = (i + 1) as f32;\n");
        printf("    }\n");
        printf("    // Layout, vector convention, the 16 floats the header's ffxConvertToMatrix4x4 returns.\n");
        printf("    #[rustfmt::skip]\n");
        printf("    const CASES: [(u32, u32, [u8; 16]); 4] = [\n");
    }
    for (int layout = 0; layout < 2; ++layout)
        for (int convention = 0; convention < 2; ++convention)
        {
            const FfxApiMatrix4x4 m = ffxConvertToMatrix4x4(src, (FfxApiMatrixLayout)layout, (FfxApiMatrixVectorConvention)convention);
            float                 out[16];
            memcpy(out, &m, sizeof(out));
            if (g_rust)
            {
                printf("        (%d, %d, [", layout, convention);
                for (int i = 0; i < 16; ++i)
                    printf("%s%d", i ? ", " : "", (int)out[i]);
                printf("]),\n");
            }
            else
            {
                printf("matrix layout %d convention %d ->", layout, convention);
                for (int i = 0; i < 16; ++i)
                    printf(" %.1f", out[i]);
                printf("\n");
            }
        }
    if (g_rust)
    {
        printf("    ];\n");
        printf("    for (layout, convention, expected) in CASES {\n");
        printf("        let m = ffxConvertToMatrix4x4(&src, layout, convention);\n");
        printf("        let mut actual = [0.0f32; 16];\n");
        printf("        for (row, chunk) in m.rows.iter().zip(actual.chunks_exact_mut(4)) {\n");
        printf("            chunk.copy_from_slice(&[row.x, row.y, row.z, row.w]);\n");
        printf("        }\n");
        printf("        let expected = expected.map(f32::from);\n");
        printf("        assert_eq!(actual, expected, \"layout {layout}, convention {convention}\");\n");
        printf("    }\n");
        printf("}\n");
    }
}

int main(int argc, char** argv)
{
    // Write "\n" line ends, also when the output is redirected to a file.
    _setmode(_fileno(stdout), _O_BINARY);

    g_rust = argc > 1 && strcmp(argv[1], "--rust") == 0;
    if (g_rust)
        fputs(kRustPreamble, stdout);

    coreApi();
    upscale();
    frameGeneration();
    denoiser();
    radianceCache();
    macros();
    surfaceFormats();
    resources();
    matrices();
    return 0;
}
