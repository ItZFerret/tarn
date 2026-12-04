//! Resource descriptions: what a texture, buffer or pipeline *is*, independent of
//! the Direct3D objects behind it.

use bitflags::bitflags;

use crate::Format;

bitflags! {
    /// How a texture will be used. Views are created up front for each use.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub struct TextureUsage: u32 {
        /// Readable from shaders.
        const SAMPLED = 1 << 0;
        /// Writable from compute shaders (one view per mip level).
        const STORAGE = 1 << 1;
        /// Usable as a color render target.
        const RENDER_TARGET = 1 << 2;
        /// Usable as a depth target.
        const DEPTH = 1 << 3;
        /// Every mip is written by [`Device::upload_texture`](crate::Device::upload_texture)
        /// before the texture is first read. With only `SAMPLED` besides, the
        /// device may place it in shared heaps whose memory is not zeroed.
        const UPLOADED = 1 << 4;
    }
}

/// The shape of a texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextureKind {
    /// A single 2D image (with mips).
    D2,
    /// `layers` 2D images.
    Array {
        /// Number of array layers.
        layers: u32,
    },
    /// Six square faces.
    Cube,
    /// A volume `depth` slices deep.
    D3 {
        /// Number of slices.
        depth: u32,
    },
}

/// Everything needed to create a texture.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TextureDesc {
    /// Debug name shown in graphics debuggers.
    pub name: String,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Shape.
    pub kind: TextureKind,
    /// Number of mip levels (at least 1).
    pub mips: u32,
    /// Pixel format.
    pub format: Format,
    /// Intended uses.
    pub usage: TextureUsage,
}

impl TextureDesc {
    /// A 2D texture with one mip level.
    pub fn new_2d(
        name: &str,
        width: u32,
        height: u32,
        format: Format,
        usage: TextureUsage,
    ) -> Self {
        Self {
            name: name.to_owned(),
            width: width.max(1),
            height: height.max(1),
            kind: TextureKind::D2,
            mips: 1,
            format,
            usage,
        }
    }

    /// A 3D (volume) texture with one mip level.
    pub fn new_3d(
        name: &str,
        width: u32,
        height: u32,
        depth: u32,
        format: Format,
        usage: TextureUsage,
    ) -> Self {
        Self {
            kind: TextureKind::D3 { depth: depth.max(1) },
            ..Self::new_2d(name, width, height, format, usage)
        }
    }

    /// Sets the number of mip levels.
    pub fn with_mips(mut self, mips: u32) -> Self {
        self.mips = mips.max(1);
        self
    }

    /// The number of mip levels in a full chain down to 1x1.
    pub fn full_mip_count(width: u32, height: u32) -> u32 {
        32 - width.max(height).max(1).leading_zeros()
    }

    /// Width and height of mip level `mip`.
    pub fn mip_size(&self, mip: u32) -> (u32, u32) {
        ((self.width >> mip).max(1), (self.height >> mip).max(1))
    }

    pub(crate) fn depth_or_layers(&self) -> u32 {
        match self.kind {
            TextureKind::D2 => 1,
            TextureKind::Array { layers } => layers,
            TextureKind::Cube => 6,
            TextureKind::D3 { depth } => depth,
        }
    }
}

bitflags! {
    /// How a buffer will be used.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub struct BufferUsage: u32 {
        /// Readable from shaders (as a structured buffer when `stride` is
        /// non-zero, otherwise as a raw byte-address buffer).
        const SHADER_READ = 1 << 0;
        /// Writable from compute shaders.
        const STORAGE = 1 << 1;
        /// Usable as an index buffer.
        const INDEX = 1 << 2;
        /// Holds a ray tracing acceleration structure.
        const ACCELERATION_STRUCTURE = 1 << 3;
        /// Usable as the argument buffer of indirect draws and dispatches.
        const INDIRECT = 1 << 4;
        /// CPU-readable. Such a buffer can only be a copy destination.
        const READBACK = 1 << 5;
    }
}

/// Everything needed to create a buffer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BufferDesc {
    /// Debug name shown in graphics debuggers.
    pub name: String,
    /// Size in bytes.
    pub size: u64,
    /// Element size in bytes for structured buffers; 0 for raw buffers.
    pub stride: u32,
    /// Intended uses.
    pub usage: BufferUsage,
}

impl BufferDesc {
    /// A buffer of `count` elements of `stride` bytes each.
    pub fn structured(name: &str, count: u64, stride: u32, usage: BufferUsage) -> Self {
        Self { name: name.to_owned(), size: count.max(1) * u64::from(stride), stride, usage }
    }

    /// A raw byte buffer.
    pub fn raw(name: &str, size: u64, usage: BufferUsage) -> Self {
        Self { name: name.to_owned(), size: size.max(4), stride: 0, usage }
    }
}

/// The access a resource is currently prepared for. The device tracks the state
/// of every resource and issues the transition when a different one is requested.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResourceState {
    /// No particular access; the state resources are created in.
    Common,
    /// Read by shaders.
    ShaderRead,
    /// Written (or read and written) by compute shaders.
    UnorderedAccess,
    /// Bound as a color render target.
    RenderTarget,
    /// Bound as a writable depth target.
    DepthWrite,
    /// Source of a copy.
    CopySource,
    /// Destination of a copy.
    CopyDest,
    /// Ready to be shown on screen.
    Present,
    /// Bound as an index buffer.
    IndexBuffer,
    /// Used as indirect draw or dispatch arguments.
    IndirectArgument,
    /// Holds a built acceleration structure. Never changes once set.
    AccelerationStructure,
}

/// Which faces are discarded during rasterization.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CullMode {
    /// Draw both sides.
    None,
    /// Discard back faces (counter-clockwise triangles are front-facing).
    #[default]
    Back,
    /// Discard front faces.
    Front,
}

/// Depth testing. Tarn uses reversed depth, so "nearer" is "greater".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DepthMode {
    /// No depth test or write.
    #[default]
    Off,
    /// Pass if nearer or equal; write depth.
    TestAndWrite,
    /// Pass if nearer or equal; do not write depth.
    TestOnly,
    /// Pass only where depth matches exactly; do not write.
    Equal,
}

/// How a pipeline's output is combined with the render target.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BlendMode {
    /// Overwrite.
    #[default]
    Opaque,
    /// `src + dst * (1 - src.a)`: premultiplied alpha.
    PremultipliedAlpha,
    /// `src + dst`.
    Additive,
}

/// Description of a rasterization pipeline.
///
/// There is no vertex layout: shaders fetch vertex data from bindless buffers
/// using the vertex index.
#[derive(Clone, Debug, Default)]
pub struct GraphicsPipelineDesc<'a> {
    /// Debug name.
    pub name: &'a str,
    /// Compiled vertex shader.
    pub vertex_shader: &'a [u8],
    /// Compiled pixel shader. May be empty for depth-only pipelines.
    pub pixel_shader: &'a [u8],
    /// Formats of the color targets, in order.
    pub color_formats: &'a [Format],
    /// Format of the depth target, if any.
    pub depth_format: Option<Format>,
    /// Depth test behavior.
    pub depth: DepthMode,
    /// Face culling.
    pub cull: CullMode,
    /// Blending, applied to every color target.
    pub blend: BlendMode,
}

/// What happens to a render target's previous contents when a pass begins.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LoadOp {
    /// Keep them.
    Load,
    /// Replace them with this color.
    Clear([f32; 4]),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mip_helpers() {
        assert_eq!(TextureDesc::full_mip_count(1, 1), 1);
        assert_eq!(TextureDesc::full_mip_count(256, 64), 9);
        assert_eq!(TextureDesc::full_mip_count(1920, 1080), 11);
        let desc = TextureDesc::new_2d("t", 100, 30, Format::Rgba8Unorm, TextureUsage::SAMPLED)
            .with_mips(7);
        assert_eq!(desc.mip_size(0), (100, 30));
        assert_eq!(desc.mip_size(3), (12, 3));
        assert_eq!(desc.mip_size(6), (1, 1));
    }
}
