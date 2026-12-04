//! Pixel formats.

use windows::Win32::Graphics::Dxgi::Common::*;

/// A texture or render-target pixel format.
///
/// Names read left to right: channels, bits per channel, then how the bits are
/// interpreted (`Unorm` = 0..1, `Srgb` = 0..1 with sRGB decoding on read,
/// `Float`, `Uint`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[allow(missing_docs)]
pub enum Format {
    R8Unorm,
    Rg8Unorm,
    Rgba8Unorm,
    Rgba8Srgb,
    Bgra8Unorm,
    R16Unorm,
    R16Float,
    Rg16Unorm,
    Rg16Float,
    Rgba16Unorm,
    Rgba16Float,
    R32Float,
    R32Uint,
    Rg32Float,
    Rg32Uint,
    Rgba32Float,
    R11G11B10Float,
    R10G10B10A2Unorm,
    /// 32-bit floating-point depth. Readable in shaders as a single float.
    D32Float,
    Bc1Unorm,
    Bc1Srgb,
    Bc3Unorm,
    Bc3Srgb,
    Bc4Unorm,
    Bc5Unorm,
    Bc6hUfloat,
    Bc7Unorm,
    Bc7Srgb,
}

impl Format {
    /// The DXGI format used for render-target, depth and unordered-access views.
    pub(crate) fn dxgi(self) -> DXGI_FORMAT {
        match self {
            Format::R8Unorm => DXGI_FORMAT_R8_UNORM,
            Format::Rg8Unorm => DXGI_FORMAT_R8G8_UNORM,
            Format::Rgba8Unorm => DXGI_FORMAT_R8G8B8A8_UNORM,
            Format::Rgba8Srgb => DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
            Format::Bgra8Unorm => DXGI_FORMAT_B8G8R8A8_UNORM,
            Format::R16Unorm => DXGI_FORMAT_R16_UNORM,
            Format::R16Float => DXGI_FORMAT_R16_FLOAT,
            Format::Rg16Unorm => DXGI_FORMAT_R16G16_UNORM,
            Format::Rg16Float => DXGI_FORMAT_R16G16_FLOAT,
            Format::Rgba16Unorm => DXGI_FORMAT_R16G16B16A16_UNORM,
            Format::Rgba16Float => DXGI_FORMAT_R16G16B16A16_FLOAT,
            Format::R32Float => DXGI_FORMAT_R32_FLOAT,
            Format::R32Uint => DXGI_FORMAT_R32_UINT,
            Format::Rg32Float => DXGI_FORMAT_R32G32_FLOAT,
            Format::Rg32Uint => DXGI_FORMAT_R32G32_UINT,
            Format::Rgba32Float => DXGI_FORMAT_R32G32B32A32_FLOAT,
            Format::R11G11B10Float => DXGI_FORMAT_R11G11B10_FLOAT,
            Format::R10G10B10A2Unorm => DXGI_FORMAT_R10G10B10A2_UNORM,
            Format::D32Float => DXGI_FORMAT_D32_FLOAT,
            Format::Bc1Unorm => DXGI_FORMAT_BC1_UNORM,
            Format::Bc1Srgb => DXGI_FORMAT_BC1_UNORM_SRGB,
            Format::Bc3Unorm => DXGI_FORMAT_BC3_UNORM,
            Format::Bc3Srgb => DXGI_FORMAT_BC3_UNORM_SRGB,
            Format::Bc4Unorm => DXGI_FORMAT_BC4_UNORM,
            Format::Bc5Unorm => DXGI_FORMAT_BC5_UNORM,
            Format::Bc6hUfloat => DXGI_FORMAT_BC6H_UF16,
            Format::Bc7Unorm => DXGI_FORMAT_BC7_UNORM,
            Format::Bc7Srgb => DXGI_FORMAT_BC7_UNORM_SRGB,
        }
    }

    /// The format the resource itself is created with. Depth textures are created
    /// typeless so they can be both a depth target and a shader input.
    pub(crate) fn dxgi_resource(self) -> DXGI_FORMAT {
        match self {
            Format::D32Float => DXGI_FORMAT_R32_TYPELESS,
            other => other.dxgi(),
        }
    }

    /// The format used when a shader reads the texture.
    pub(crate) fn dxgi_srv(self) -> DXGI_FORMAT {
        match self {
            Format::D32Float => DXGI_FORMAT_R32_FLOAT,
            other => other.dxgi(),
        }
    }

    /// The format used for unordered-access (compute write) views. sRGB formats
    /// are written through their linear twin.
    pub(crate) fn dxgi_uav(self) -> DXGI_FORMAT {
        match self {
            Format::Rgba8Srgb => DXGI_FORMAT_R8G8B8A8_UNORM,
            other => other.dxgi_srv(),
        }
    }

    /// Whether this is a depth format.
    pub fn is_depth(self) -> bool {
        matches!(self, Format::D32Float)
    }

    /// Whether this is a block-compressed (BC) format.
    pub fn is_compressed(self) -> bool {
        self.block_bytes().is_some()
    }

    /// Bytes per 4x4 block for block-compressed formats.
    fn block_bytes(self) -> Option<u32> {
        match self {
            Format::Bc1Unorm | Format::Bc1Srgb | Format::Bc4Unorm => Some(8),
            Format::Bc3Unorm
            | Format::Bc3Srgb
            | Format::Bc5Unorm
            | Format::Bc6hUfloat
            | Format::Bc7Unorm
            | Format::Bc7Srgb => Some(16),
            _ => None,
        }
    }

    /// Bytes per pixel for uncompressed formats, `None` for compressed ones.
    pub fn bytes_per_pixel(self) -> Option<u32> {
        Some(match self {
            Format::R8Unorm => 1,
            Format::Rg8Unorm | Format::R16Unorm | Format::R16Float => 2,
            Format::Rgba8Unorm
            | Format::Rgba8Srgb
            | Format::Bgra8Unorm
            | Format::Rg16Unorm
            | Format::Rg16Float
            | Format::R32Float
            | Format::R32Uint
            | Format::R11G11B10Float
            | Format::R10G10B10A2Unorm
            | Format::D32Float => 4,
            Format::Rgba16Unorm | Format::Rgba16Float | Format::Rg32Float | Format::Rg32Uint => 8,
            Format::Rgba32Float => 16,
            _ => return None,
        })
    }

    /// The size in bytes of one tightly packed mip level of `width` x `height`
    /// pixels, and the size of one row (of pixels, or of blocks for compressed
    /// formats).
    pub fn level_size(self, width: u32, height: u32) -> (usize, usize) {
        if let Some(block) = self.block_bytes() {
            let row = width.div_ceil(4) as usize * block as usize;
            (row * height.div_ceil(4) as usize, row)
        } else {
            let row = width as usize * self.bytes_per_pixel().unwrap_or(4) as usize;
            (row * height as usize, row)
        }
    }

    /// The number of data rows in a mip level of the given height.
    pub(crate) fn row_count(self, height: u32) -> u32 {
        if self.is_compressed() { height.div_ceil(4) } else { height }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn level_sizes() {
        assert_eq!(Format::Rgba8Unorm.level_size(4, 2), (32, 16));
        assert_eq!(Format::Rgba16Float.level_size(3, 1), (24, 24));
        assert_eq!(Format::Bc7Unorm.level_size(5, 5), (64, 32));
        assert_eq!(Format::Bc1Unorm.level_size(1, 1), (8, 8));
        assert_eq!(Format::Bc7Unorm.row_count(5), 2);
    }

    #[test]
    fn depth_is_typeless_resource_and_float_srv() {
        assert_eq!(Format::D32Float.dxgi_resource(), DXGI_FORMAT_R32_TYPELESS);
        assert_eq!(Format::D32Float.dxgi_srv(), DXGI_FORMAT_R32_FLOAT);
        assert!(Format::D32Float.is_depth());
    }
}
