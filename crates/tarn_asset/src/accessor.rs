//! Bounds-checked reading of glTF accessors.
//!
//! An accessor describes a typed array inside a binary buffer. Every offset
//! and length in it comes from the file, so each one is checked before use:
//! a truncated or corrupt file gives an error, never a panic.

use std::path::Path;

use gltf::Accessor;
use gltf::accessor::DataType;
use tarn_core::Result;

use crate::asset_error;

/// The elements of one accessor, located and bounds-checked but not yet
/// decoded.
pub(crate) struct Elements<'a> {
    /// The bytes from the first element to the end of the last.
    bytes: &'a [u8],
    /// Distance in bytes from one element to the next.
    stride: usize,
    /// Number of elements.
    count: usize,
    /// Number of components per element (3 for a `VEC3`).
    components: usize,
    data_type: DataType,
    normalized: bool,
}

impl<'a> Elements<'a> {
    /// Locates the data of `accessor` inside `buffers` (one byte slice per
    /// glTF buffer). `gltf` and `what` describe it in error messages.
    pub(crate) fn locate(
        gltf: &Path,
        buffers: &'a [Vec<u8>],
        accessor: &Accessor,
        what: &str,
    ) -> Result<Self> {
        let error = |message: &str| asset_error(gltf, format!("{what}: {message}"));
        if accessor.sparse().is_some() {
            return Err(error("sparse accessors are not supported"));
        }
        let view = accessor.view().ok_or_else(|| error("the accessor has no buffer view"))?;
        let components = accessor.dimensions().multiplicity();
        let element_size = accessor.data_type().size() * components;
        let stride = view.stride().unwrap_or(element_size);
        if stride < element_size {
            return Err(error("the buffer view's stride is smaller than one element"));
        }

        let out_of_bounds = || error("the data lies outside its buffer");
        let buffer = buffers.get(view.buffer().index()).ok_or_else(out_of_bounds)?;
        let view_end = view.offset().checked_add(view.length()).ok_or_else(out_of_bounds)?;
        let view_bytes = buffer.get(view.offset()..view_end).ok_or_else(out_of_bounds)?;

        let count = accessor.count();
        let length = match count.checked_sub(1) {
            None => 0,
            Some(last) => last
                .checked_mul(stride)
                .and_then(|offset| offset.checked_add(element_size))
                .ok_or_else(out_of_bounds)?,
        };
        let end = accessor.offset().checked_add(length).ok_or_else(out_of_bounds)?;
        let bytes = view_bytes.get(accessor.offset()..end).ok_or_else(out_of_bounds)?;

        Ok(Self {
            bytes,
            stride,
            count,
            components,
            data_type: accessor.data_type(),
            normalized: accessor.normalized(),
        })
    }

    /// Number of components per element.
    pub(crate) fn components(&self) -> usize {
        self.components
    }

    /// The bytes of each element in turn.
    fn elements(&self) -> impl Iterator<Item = &'a [u8]> {
        // `locate` made `bytes` end exactly at the end of the last element, so
        // every chunk, including a shorter final one, holds a whole element.
        self.bytes.chunks(self.stride.max(1)).take(self.count)
    }

    /// Decodes the elements as vectors of `N` floats. Integer components are
    /// scaled to 0..1 (or -1..1) if the accessor is marked as normalized.
    ///
    /// The accessor must have at least `N` components per element; check
    /// [`components`](Self::components) first.
    pub(crate) fn floats<const N: usize>(&self) -> Vec<[f32; N]> {
        let size = self.data_type.size();
        let (data_type, normalized) = (self.data_type, self.normalized);
        let component = move |bytes: &[u8]| -> f32 {
            match (data_type, bytes) {
                (DataType::F32, &[a, b, c, d, ..]) => f32::from_le_bytes([a, b, c, d]),
                (DataType::U32, &[a, b, c, d, ..]) => u32::from_le_bytes([a, b, c, d]) as f32,
                (DataType::U16, &[a, b, ..]) => {
                    let value = f32::from(u16::from_le_bytes([a, b]));
                    if normalized { value / 65535.0 } else { value }
                }
                (DataType::I16, &[a, b, ..]) => {
                    let value = f32::from(i16::from_le_bytes([a, b]));
                    if normalized { (value / 32767.0).max(-1.0) } else { value }
                }
                (DataType::U8, &[a, ..]) => {
                    if normalized {
                        f32::from(a) / 255.0
                    } else {
                        f32::from(a)
                    }
                }
                (DataType::I8, &[a, ..]) => {
                    let value = f32::from(a as i8);
                    if normalized { (value / 127.0).max(-1.0) } else { value }
                }
                _ => 0.0,
            }
        };
        self.elements()
            .map(|element| {
                let mut values = [0.0; N];
                for (value, bytes) in values.iter_mut().zip(element.chunks(size)) {
                    *value = component(bytes);
                }
                values
            })
            .collect()
    }

    /// Decodes the elements as vertex indices. Returns `None` unless the
    /// accessor holds unsigned integer scalars.
    pub(crate) fn indices(&self) -> Option<Vec<u32>> {
        if self.components != 1 {
            return None;
        }
        let elements = self.elements();
        match self.data_type {
            DataType::U8 => Some(elements.map(|bytes| u32::from(bytes[0])).collect()),
            DataType::U16 => Some(
                elements.map(|bytes| u32::from(u16::from_le_bytes([bytes[0], bytes[1]]))).collect(),
            ),
            DataType::U32 => Some(
                elements
                    .map(|bytes| u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
                    .collect(),
            ),
            _ => None,
        }
    }
}
