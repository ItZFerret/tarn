//! Recording: state transitions, render targets, draws, dispatches and copies.

use std::ffi::c_void;

use tarn_core::{Handle, Result};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use crate::device::{Buffer, Device, Pipeline, Texture};
use crate::pipeline::ROOT_CONSTANT_COUNT;
use crate::resource::*;
use crate::timers::{GpuScope, GpuTiming};
use crate::util::*;

fn d3d_state(state: ResourceState) -> D3D12_RESOURCE_STATES {
    match state {
        ResourceState::Common => D3D12_RESOURCE_STATE_COMMON,
        ResourceState::ShaderRead => D3D12_RESOURCE_STATE_ALL_SHADER_RESOURCE,
        ResourceState::UnorderedAccess => D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        ResourceState::RenderTarget => D3D12_RESOURCE_STATE_RENDER_TARGET,
        ResourceState::DepthWrite => D3D12_RESOURCE_STATE_DEPTH_WRITE,
        ResourceState::CopySource => D3D12_RESOURCE_STATE_COPY_SOURCE,
        ResourceState::CopyDest => D3D12_RESOURCE_STATE_COPY_DEST,
        ResourceState::Present => D3D12_RESOURCE_STATE_PRESENT,
        ResourceState::IndexBuffer => D3D12_RESOURCE_STATE_INDEX_BUFFER,
        ResourceState::IndirectArgument => D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT,
        ResourceState::AccelerationStructure => {
            D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE
        }
    }
}

/// A color render target and what to do with its previous contents.
#[derive(Clone, Copy, Debug)]
pub struct ColorTarget {
    /// The texture to render into (mip level 0).
    pub texture: Handle<Texture>,
    /// Whether to keep or clear its contents.
    pub load: LoadOp,
}

impl ColorTarget {
    /// Renders over the existing contents.
    pub fn load(texture: Handle<Texture>) -> Self {
        Self { texture, load: LoadOp::Load }
    }

    /// Clears to transparent black first.
    pub fn clear(texture: Handle<Texture>) -> Self {
        Self { texture, load: LoadOp::Clear([0.0; 4]) }
    }
}

/// A depth target and whether to clear it.
#[derive(Clone, Copy, Debug)]
pub struct DepthTarget {
    /// The depth texture.
    pub texture: Handle<Texture>,
    /// Clear to "infinitely far" (0.0 with reversed depth) before rendering.
    pub clear: bool,
}

impl Device {
    // ---------------------------------------------------------------------
    // Recording: resource states
    // ---------------------------------------------------------------------

    /// Prepares a texture for a kind of access. Does nothing if it is already
    /// in that state, except for [`ResourceState::UnorderedAccess`], where it
    /// makes earlier writes visible to the next pass.
    pub fn transition_texture(&mut self, texture: Handle<Texture>, state: ResourceState) {
        self.transition_texture_raw(texture, d3d_state(state));
    }

    pub(crate) fn transition_texture_raw(
        &mut self,
        texture: Handle<Texture>,
        state: D3D12_RESOURCE_STATES,
    ) {
        let entry =
            self.textures.get_mut(texture).expect("texture handle is stale or was never valid");
        let barrier = if entry.state != state {
            transition_barrier(&entry.resource, entry.state, state)
        } else if state == D3D12_RESOURCE_STATE_UNORDERED_ACCESS {
            uav_barrier(&entry.resource)
        } else {
            return;
        };
        entry.state = state;
        // SAFETY: the barrier refers to a live resource and its tracked state.
        unsafe { self.list.ResourceBarrier(&[barrier]) };
    }

    /// Prepares a buffer for a kind of access. See
    /// [`transition_texture`](Device::transition_texture).
    ///
    /// For buffers, [`ResourceState::ShaderRead`] also allows every other
    /// read-only use the buffer was created for (index buffer, indirect
    /// arguments), so a mesh's index buffer can be rasterized and ray traced
    /// in the same frame without transitions.
    pub fn transition_buffer(&mut self, buffer: Handle<Buffer>, state: ResourceState) {
        let mut raw = d3d_state(state);
        if state == ResourceState::ShaderRead {
            let usage = self.buffer(buffer).desc.usage;
            if usage.contains(BufferUsage::INDEX) {
                raw |= D3D12_RESOURCE_STATE_INDEX_BUFFER;
            }
            if usage.contains(BufferUsage::INDIRECT) {
                raw |= D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT;
            }
        }
        self.transition_buffer_raw(buffer, raw);
    }

    pub(crate) fn transition_buffer_raw(
        &mut self,
        buffer: Handle<Buffer>,
        state: D3D12_RESOURCE_STATES,
    ) {
        let entry =
            self.buffers.get_mut(buffer).expect("buffer handle is stale or was never valid");
        // Readback buffers and acceleration structures have one fixed state.
        if entry.desc.usage.intersects(BufferUsage::READBACK | BufferUsage::ACCELERATION_STRUCTURE)
        {
            return;
        }
        let barrier = if entry.state != state {
            transition_barrier(&entry.resource, entry.state, state)
        } else if state == D3D12_RESOURCE_STATE_UNORDERED_ACCESS {
            uav_barrier(&entry.resource)
        } else {
            return;
        };
        entry.state = state;
        // SAFETY: the barrier refers to a live resource and its tracked state.
        unsafe { self.list.ResourceBarrier(&[barrier]) };
    }

    /// Transitions several textures to [`ResourceState::ShaderRead`].
    pub fn read_textures(&mut self, textures: &[Handle<Texture>]) {
        for &texture in textures {
            self.transition_texture(texture, ResourceState::ShaderRead);
        }
    }

    /// Transitions several textures to [`ResourceState::UnorderedAccess`].
    pub fn write_textures(&mut self, textures: &[Handle<Texture>]) {
        for &texture in textures {
            self.transition_texture(texture, ResourceState::UnorderedAccess);
        }
    }

    // ---------------------------------------------------------------------
    // Recording: constants
    // ---------------------------------------------------------------------

    /// Sets the root constants (`b0`): up to [`ROOT_CONSTANT_COUNT`] 32-bit
    /// values that are cheap to change per draw or dispatch.
    pub fn set_root_constants(&mut self, values: &[u32]) {
        assert!(values.len() <= ROOT_CONSTANT_COUNT, "at most 8 root constants");
        let count = values.len() as u32;
        let data = values.as_ptr().cast::<c_void>();
        // SAFETY: `data` points at `count` 32-bit values that are copied
        // during the call.
        unsafe {
            self.list.SetGraphicsRoot32BitConstants(0, count, data, 0);
            self.list.SetComputeRoot32BitConstants(0, count, data, 0);
        }
    }

    /// Copies `bytes` into per-frame memory and returns its GPU address.
    fn upload_constants(&mut self, bytes: &[u8]) -> Result<u64> {
        let size = (bytes.len() as u64).next_multiple_of(256);
        let alloc = self.upload_alloc(size, 256)?;
        // SAFETY: the allocation holds at least `bytes.len()` bytes.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), alloc.ptr, bytes.len()) };
        Ok(alloc.gpu_address)
    }

    /// Sets the frame constants (`b1`), visible to every pass until the frame
    /// is submitted.
    pub fn set_frame_constants<T: bytemuck::NoUninit>(&mut self, constants: &T) -> Result<()> {
        self.frame_constants = self.upload_constants(bytemuck::bytes_of(constants))?;
        // SAFETY: the address refers to upload memory that lives for the frame.
        unsafe {
            self.list.SetGraphicsRootConstantBufferView(1, self.frame_constants);
            self.list.SetComputeRootConstantBufferView(1, self.frame_constants);
        }
        Ok(())
    }

    /// Sets the pass constants (`b2`), replacing the previous ones.
    pub fn set_pass_constants<T: bytemuck::NoUninit>(&mut self, constants: &T) -> Result<()> {
        self.pass_constants = self.upload_constants(bytemuck::bytes_of(constants))?;
        self.pass_constants_len = size_of::<T>() as u32;
        // SAFETY: the address refers to upload memory that lives for the frame.
        unsafe {
            self.list.SetGraphicsRootConstantBufferView(2, self.pass_constants);
            self.list.SetComputeRootConstantBufferView(2, self.pass_constants);
        }
        Ok(())
    }

    // ---------------------------------------------------------------------
    // Recording: rasterization
    // ---------------------------------------------------------------------

    /// Binds render targets, transitioning them as needed, clearing those that
    /// ask for it, and setting the viewport to cover them.
    pub fn bind_render_targets(&mut self, colors: &[ColorTarget], depth: Option<DepthTarget>) {
        assert!(colors.len() <= 8, "at most 8 color targets");
        let mut handles = [D3D12_CPU_DESCRIPTOR_HANDLE::default(); 8];
        let mut size = None;
        for (slot, color) in handles.iter_mut().zip(colors) {
            self.transition_texture(color.texture, ResourceState::RenderTarget);
            let entry = self.texture(color.texture);
            let index = entry
                .rtv
                .unwrap_or_else(|| panic!("texture '{}' is not a RENDER_TARGET", entry.desc.name));
            *slot = self.rtvs.cpu(index);
            size = Some((entry.desc.width, entry.desc.height));
            if let LoadOp::Clear(value) = color.load {
                // SAFETY: the view was created for this live texture.
                unsafe { self.list.ClearRenderTargetView(*slot, &value, None) };
            }
        }
        let mut depth_handle = D3D12_CPU_DESCRIPTOR_HANDLE::default();
        if let Some(depth) = depth {
            self.transition_texture(depth.texture, ResourceState::DepthWrite);
            let entry = self.texture(depth.texture);
            let index = entry
                .dsv
                .unwrap_or_else(|| panic!("texture '{}' is not a DEPTH target", entry.desc.name));
            depth_handle = self.dsvs.cpu(index);
            size = Some((entry.desc.width, entry.desc.height));
            if depth.clear {
                // SAFETY: the view was created for this live texture.
                unsafe {
                    self.list.ClearDepthStencilView(
                        depth_handle,
                        D3D12_CLEAR_FLAG_DEPTH,
                        0.0,
                        0,
                        None,
                    );
                }
            }
        }
        // SAFETY: the handle array holds `colors.len()` valid views and lives
        // across the call.
        unsafe {
            self.list.OMSetRenderTargets(
                colors.len() as u32,
                (!colors.is_empty()).then_some(handles.as_ptr()),
                false,
                depth.is_some().then_some(&depth_handle as *const _),
            );
        }
        if let Some((width, height)) = size {
            self.set_viewport(0, 0, width, height);
        }
    }

    /// Sets the viewport and scissor rectangle, in pixels.
    pub fn set_viewport(&mut self, x: u32, y: u32, width: u32, height: u32) {
        let viewport = D3D12_VIEWPORT {
            TopLeftX: x as f32,
            TopLeftY: y as f32,
            Width: width as f32,
            Height: height as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        };
        let scissor = RECT {
            left: x as i32,
            top: y as i32,
            right: (x + width) as i32,
            bottom: (y + height) as i32,
        };
        // SAFETY: plain state-setting calls on the open list.
        unsafe {
            self.list.RSSetViewports(&[viewport]);
            self.list.RSSetScissorRects(&[scissor]);
        }
    }

    /// Limits drawing to a rectangle of the render target, in pixels, until
    /// the next [`set_viewport`](Device::set_viewport) or
    /// [`bind_render_targets`](Device::bind_render_targets).
    pub fn set_scissor(&mut self, x: u32, y: u32, width: u32, height: u32) {
        let scissor = RECT {
            left: x as i32,
            top: y as i32,
            right: (x + width) as i32,
            bottom: (y + height) as i32,
        };
        // SAFETY: plain state-setting call on the open list.
        unsafe { self.list.RSSetScissorRects(&[scissor]) };
    }

    /// Selects the pipeline used by the following draws.
    pub fn bind_pipeline(&mut self, pipeline: Handle<Pipeline>) {
        let entry =
            self.pipelines.get(pipeline).expect("pipeline handle is stale or was never valid");
        // SAFETY: the pipeline is live.
        unsafe { self.list.SetPipelineState(&entry.state) };
        self.bound_pipeline = Some(pipeline);
    }

    /// Whether the bound pipeline's shaders get all the pass constants they
    /// read (see [`expect_pass_constants`](Device::expect_pass_constants)).
    /// Logs an error the first time a pipeline does not.
    fn pass_constants_fit(&mut self) -> bool {
        let Some(pipeline) = self.bound_pipeline else {
            return true;
        };
        let Some(entry) = self.pipelines.get(pipeline) else {
            return true;
        };
        // Constant buffers are read in 16-byte registers; a struct whose
        // last register is only partly filled is still complete.
        let given = self.pass_constants_len.next_multiple_of(16);
        if entry.pass_constants <= given {
            return true;
        }
        if self.reported_pipelines.insert(pipeline) {
            tracing::error!(
                pipeline = %entry.name,
                shader_reads = entry.pass_constants,
                program_sets = self.pass_constants_len,
                "skipping a pass: its shader reads more pass constants than the program sets                  (the shader on disk is newer than this build; rebuild)"
            );
        }
        false
    }

    /// Draws `vertices` vertices, `instances` times. Shaders fetch vertex data
    /// themselves, indexed by `SV_VertexID` and `SV_InstanceID`.
    pub fn draw(&mut self, vertices: u32, instances: u32) {
        if !self.pass_constants_fit() {
            return;
        }
        // SAFETY: plain draw on the open list.
        unsafe { self.list.DrawInstanced(vertices, instances, 0, 0) };
    }

    /// Selects the index buffer (32-bit indices) for
    /// [`draw_indexed`](Device::draw_indexed). The buffer must be in the
    /// [`ResourceState::IndexBuffer`] or [`ResourceState::ShaderRead`] state.
    pub fn bind_index_buffer(&mut self, buffer: Handle<Buffer>) {
        let entry = self.buffer(buffer);
        let view = D3D12_INDEX_BUFFER_VIEW {
            BufferLocation: entry.gpu_address,
            SizeInBytes: entry.desc.size as u32,
            Format: DXGI_FORMAT_R32_UINT,
        };
        // SAFETY: the view describes a live buffer.
        unsafe { self.list.IASetIndexBuffer(Some(&view)) };
    }

    /// Draws `indices` indices starting at `first_index` of the bound index
    /// buffer, `instances` times. `SV_VertexID` is the index value itself.
    pub fn draw_indexed(&mut self, indices: u32, first_index: u32, instances: u32) {
        if !self.pass_constants_fit() {
            return;
        }
        // SAFETY: plain draw on the open list.
        unsafe { self.list.DrawIndexedInstanced(indices, instances, first_index, 0, 0) };
    }

    // ---------------------------------------------------------------------
    // Recording: compute and copies
    // ---------------------------------------------------------------------

    /// Runs a compute pipeline over `groups` thread groups.
    pub fn dispatch(&mut self, pipeline: Handle<Pipeline>, groups: [u32; 3]) {
        self.bind_pipeline(pipeline);
        if !self.pass_constants_fit() {
            return;
        }
        // SAFETY: plain dispatch on the open list.
        unsafe { self.list.Dispatch(groups[0].max(1), groups[1].max(1), groups[2].max(1)) };
    }

    /// Runs a compute pipeline with enough `group_size` x `group_size` thread
    /// groups to cover `width` x `height` pixels.
    pub fn dispatch_2d(
        &mut self,
        pipeline: Handle<Pipeline>,
        width: u32,
        height: u32,
        group_size: u32,
    ) {
        self.dispatch(pipeline, [width.div_ceil(group_size), height.div_ceil(group_size), 1]);
    }

    /// Copies the whole of `source` into `dest`. Both must have the same size,
    /// format and mip count.
    pub fn copy_texture(&mut self, source: Handle<Texture>, dest: Handle<Texture>) {
        self.transition_texture(source, ResourceState::CopySource);
        self.transition_texture(dest, ResourceState::CopyDest);
        // SAFETY: both textures are live and in the copy states just set.
        unsafe {
            self.list.CopyResource(&self.texture(dest).resource, &self.texture(source).resource);
        }
    }

    /// Copies `size` bytes between buffers.
    pub fn copy_buffer(
        &mut self,
        source: Handle<Buffer>,
        source_offset: u64,
        dest: Handle<Buffer>,
        dest_offset: u64,
        size: u64,
    ) {
        let (source_state, dest_state) = (self.buffer(source).state, self.buffer(dest).state);
        self.transition_buffer_raw(source, D3D12_RESOURCE_STATE_COPY_SOURCE);
        self.transition_buffer_raw(dest, D3D12_RESOURCE_STATE_COPY_DEST);
        // SAFETY: both buffers are live; Direct3D validates the ranges.
        unsafe {
            self.list.CopyBufferRegion(
                &self.buffer(dest).resource,
                dest_offset,
                &self.buffer(source).resource,
                source_offset,
                size,
            );
        }
        self.transition_buffer_raw(source, source_state);
        self.transition_buffer_raw(dest, dest_state);
    }

    // ---------------------------------------------------------------------
    // Recording: profiling
    // ---------------------------------------------------------------------

    /// Opens a named GPU scope: a marker visible in graphics debuggers and a
    /// timer whose result appears in [`gpu_timings`](Device::gpu_timings) a
    /// couple of frames later.
    pub fn begin_scope(&mut self, name: &'static str) -> GpuScope {
        // PIX event encoding 1 is a null-terminated ANSI string.
        let mut text = name.as_bytes().to_vec();
        text.push(0);
        // SAFETY: `text` is a null-terminated string of the given size.
        unsafe { self.list.BeginEvent(1, Some(text.as_ptr().cast()), text.len() as u32) };
        self.timers.begin(&self.list, self.current_slot(), name)
    }

    /// Closes a scope opened by [`begin_scope`](Device::begin_scope).
    pub fn end_scope(&mut self, scope: GpuScope) {
        let slot = self.current_slot();
        self.timers.end(&self.list, slot, scope);
        // SAFETY: matches the BeginEvent in `begin_scope`.
        unsafe { self.list.EndEvent() };
    }

    /// GPU times of the scopes in the most recent frame the GPU has finished,
    /// in the order they were opened.
    pub fn gpu_timings(&self) -> &[GpuTiming] {
        &self.timers.results
    }
}
