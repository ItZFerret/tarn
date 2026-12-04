//! The root signature and pipeline state objects.

use std::ffi::c_void;

use tarn_core::{Error, Handle, Result};
use windows::Win32::Graphics::Direct3D::ID3DBlob;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use crate::device::{Device, Garbage, Pipeline};
use crate::resource::*;
use crate::util::*;

/// Number of 32-bit values in the root constants block (`b0`).
pub const ROOT_CONSTANT_COUNT: usize = 8;

/// Creates the one root signature every pipeline uses.
///
/// | Slot | Register | Contents |
/// | --- | --- | --- |
/// | 0 | `b0` | [`ROOT_CONSTANT_COUNT`] 32-bit root constants |
/// | 1 | `b1` | Frame constants |
/// | 2 | `b2` | Pass constants |
/// | – | `s0`–`s5` | Static samplers (see `shaders/core/bindings.hlsl`) |
///
/// Everything else is reached through `ResourceDescriptorHeap[index]`.
pub(crate) fn create_root_signature(device: &ID3D12Device5) -> Result<ID3D12RootSignature> {
    let constants = D3D12_ROOT_PARAMETER1 {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
        Anonymous: D3D12_ROOT_PARAMETER1_0 {
            Constants: D3D12_ROOT_CONSTANTS {
                ShaderRegister: 0,
                RegisterSpace: 0,
                Num32BitValues: ROOT_CONSTANT_COUNT as u32,
            },
        },
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
    };
    let cbv = |register| D3D12_ROOT_PARAMETER1 {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_CBV,
        Anonymous: D3D12_ROOT_PARAMETER1_0 {
            Descriptor: D3D12_ROOT_DESCRIPTOR1 {
                ShaderRegister: register,
                RegisterSpace: 0,
                Flags: D3D12_ROOT_DESCRIPTOR_FLAG_NONE,
            },
        },
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
    };
    let parameters = [constants, cbv(1), cbv(2)];

    let sampler = |register, filter, address, anisotropy| D3D12_STATIC_SAMPLER_DESC {
        Filter: filter,
        AddressU: address,
        AddressV: address,
        AddressW: address,
        MipLODBias: 0.0,
        MaxAnisotropy: anisotropy,
        ComparisonFunc: D3D12_COMPARISON_FUNC_NEVER,
        BorderColor: D3D12_STATIC_BORDER_COLOR_TRANSPARENT_BLACK,
        MinLOD: 0.0,
        MaxLOD: D3D12_FLOAT32_MAX,
        ShaderRegister: register,
        RegisterSpace: 0,
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
    };
    let clamp = D3D12_TEXTURE_ADDRESS_MODE_CLAMP;
    let wrap = D3D12_TEXTURE_ADDRESS_MODE_WRAP;
    let samplers = [
        sampler(0, D3D12_FILTER_MIN_MAG_MIP_LINEAR, clamp, 1),
        sampler(1, D3D12_FILTER_MIN_MAG_MIP_LINEAR, wrap, 1),
        sampler(2, D3D12_FILTER_MIN_MAG_MIP_POINT, clamp, 1),
        sampler(3, D3D12_FILTER_MIN_MAG_MIP_POINT, wrap, 1),
        sampler(4, D3D12_FILTER_ANISOTROPIC, wrap, 16),
        sampler(5, D3D12_FILTER_ANISOTROPIC, clamp, 16),
    ];

    let desc = D3D12_VERSIONED_ROOT_SIGNATURE_DESC {
        Version: D3D_ROOT_SIGNATURE_VERSION_1_1,
        Anonymous: D3D12_VERSIONED_ROOT_SIGNATURE_DESC_0 {
            Desc_1_1: D3D12_ROOT_SIGNATURE_DESC1 {
                NumParameters: parameters.len() as u32,
                pParameters: parameters.as_ptr(),
                NumStaticSamplers: samplers.len() as u32,
                pStaticSamplers: samplers.as_ptr(),
                Flags: D3D12_ROOT_SIGNATURE_FLAG_CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED,
            },
        },
    };
    let mut blob: Option<ID3DBlob> = None;
    let mut errors: Option<ID3DBlob> = None;
    // SAFETY: the description points at the local arrays above, which outlive
    // the call; the blobs returned are read within their reported sizes.
    unsafe {
        if let Err(error) =
            D3D12SerializeVersionedRootSignature(&desc, &mut blob, Some(&mut errors))
        {
            let detail = errors
                .map(|blob| {
                    let bytes = std::slice::from_raw_parts(
                        blob.GetBufferPointer().cast::<u8>(),
                        blob.GetBufferSize(),
                    );
                    String::from_utf8_lossy(bytes).into_owned()
                })
                .unwrap_or_default();
            return Err(Error::Device(format!("serializing the root signature: {error} {detail}")));
        }
        let blob = blob.expect("serialization succeeded");
        let bytes =
            std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
        let signature: ID3D12RootSignature = device
            .CreateRootSignature(0, bytes)
            .map_err(device_error("creating the root signature"))?;
        set_name(&signature, "tarn root signature");
        Ok(signature)
    }
}

fn bytecode(shader: &[u8]) -> D3D12_SHADER_BYTECODE {
    D3D12_SHADER_BYTECODE {
        pShaderBytecode: shader.as_ptr().cast::<c_void>(),
        BytecodeLength: shader.len(),
    }
}

impl Device {
    /// Creates a rasterization pipeline from compiled shaders.
    pub fn create_graphics_pipeline(
        &mut self,
        desc: &GraphicsPipelineDesc<'_>,
    ) -> Result<Handle<Pipeline>> {
        if desc.color_formats.len() > 8 {
            return Err(Error::Config("a pipeline can have at most 8 color targets".into()));
        }
        let blend_target = match desc.blend {
            BlendMode::Opaque => D3D12_RENDER_TARGET_BLEND_DESC {
                RenderTargetWriteMask: D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8,
                ..Default::default()
            },
            mode => D3D12_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: D3D12_BLEND_ONE,
                DestBlend: match mode {
                    BlendMode::Additive => D3D12_BLEND_ONE,
                    _ => D3D12_BLEND_INV_SRC_ALPHA,
                },
                BlendOp: D3D12_BLEND_OP_ADD,
                SrcBlendAlpha: D3D12_BLEND_ONE,
                DestBlendAlpha: match mode {
                    BlendMode::Additive => D3D12_BLEND_ONE,
                    _ => D3D12_BLEND_INV_SRC_ALPHA,
                },
                BlendOpAlpha: D3D12_BLEND_OP_ADD,
                RenderTargetWriteMask: D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8,
                ..Default::default()
            },
        };
        let (depth_enable, depth_write, depth_func) = match desc.depth {
            DepthMode::Off => (false, D3D12_DEPTH_WRITE_MASK_ZERO, D3D12_COMPARISON_FUNC_ALWAYS),
            DepthMode::TestAndWrite => {
                (true, D3D12_DEPTH_WRITE_MASK_ALL, D3D12_COMPARISON_FUNC_GREATER_EQUAL)
            }
            DepthMode::TestOnly => {
                (true, D3D12_DEPTH_WRITE_MASK_ZERO, D3D12_COMPARISON_FUNC_GREATER_EQUAL)
            }
            DepthMode::Equal => (true, D3D12_DEPTH_WRITE_MASK_ZERO, D3D12_COMPARISON_FUNC_EQUAL),
        };
        let mut formats = [DXGI_FORMAT_UNKNOWN; 8];
        for (slot, format) in formats.iter_mut().zip(desc.color_formats) {
            *slot = format.dxgi();
        }
        let state_desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
            pRootSignature: weak(&self.root_signature),
            VS: bytecode(desc.vertex_shader),
            PS: bytecode(desc.pixel_shader),
            BlendState: D3D12_BLEND_DESC { RenderTarget: [blend_target; 8], ..Default::default() },
            SampleMask: u32::MAX,
            RasterizerState: D3D12_RASTERIZER_DESC {
                FillMode: D3D12_FILL_MODE_SOLID,
                CullMode: match desc.cull {
                    CullMode::None => D3D12_CULL_MODE_NONE,
                    CullMode::Back => D3D12_CULL_MODE_BACK,
                    CullMode::Front => D3D12_CULL_MODE_FRONT,
                },
                FrontCounterClockwise: true.into(),
                DepthClipEnable: true.into(),
                ..Default::default()
            },
            DepthStencilState: D3D12_DEPTH_STENCIL_DESC {
                DepthEnable: depth_enable.into(),
                DepthWriteMask: depth_write,
                DepthFunc: depth_func,
                ..Default::default()
            },
            PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
            NumRenderTargets: desc.color_formats.len() as u32,
            RTVFormats: formats,
            DSVFormat: desc.depth_format.map_or(DXGI_FORMAT_UNKNOWN, Format::dxgi),
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            ..Default::default()
        };
        // SAFETY: the description borrows the shader bytes and root signature,
        // all of which outlive the call.
        let state: ID3D12PipelineState = unsafe {
            self.device.CreateGraphicsPipelineState(&state_desc)
        }
        .map_err(|e| self.removal_or(e, &format!("creating graphics pipeline '{}'", desc.name)))?;
        set_name(&state, desc.name);
        Ok(self.pipelines.insert(Pipeline { state, name: desc.name.to_owned(), pass_constants: 0 }))
    }

    /// Creates a compute pipeline from a compiled compute shader.
    pub fn create_compute_pipeline(
        &mut self,
        name: &str,
        shader: &[u8],
    ) -> Result<Handle<Pipeline>> {
        let state_desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: weak(&self.root_signature),
            CS: bytecode(shader),
            ..Default::default()
        };
        // SAFETY: as for graphics pipelines.
        let state: ID3D12PipelineState =
            unsafe { self.device.CreateComputePipelineState(&state_desc) }
                .map_err(|e| self.removal_or(e, &format!("creating compute pipeline '{name}'")))?;
        set_name(&state, name);
        Ok(self.pipelines.insert(Pipeline { state, name: name.to_owned(), pass_constants: 0 }))
    }

    /// Declares how many bytes of pass constants (register `b2`) the
    /// pipeline's shaders read, as their reflection reports it.
    ///
    /// A draw or dispatch with this pipeline is then skipped, with an error
    /// logged once, if the constants set by
    /// [`set_pass_constants`](Device::set_pass_constants) are smaller. A
    /// shader reading past the end of its constants reads leftover upload
    /// memory; when what it reads are descriptor indices, the GPU faults
    /// and the device is lost. This happens when a shader's `Pass` cbuffer
    /// is changed on disk while a program built for the old one runs.
    pub fn expect_pass_constants(&mut self, pipeline: Handle<Pipeline>, bytes: u32) {
        if let Some(entry) = self.pipelines.get_mut(pipeline) {
            entry.pass_constants = bytes;
        }
    }

    /// Destroys a pipeline once no submitted frame can still be using it.
    pub fn destroy_pipeline(&mut self, pipeline: Handle<Pipeline>) {
        if let Some(entry) = self.pipelines.remove(pipeline) {
            self.defer(Garbage::Pipeline(entry.state));
        }
    }
}

use crate::Format;
