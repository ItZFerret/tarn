//! The overlay UI: draws what [`egui`] laid out over the finished frame.
//!
//! The application runs egui itself (handling input with `egui-winit`, for
//! example) and hands the tessellated result to
//! [`Renderer::render_overlay`](crate::Renderer::render_overlay) after
//! [`Renderer::render`](crate::Renderer::render). This module keeps egui's
//! textures (the font atlas and any images) on the GPU and draws its
//! triangles with one draw per mesh, clipped to the mesh's rectangle.
//! Shader: `shaders/post/overlay.hlsl`.

use std::collections::HashMap;

use bytemuck::{Pod, Zeroable};
use egui::epaint::{ImageData, Primitive};
use egui::{ClippedPrimitive, TextureId, TexturesDelta};
use tarn_core::{Handle, Result};
use tarn_rhi::*;

use crate::pipelines::{PipelineId, Pipelines, RasterDesc};
use crate::renderer::HdrOutput;

/// Mirrors `OverlayVertex` in `shaders/post/overlay.hlsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct OverlayVertex {
    position: [f32; 2],
    uv: [f32; 2],
    color: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Pass {
    screen: [f32; 2],
    paper_white: f32,
    _pad: f32,
}

/// One of egui's textures on the GPU, with a copy of its pixels so that
/// egui's partial updates can be applied and the whole uploaded again.
struct OverlayTexture {
    texture: Handle<Texture>,
    pixels: Vec<u8>,
    width: usize,
}

/// A GPU buffer that grows to fit what is written to it.
struct GrowingBuffer {
    buffer: Option<Handle<Buffer>>,
    capacity: usize,
}

impl GrowingBuffer {
    const fn new() -> Self {
        Self { buffer: None, capacity: 0 }
    }

    /// A buffer with room for at least `data`, with `data` written to its
    /// start.
    fn write<T: Pod>(
        &mut self,
        device: &mut Device,
        name: &str,
        usage: BufferUsage,
        data: &[T],
    ) -> Result<Handle<Buffer>> {
        let buffer = match self.buffer {
            Some(buffer) if self.capacity >= data.len() => buffer,
            old => {
                if let Some(old) = old {
                    device.destroy_buffer(old);
                }
                let capacity = data.len().next_power_of_two().max(1024);
                let stride = size_of::<T>() as u32;
                let (desc, state) = if usage.contains(BufferUsage::INDEX) {
                    let bytes = capacity as u64 * u64::from(stride);
                    (BufferDesc::raw(name, bytes, usage), ResourceState::IndexBuffer)
                } else {
                    let desc = BufferDesc::structured(name, capacity as u64, stride, usage);
                    (desc, ResourceState::ShaderRead)
                };
                let buffer = device.create_buffer(&desc)?;
                device.transition_buffer(buffer, state);
                self.buffer = Some(buffer);
                self.capacity = capacity;
                buffer
            }
        };
        device.write_buffer(buffer, 0, bytemuck::cast_slice(data))?;
        Ok(buffer)
    }
}

/// The overlay's pipelines, textures and buffers.
pub(crate) struct Overlay {
    sdr: PipelineId,
    hdr: PipelineId,
    textures: HashMap<TextureId, OverlayTexture>,
    vertices: GrowingBuffer,
    indices: GrowingBuffer,
}

impl Overlay {
    pub(crate) fn new(device: &mut Device, pipelines: &mut Pipelines) -> Result<Self> {
        let desc = |format, hdr: bool| {
            let mut desc = RasterDesc::fullscreen("post/overlay.hlsl", format);
            desc.blend = BlendMode::PremultipliedAlpha;
            if hdr {
                desc.defines.push(("OVERLAY_HDR".into(), "1".into()));
            }
            desc
        };
        Ok(Self {
            sdr: pipelines.raster(device, desc(Format::Rgba8Unorm, false))?,
            hdr: pipelines.raster(device, desc(Format::R10G10B10A2Unorm, true))?,
            textures: HashMap::new(),
            vertices: GrowingBuffer::new(),
            indices: GrowingBuffer::new(),
        })
    }

    /// Applies egui's texture changes that come before drawing.
    fn update_textures(&mut self, device: &mut Device, delta: &TexturesDelta) -> Result<()> {
        for (id, change) in
            delta.set.iter().flat_map(|(id, changes)| changes.iter().map(move |c| (id, c)))
        {
            let ImageData::Color(image) = &change.image;
            let [width, height] = image.resolution();
            let patch: Vec<u8> = image.pixels().iter().flat_map(|color| color.to_array()).collect();
            let entry = match (change.pos, self.textures.remove(id)) {
                (Some([x, y]), Some(mut entry)) => {
                    // Copy the patch into the kept pixels, row by row.
                    for row in 0..height {
                        let to = ((y + row) * entry.width + x) * 4;
                        let from = row * width * 4;
                        entry.pixels[to..to + width * 4]
                            .copy_from_slice(&patch[from..from + width * 4]);
                    }
                    entry
                }
                (_, old) => {
                    if let Some(old) = old {
                        device.destroy_texture(old.texture);
                    }
                    let texture = device.create_texture(&TextureDesc::new_2d(
                        "overlay texture",
                        width as u32,
                        height as u32,
                        Format::Rgba8Unorm,
                        TextureUsage::SAMPLED | TextureUsage::UPLOADED,
                    ))?;
                    OverlayTexture { texture, pixels: patch, width }
                }
            };
            device.upload_texture(entry.texture, 0, 0, &entry.pixels)?;
            device.transition_texture(entry.texture, ResourceState::ShaderRead);
            self.textures.insert(*id, entry);
        }
        Ok(())
    }

    /// Draws `primitives` over `target` (a back buffer, in the
    /// [`ResourceState::Present`] state afterwards). `pixels_per_point` is
    /// egui's scale; `delta` its texture changes for this frame.
    ///
    /// With `layer` set, `target` is instead a texture of the interface's
    /// own: it is cleared to transparent first and left in the
    /// [`ResourceState::ShaderRead`] state, holding premultiplied alpha.
    pub(crate) fn paint(
        &mut self,
        device: &mut Device,
        pipelines: &Pipelines,
        target: Handle<Texture>,
        (primitives, delta, pixels_per_point): (&[ClippedPrimitive], &TexturesDelta, f32),
        hdr: HdrOutput,
        layer: bool,
    ) -> Result<()> {
        let scope = device.begin_scope("Overlay");
        self.update_textures(device, delta)?;

        // Every mesh's vertices and indices in one buffer each.
        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        let mut draws = Vec::new();
        for clipped in primitives {
            let Primitive::Mesh(mesh) = &clipped.primitive else {
                continue; // (paint callbacks and clears are not supported)
            };
            if mesh.indices.is_empty() || !self.textures.contains_key(&mesh.texture_id) {
                continue;
            }
            draws.push((clipped.clip_rect, mesh.texture_id, vertices.len(), indices.len()));
            vertices.extend(mesh.vertices.iter().map(|vertex| OverlayVertex {
                position: [vertex.pos.x, vertex.pos.y],
                uv: [vertex.uv.x, vertex.uv.y],
                color: u32::from_le_bytes(vertex.color.to_array()),
            }));
            indices.extend_from_slice(&mesh.indices);
        }

        if !draws.is_empty() {
            let vertex_buffer = self.vertices.write(
                device,
                "overlay vertices",
                BufferUsage::SHADER_READ,
                &vertices,
            )?;
            let index_buffer =
                self.indices.write(device, "overlay indices", BufferUsage::INDEX, &indices)?;
            let desc = device.texture_desc(target);
            let (width, height) = (desc.width, desc.height);
            let is_hdr = desc.format == Format::R10G10B10A2Unorm;
            for entry in self.textures.values() {
                device.read_textures(&[entry.texture]);
            }
            let color = if layer { ColorTarget::clear(target) } else { ColorTarget::load(target) };
            device.bind_render_targets(&[color], None);
            device.bind_pipeline(pipelines.get(if is_hdr { self.hdr } else { self.sdr }));
            device.set_pass_constants(&Pass {
                screen: [width as f32 / pixels_per_point, height as f32 / pixels_per_point],
                paper_white: hdr.paper_white,
                _pad: 0.0,
            })?;
            device.bind_index_buffer(index_buffer);
            let vertex_index = device.buffer_srv(vertex_buffer);
            for (i, &(clip, texture_id, first_vertex, first_index)) in draws.iter().enumerate() {
                let end = draws.get(i + 1).map_or(indices.len(), |next| next.3);
                // The clip rectangle in pixels, within the target.
                let x0 = (clip.min.x * pixels_per_point).round().clamp(0.0, width as f32) as u32;
                let y0 = (clip.min.y * pixels_per_point).round().clamp(0.0, height as f32) as u32;
                let x1 = (clip.max.x * pixels_per_point).round().clamp(0.0, width as f32) as u32;
                let y1 = (clip.max.y * pixels_per_point).round().clamp(0.0, height as f32) as u32;
                if x1 <= x0 || y1 <= y0 {
                    continue;
                }
                device.set_scissor(x0, y0, x1 - x0, y1 - y0);
                let texture = device.texture_srv(self.textures[&texture_id].texture);
                device.set_root_constants(&[vertex_index, first_vertex as u32, texture]);
                device.draw_indexed((end - first_index) as u32, first_index as u32, 1);
            }
            device.set_viewport(0, 0, width, height);
        } else if layer {
            // Nothing to draw, but last frame's interface must go.
            device.bind_render_targets(&[ColorTarget::clear(target)], None);
        }
        let state = if layer { ResourceState::ShaderRead } else { ResourceState::Present };
        device.transition_texture(target, state);
        device.end_scope(scope);

        for id in &delta.free {
            if let Some(entry) = self.textures.remove(id) {
                device.destroy_texture(entry.texture);
            }
        }
        Ok(())
    }
}
