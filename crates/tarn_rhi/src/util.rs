//! Small helpers shared by the Direct3D wrappers.

use std::mem::ManuallyDrop;

use tarn_core::Error;
use windows::Win32::Graphics::Direct3D12::*;
use windows::core::{Interface, PCWSTR};

/// Turns a failed Direct3D call into a [`tarn_core::Error`], keeping what was
/// being attempted.
pub(crate) fn device_error(context: &'static str) -> impl FnOnce(windows::core::Error) -> Error {
    move |error| Error::Device(format!("{context}: {error}"))
}

/// A non-owning copy of a COM pointer, in the shape Direct3D descriptor structs
/// want. The copy does not add a reference and is never released.
pub(crate) fn weak<T: Interface>(object: &T) -> ManuallyDrop<Option<T>> {
    // SAFETY: a COM interface wrapper is a single non-null pointer and
    // `Option<T>` of it has the same layout. The result is wrapped in
    // `ManuallyDrop`, so the reference count is left untouched; callers only
    // use it while `object` is alive.
    unsafe { std::mem::transmute_copy(object) }
}

/// A null-terminated UTF-16 copy of `text`.
pub(crate) fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Gives a Direct3D object a name that shows up in debuggers and debug-layer
/// messages.
pub(crate) fn set_name<T: Interface>(object: &T, name: &str) {
    if let Ok(object) = object.cast::<ID3D12Object>() {
        let name = wide(name);
        // SAFETY: `name` is a valid null-terminated UTF-16 string for the
        // duration of the call; Direct3D copies it.
        let _ = unsafe { object.SetName(PCWSTR(name.as_ptr())) };
    }
}

/// Heap properties for a committed resource of the given heap type.
pub(crate) fn heap_properties(kind: D3D12_HEAP_TYPE) -> D3D12_HEAP_PROPERTIES {
    D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() }
}

/// A resource description for a plain buffer of `size` bytes.
pub(crate) fn buffer_resource_desc(size: u64, flags: D3D12_RESOURCE_FLAGS) -> D3D12_RESOURCE_DESC {
    D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: size,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: flags,
        ..Default::default()
    }
}

/// A state-transition barrier for a whole resource.
pub(crate) fn transition_barrier(
    resource: &ID3D12Resource,
    before: D3D12_RESOURCE_STATES,
    after: D3D12_RESOURCE_STATES,
) -> D3D12_RESOURCE_BARRIER {
    D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            Transition: ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                pResource: weak(resource),
                Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                StateBefore: before,
                StateAfter: after,
            }),
        },
    }
}

/// A barrier that makes earlier unordered-access writes visible to later ones.
pub(crate) fn uav_barrier(resource: &ID3D12Resource) -> D3D12_RESOURCE_BARRIER {
    D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            UAV: ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER { pResource: weak(resource) }),
        },
    }
}
