//! Ray tracing acceleration structures.
//!
//! Geometry lives in bottom-level structures (one per mesh, built once) and a
//! top-level structure places instances of them in the world (rebuilt whenever
//! the scene changes). Shaders trace against the top-level structure with
//! inline ray queries.

use tarn_core::{Handle, Result};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use crate::device::{Buffer, Device};
use crate::resource::*;

/// The triangles of one bottom-level acceleration structure.
#[derive(Clone, Copy, Debug)]
pub struct BlasGeometry {
    /// Buffer whose elements start with a three-float position. Must be in
    /// the [`ResourceState::ShaderRead`] state.
    pub vertex_buffer: Handle<Buffer>,
    /// Number of vertices.
    pub vertex_count: u32,
    /// Bytes from one vertex to the next.
    pub vertex_stride: u32,
    /// Buffer of 32-bit indices, in the [`ResourceState::ShaderRead`] state.
    pub index_buffer: Handle<Buffer>,
    /// Number of indices (three per triangle).
    pub index_count: u32,
    /// Opaque geometry is hit without consulting the shader. Instances can
    /// override this (see [`TlasInstance::opaque`]).
    pub opaque: bool,
}

/// One instance in a top-level acceleration structure.
#[derive(Clone, Copy, Debug)]
pub struct TlasInstance {
    /// Rows of the 3x4 object-to-world matrix.
    pub transform: [[f32; 4]; 3],
    /// A 24-bit value shaders read back with `CommittedInstanceID()`.
    pub id: u32,
    /// Rays only hit instances whose mask shares a bit with the ray's mask.
    pub mask: u8,
    /// The bottom-level structure to place.
    pub blas: Handle<Buffer>,
    /// Whether rays may accept hits on this instance without asking the
    /// shader. Clear it for alpha-tested materials, so ray queries see each
    /// candidate hit and can test its opacity.
    pub opaque: bool,
}

/// A top-level acceleration structure that can be rebuilt in place.
#[derive(Debug)]
pub struct Tlas {
    buffer: Handle<Buffer>,
    scratch: Handle<Buffer>,
    capacity: u32,
}

impl Tlas {
    /// The buffer holding the structure. Its [`Device::buffer_srv`] index is
    /// what shaders use as a `RaytracingAccelerationStructure`.
    pub fn buffer(&self) -> Handle<Buffer> {
        self.buffer
    }
}

impl Device {
    fn prebuild_info(
        &self,
        inputs: &D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS,
    ) -> D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO {
        let mut info = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default();
        // SAFETY: `inputs` and the geometry it points at are live for the call.
        unsafe { self.device.GetRaytracingAccelerationStructurePrebuildInfo(inputs, &mut info) };
        info
    }

    /// Builds a bottom-level acceleration structure for a mesh and returns the
    /// buffer that holds it. The build is recorded into the current frame.
    pub fn build_blas(&mut self, name: &str, geometry: &BlasGeometry) -> Result<Handle<Buffer>> {
        let geometry_desc = D3D12_RAYTRACING_GEOMETRY_DESC {
            Type: D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES,
            Flags: if geometry.opaque {
                D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE
            } else {
                D3D12_RAYTRACING_GEOMETRY_FLAG_NONE
            },
            Anonymous: D3D12_RAYTRACING_GEOMETRY_DESC_0 {
                Triangles: D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC {
                    Transform3x4: 0,
                    IndexFormat: DXGI_FORMAT_R32_UINT,
                    VertexFormat: DXGI_FORMAT_R32G32B32_FLOAT,
                    IndexCount: geometry.index_count,
                    VertexCount: geometry.vertex_count,
                    IndexBuffer: self.buffer(geometry.index_buffer).gpu_address,
                    VertexBuffer: D3D12_GPU_VIRTUAL_ADDRESS_AND_STRIDE {
                        StartAddress: self.buffer(geometry.vertex_buffer).gpu_address,
                        StrideInBytes: u64::from(geometry.vertex_stride),
                    },
                },
            },
        };
        let inputs = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
            Type: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_BOTTOM_LEVEL,
            Flags: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_PREFER_FAST_TRACE,
            NumDescs: 1,
            DescsLayout: D3D12_ELEMENTS_LAYOUT_ARRAY,
            Anonymous: D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 {
                pGeometryDescs: &geometry_desc,
            },
        };
        let info = self.prebuild_info(&inputs);
        let blas = self.create_buffer(&BufferDesc::raw(
            name,
            info.ResultDataMaxSizeInBytes,
            BufferUsage::ACCELERATION_STRUCTURE,
        ))?;
        let scratch = self.create_buffer(&BufferDesc::raw(
            "blas scratch",
            info.ScratchDataSizeInBytes,
            BufferUsage::STORAGE,
        ))?;
        self.transition_buffer(scratch, ResourceState::UnorderedAccess);
        let build = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
            DestAccelerationStructureData: self.buffer(blas).gpu_address,
            Inputs: inputs,
            SourceAccelerationStructureData: 0,
            ScratchAccelerationStructureData: self.buffer(scratch).gpu_address,
        };
        // SAFETY: every address refers to a live buffer of sufficient size
        // (sizes come from the prebuild query), and `geometry_desc` outlives
        // the call.
        unsafe { self.list.BuildRaytracingAccelerationStructure(&build, None) };
        self.destroy_buffer(scratch);
        Ok(blas)
    }

    fn tlas_inputs(
        count: u32,
        instances: u64,
    ) -> D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
        D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
            Type: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL,
            Flags: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_PREFER_FAST_TRACE,
            NumDescs: count,
            DescsLayout: D3D12_ELEMENTS_LAYOUT_ARRAY,
            Anonymous: D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 {
                InstanceDescs: instances,
            },
        }
    }

    /// Creates an empty top-level acceleration structure with room for
    /// `capacity` instances. It grows automatically if more are built into it.
    pub fn create_tlas(&mut self, capacity: u32) -> Result<Tlas> {
        let capacity = capacity.max(1);
        let info = self.prebuild_info(&Self::tlas_inputs(capacity, 0));
        let buffer = self.create_buffer(&BufferDesc::raw(
            "tlas",
            info.ResultDataMaxSizeInBytes,
            BufferUsage::ACCELERATION_STRUCTURE,
        ))?;
        let scratch = self.create_buffer(&BufferDesc::raw(
            "tlas scratch",
            info.ScratchDataSizeInBytes,
            BufferUsage::STORAGE,
        ))?;
        self.transition_buffer(scratch, ResourceState::UnorderedAccess);
        Ok(Tlas { buffer, scratch, capacity })
    }

    /// Rebuilds a top-level acceleration structure from a list of instances.
    ///
    /// If the list has outgrown the structure it is recreated, which changes
    /// its [`Tlas::buffer`] (and therefore its bindless index).
    pub fn build_tlas(&mut self, tlas: &mut Tlas, instances: &[TlasInstance]) -> Result<()> {
        let count = instances.len() as u32;
        if count > tlas.capacity {
            self.destroy_tlas(tlas);
            *tlas = self.create_tlas(count.next_power_of_two())?;
        }
        let stride = size_of::<D3D12_RAYTRACING_INSTANCE_DESC>();
        let upload = self.upload_alloc(
            (instances.len().max(1) * stride) as u64,
            D3D12_RAYTRACING_INSTANCE_DESCS_BYTE_ALIGNMENT as u64,
        )?;
        for (index, instance) in instances.iter().enumerate() {
            let mut transform = [0.0f32; 12];
            for (row, values) in instance.transform.iter().enumerate() {
                transform[row * 4..row * 4 + 4].copy_from_slice(values);
            }
            let desc = D3D12_RAYTRACING_INSTANCE_DESC {
                Transform: transform,
                // InstanceID : 24, InstanceMask : 8
                _bitfield1: (instance.id & 0x00ff_ffff) | (u32::from(instance.mask) << 24),
                // InstanceContributionToHitGroupIndex : 24, Flags : 8
                _bitfield2: if instance.opaque {
                    0
                } else {
                    (D3D12_RAYTRACING_INSTANCE_FLAG_FORCE_NON_OPAQUE.0 as u32) << 24
                },
                AccelerationStructure: self.buffer(instance.blas).gpu_address,
            };
            // SAFETY: the upload allocation holds `instances.len()`
            // descriptors; `write_unaligned` copes with any pointer alignment.
            unsafe {
                upload
                    .ptr
                    .add(index * stride)
                    .cast::<D3D12_RAYTRACING_INSTANCE_DESC>()
                    .write_unaligned(desc);
            }
        }
        let build = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
            DestAccelerationStructureData: self.buffer(tlas.buffer).gpu_address,
            Inputs: Self::tlas_inputs(count, upload.gpu_address),
            SourceAccelerationStructureData: 0,
            ScratchAccelerationStructureData: self.buffer(tlas.scratch).gpu_address,
        };
        // Builds reuse the scratch buffer; make them wait for each other.
        self.transition_buffer(tlas.scratch, ResourceState::UnorderedAccess);
        // SAFETY: the destination and scratch buffers were sized by the
        // prebuild query for at least `count` instances, and the instance
        // descriptors live in upload memory for the rest of the frame.
        unsafe { self.list.BuildRaytracingAccelerationStructure(&build, None) };
        Ok(())
    }

    /// Destroys a top-level acceleration structure.
    pub fn destroy_tlas(&mut self, tlas: &Tlas) {
        self.destroy_buffer(tlas.buffer);
        self.destroy_buffer(tlas.scratch);
    }
}
