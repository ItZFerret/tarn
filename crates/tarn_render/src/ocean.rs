//! The ocean: simulating its waves and drawing its surface.
//!
//! The wave model is documented in `shaders/water/ocean_common.hlsl` and the
//! look of the water in `shaders/water/water_shading.hlsl`. This module owns
//! the textures the simulation runs in and decides, from the wind, how big
//! each cascade's tile is and which waves it carries.

use bytemuck::{Pod, Zeroable};
use tarn_core::math::*;
use tarn_core::{Handle, Result};
use tarn_rhi::*;
use tarn_scene::Ocean;
use tarn_shader::ShaderDesc;

use crate::clouds::CloudLayer;
use crate::landscape::InlandWaterMesh;
use crate::pipelines::{PipelineId, Pipelines, RasterDesc};
use crate::targets::Targets;

/// Number of wave tiles of different sizes that are layered.
const CASCADES: usize = 3;
/// Texels along each side of a tile. A power of two, as the FFT requires.
const RESOLUTION: u32 = 512;
/// Mip levels kept for each tile (down to 8 x 8 texels).
const MIPS: u32 = RESOLUTION.ilog2() - 2;
/// Each tile is this many times smaller than the one before.
const CASCADE_RATIO: f32 = 7.0;
/// A cascade only carries waves that fit at least this many times in its
/// tile; longer ones belong to the cascade before it.
const MIN_WAVES_PER_TILE: f32 = 6.0;

/// Cells along each side of every level of the surface mesh. A multiple of four.
const GRID_CELLS: u32 = 128;
/// Levels in the surface mesh, each with cells twice the size of the last.
const GRID_LEVELS: u32 = 9;
/// Size of the finest cells when the camera is near the water, in meters.
const GRID_FINEST_CELL: f32 = 0.25;

const GRAVITY: f32 = 9.81;
/// Texels along each side of the foam texture.
const FOAM_RESOLUTION: u32 = 2048;
const FOAM_MIPS: u32 = FOAM_RESOLUTION.ilog2() - 2;
/// Seconds for foam to fade to 1/e.
const FOAM_LIFETIME: f32 = 3.5;

/// Mirrors `OceanCascade` in `shaders/water/ocean_common.hlsl`.
#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct CascadeConstants {
    length: f32,
    texel: f32,
    slope_variance: f32,
    k_max: f32,
    octaves: f32,
    mips: f32,
    displacement: u32,
    derivatives: u32,
}

/// Mirrors `OceanConstants` in `shaders/water/ocean_common.hlsl`.
#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct OceanConstants {
    cascades: [CascadeConstants; CASCADES],
    sea_level: f32,
    ripple_variance: f32,
    foam: u32,
    foam_mips: f32,
    grid_cell: f32,
    grid_cells: f32,
    grid_levels: f32,
    choppiness: f32,
}

/// Mirrors `WaterScreen` in `shaders/water/water_shading.hlsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct WaterScreen {
    opaque_color: u32,
    opaque_depth: u32,
    clouds: [u32; 2],
    absorption: Vec4,
    scatter: Vec4,
}

/// The JONSWAP wave spectrum: wave energy per unit angular frequency
/// (m² s) at `omega` radians per second, for a wind of `wind` m/s that has
/// blown over `fetch` meters of water. Mirrors `jonswap` in
/// `shaders/water/spectrum.hlsl`.
fn jonswap(omega: f32, wind: f32, fetch: f32) -> f32 {
    let alpha = 0.076 * (wind * wind / (fetch * GRAVITY)).powf(0.22);
    let peak = peak_frequency(wind, fetch);
    let sigma = if omega <= peak { 0.07 } else { 0.09 };
    let r = (-(omega - peak).powi(2) / (2.0 * sigma * sigma * peak * peak)).exp();
    alpha * GRAVITY * GRAVITY / omega.powi(5)
        * (-1.25 * (peak / omega).powi(4)).exp()
        * 3.3f32.powf(r)
}

/// Angular frequency (rad/s) of the most energetic waves.
fn peak_frequency(wind: f32, fetch: f32) -> f32 {
    22.0 * (GRAVITY * GRAVITY / (wind * fetch)).cbrt()
}

/// Slope variance of the waves with wave numbers between `k_low` and
/// `k_high` (rad/m): the integral of k² times the spectrum.
fn slope_variance(k_low: f32, k_high: f32, wind: f32, fetch: f32) -> f32 {
    if k_high <= k_low {
        return 0.0;
    }
    // Integrate over the logarithm of frequency, where the integrand is smooth.
    const STEPS: u32 = 256;
    let (low, high) = ((GRAVITY * k_low).sqrt().ln(), (GRAVITY * k_high).sqrt().ln());
    let step = (high - low) / STEPS as f32;
    (0..STEPS)
        .map(|i| {
            let omega = (low + (i as f32 + 0.5) * step).exp();
            let k = omega * omega / GRAVITY;
            // The same small-ripple damping the simulation applies.
            let damping = (-k * k * 0.0004).exp();
            k * k * jonswap(omega, wind, fetch) * damping * omega * step
        })
        .sum()
}

/// One wave tile.
struct Cascade {
    /// The spectrum at time zero.
    initial: Handle<Texture>,
    /// Two pairs of scratch textures the FFT alternates between.
    scratch: [[Handle<Texture>; 2]; 2],
    displacement: Handle<Texture>,
    derivatives: Handle<Texture>,
    /// Tile size in meters.
    length: f32,
    /// The wave numbers (rad/m) this cascade carries: from, up to.
    band: (f32, f32),
}

/// What the spectrum was last generated for.
type SpectrumKey = [u32; 3];

/// Ocean simulation textures, the surface mesh and their pipelines.
pub(crate) struct OceanSystem {
    cascades: Vec<Cascade>,
    /// Foam left by breaking crests, tiled like the first cascade.
    foam: Handle<Texture>,
    grid_indices: Handle<Buffer>,
    grid_index_count: u32,

    spectrum_init: PipelineId,
    spectrum_update: PipelineId,
    fft: PipelineId,
    assemble: PipelineId,
    mips: PipelineId,
    foam_update: PipelineId,
    foam_mips: PipelineId,
    surface: PipelineId,
    /// Draws rivers and lakes.
    inland: PipelineId,

    baked: Option<SpectrumKey>,
    constants: OceanConstants,
    /// Whether the sea is drawn this frame.
    enabled: bool,
    /// Whether the waves were simulated this frame (for the sea, or for
    /// the ripples on rivers and lakes).
    simulated: bool,
    /// This frame's [`OceanConstants`], for shaders that find the sea on
    /// their own (the reference renderer's paths through water).
    constants_buffer: Handle<Buffer>,
}

impl OceanSystem {
    pub(crate) fn new(device: &mut Device, pipelines: &mut Pipelines) -> Result<Self> {
        let usage = TextureUsage::SAMPLED | TextureUsage::STORAGE;
        let mut cascades = Vec::new();
        for index in 0..CASCADES {
            let mut texture = |name: &str, format, mips| {
                device.create_texture(
                    &TextureDesc::new_2d(
                        &format!("ocean {name} {index}"),
                        RESOLUTION,
                        RESOLUTION,
                        format,
                        usage,
                    )
                    .with_mips(mips),
                )
            };
            // The FFT sums thousands of terms; half floats would lose the
            // small ones.
            let wide = Format::Rgba32Float;
            cascades.push(Cascade {
                initial: texture("spectrum", wide, 1)?,
                scratch: [
                    [texture("fft a0", wide, 1)?, texture("fft b0", wide, 1)?],
                    [texture("fft a1", wide, 1)?, texture("fft b1", wide, 1)?],
                ],
                displacement: texture("displacement", Format::Rgba16Float, MIPS)?,
                derivatives: texture("derivatives", Format::Rgba16Float, MIPS)?,
                length: 0.0,
                band: (0.0, 0.0),
            });
        }

        // A 32-bit float, the one format every GPU can both read and write
        // through the same view.
        let foam = device.create_texture(
            &TextureDesc::new_2d(
                "ocean foam",
                FOAM_RESOLUTION,
                FOAM_RESOLUTION,
                Format::R32Float,
                usage,
            )
            .with_mips(FOAM_MIPS),
        )?;

        let indices = grid_indices(GRID_CELLS);
        let grid_indices = device.create_buffer_with_data(
            &BufferDesc::raw("ocean grid indices", indices.len() as u64 * 4, BufferUsage::INDEX),
            bytemuck::cast_slice(&indices),
        )?;

        let spectrum_init = pipelines.compute_with(
            device,
            ShaderDesc::compute("water/spectrum.hlsl").define("SPECTRUM_INIT", "1"),
        )?;
        let surface = pipelines.raster(
            device,
            RasterDesc {
                shader: "water/ocean_surface.hlsl".into(),
                defines: Vec::new(),
                color_formats: vec![Format::Rgba16Float, Targets::GBUFFER_FORMATS[3]],
                depth_format: Some(Format::D32Float),
                depth: DepthMode::TestAndWrite,
                cull: CullMode::None,
                blend: BlendMode::Opaque,
            },
        )?;
        let inland = pipelines.raster(
            device,
            RasterDesc {
                shader: "water/inland_surface.hlsl".into(),
                defines: Vec::new(),
                color_formats: vec![Format::Rgba16Float, Targets::GBUFFER_FORMATS[3]],
                depth_format: Some(Format::D32Float),
                depth: DepthMode::TestAndWrite,
                cull: CullMode::None,
                blend: BlendMode::Opaque,
            },
        )?;
        let constants_buffer = device.create_buffer(&BufferDesc::structured(
            "ocean constants",
            1,
            size_of::<OceanConstants>() as u32,
            BufferUsage::SHADER_READ,
        ))?;
        let foam_mips = pipelines.compute_with(
            device,
            ShaderDesc::compute("water/mips.hlsl").define("FOAM_MIPS", "1"),
        )?;
        Ok(Self {
            cascades,
            foam,
            foam_update: pipelines.compute(device, "water/foam.hlsl")?,
            foam_mips,
            grid_indices,
            grid_index_count: indices.len() as u32,
            spectrum_init,
            spectrum_update: pipelines.compute(device, "water/spectrum.hlsl")?,
            fft: pipelines.compute(device, "water/fft.hlsl")?,
            assemble: pipelines.compute(device, "water/assemble.hlsl")?,
            mips: pipelines.compute(device, "water/mips.hlsl")?,
            surface,
            inland,
            baked: None,
            constants: OceanConstants::default(),
            enabled: false,
            simulated: false,
            constants_buffer,
        })
    }

    /// Forces the spectrum to be regenerated (after a shader reload).
    pub(crate) fn invalidate(&mut self) {
        self.baked = None;
    }

    /// Chooses tile sizes and wave bands for the current wind.
    fn configure(&mut self, ocean: &Ocean) {
        let wind = ocean.wind_speed.max(0.5);
        let fetch = ocean.fetch.max(1000.0);
        let peak = peak_frequency(wind, fetch);
        let peak_wavelength = std::f32::consts::TAU * GRAVITY / (peak * peak);
        // The largest tile holds a handful of the longest waves, so that
        // they do not all line up with its edges.
        let mut length = (peak_wavelength * 4.5).clamp(120.0, 2400.0);
        for cascade in &mut self.cascades {
            cascade.length = length;
            length /= CASCADE_RATIO;
        }
        let nyquist = std::f32::consts::PI * RESOLUTION as f32;
        for index in 0..CASCADES {
            let from = if index == 0 {
                0.0
            } else {
                std::f32::consts::TAU * MIN_WAVES_PER_TILE / self.cascades[index].length
            };
            let to = match self.cascades.get(index + 1) {
                Some(next) => std::f32::consts::TAU * MIN_WAVES_PER_TILE / next.length,
                None => 0.9 * nyquist / self.cascades[index].length,
            };
            self.cascades[index].band = (from, to);
        }

        let peak_k = peak * peak / GRAVITY;
        for (cascade, constants) in self.cascades.iter().zip(&mut self.constants.cascades) {
            // Below the peak the spectrum is all but empty.
            let from = cascade.band.0.max(0.6 * peak_k);
            let to = cascade.band.1.max(from * 1.01);
            *constants = CascadeConstants {
                length: cascade.length,
                texel: cascade.length / RESOLUTION as f32,
                slope_variance: slope_variance(from, to, wind, fetch),
                k_max: to,
                octaves: (to / from).log2().max(0.1),
                mips: MIPS as f32,
                displacement: 0,
                derivatives: 0,
            };
        }
        let finest = self.cascades[CASCADES - 1].band.1;
        self.constants.ripple_variance = slope_variance(finest, 2000.0, wind, fetch) + 2.0e-4;
    }

    /// Advances the waves to `time` seconds and fills the cascades'
    /// textures. Does nothing when the ocean is off and there is no inland
    /// water (`inland`) whose ripples need them.
    pub(crate) fn simulate(
        &mut self,
        device: &mut Device,
        pipelines: &Pipelines,
        ocean: &Ocean,
        [time, delta_time]: [f32; 2],
        (camera_altitude, inland): (f32, bool),
    ) -> Result<()> {
        #[repr(C)]
        #[derive(Clone, Copy, Pod, Zeroable)]
        struct Spectrum {
            initial: u32,
            out_a: u32,
            out_b: u32,
            size: u32,
            length: f32,
            time: f32,
            k_min: f32,
            k_max: f32,
            wind_speed: f32,
            wind_angle: f32,
            fetch: f32,
            seed: f32,
        }
        #[repr(C)]
        #[derive(Clone, Copy, Pod, Zeroable)]
        struct Fft {
            input: [u32; 2],
            output: [u32; 2],
            stage: u32,
            vertical: u32,
            bits: u32,
            _pad: u32,
        }
        #[repr(C)]
        #[derive(Clone, Copy, Pod, Zeroable)]
        struct Assemble {
            input: [u32; 2],
            output: [u32; 2],
            choppiness: f32,
            _pad: [f32; 3],
        }
        #[repr(C)]
        #[derive(Clone, Copy, Pod, Zeroable)]
        struct Foam {
            ocean: OceanConstants,
            foam: u32,
            size: f32,
            decay: f32,
            bias: f32,
            amount: f32,
            _pad: [f32; 3],
        }
        #[repr(C)]
        #[derive(Clone, Copy, Pod, Zeroable)]
        struct Mips {
            input: [u32; 2],
            output: [u32; 2],
        }

        self.enabled = ocean.enabled;
        self.simulated = ocean.enabled || inland;
        if !self.simulated {
            return Ok(());
        }
        let scope = device.begin_scope("Ocean waves");
        let key = [ocean.wind_speed, ocean.wind_direction, ocean.fetch].map(f32::to_bits);
        let regenerate = self.baked != Some(key);
        if regenerate {
            self.configure(ocean);
            self.baked = Some(key);
        }

        // The mesh gets coarser as the camera climbs: nothing fine is
        // visible from high up.
        let coarsening = (camera_altitude.abs() / 8.0).max(1.0).log2().floor().min(7.0);
        self.constants.sea_level = ocean.sea_level;
        self.constants.foam = device.texture_srv(self.foam);
        self.constants.foam_mips = FOAM_MIPS as f32;
        self.constants.grid_cell = GRID_FINEST_CELL * coarsening.exp2();
        self.constants.grid_cells = GRID_CELLS as f32;
        self.constants.grid_levels = GRID_LEVELS as f32;
        self.constants.choppiness = ocean.choppiness;

        let wind = ocean.wind_vector();
        let bits = RESOLUTION.ilog2();
        for (index, cascade) in self.cascades.iter().enumerate() {
            let spectrum = |initial, out: [u32; 2], time| Spectrum {
                initial,
                out_a: out[0],
                out_b: out[1],
                size: RESOLUTION,
                length: cascade.length,
                time,
                k_min: cascade.band.0,
                k_max: cascade.band.1,
                wind_speed: ocean.wind_speed.max(0.5),
                wind_angle: wind.y.atan2(wind.x),
                fetch: ocean.fetch.max(1000.0),
                seed: index as f32 * 17.0 + 1.0,
            };
            if regenerate {
                device.write_textures(&[cascade.initial]);
                device.set_pass_constants(&spectrum(
                    device.texture_uav(cascade.initial, 0),
                    [u32::MAX; 2],
                    0.0,
                ))?;
                device.dispatch_2d(pipelines.get(self.spectrum_init), RESOLUTION, RESOLUTION, 8);
            }

            // This frame's spectrum, into the first scratch pair.
            let uavs = |device: &Device, pair: [Handle<Texture>; 2]| {
                pair.map(|texture| device.texture_uav(texture, 0))
            };
            let srvs = |device: &Device, pair: [Handle<Texture>; 2]| {
                pair.map(|texture| device.texture_srv(texture))
            };
            device.read_textures(&[cascade.initial]);
            device.write_textures(&cascade.scratch[0]);
            device.set_pass_constants(&spectrum(
                device.texture_srv(cascade.initial),
                uavs(device, cascade.scratch[0]),
                time,
            ))?;
            device.dispatch_2d(pipelines.get(self.spectrum_update), RESOLUTION, RESOLUTION, 8);

            // Inverse FFT: every stage over rows, then every stage over
            // columns, alternating between the scratch pairs. The number of
            // stages is even, so the result ends up in the first pair.
            let mut source = 0;
            for vertical in 0..2 {
                for stage in 0..bits {
                    device.read_textures(&cascade.scratch[source]);
                    device.write_textures(&cascade.scratch[source ^ 1]);
                    device.set_pass_constants(&Fft {
                        input: srvs(device, cascade.scratch[source]),
                        output: uavs(device, cascade.scratch[source ^ 1]),
                        stage,
                        vertical,
                        bits,
                        _pad: 0,
                    })?;
                    device.dispatch_2d(pipelines.get(self.fft), RESOLUTION, RESOLUTION, 8);
                    source ^= 1;
                }
            }

            let outputs = [cascade.displacement, cascade.derivatives];
            device.read_textures(&cascade.scratch[source]);
            device.write_textures(&outputs);
            device.set_pass_constants(&Assemble {
                input: srvs(device, cascade.scratch[source]),
                output: uavs(device, outputs),
                choppiness: ocean.choppiness,
                _pad: [0.0; 3],
            })?;
            device.dispatch_2d(pipelines.get(self.assemble), RESOLUTION, RESOLUTION, 8);

            for mip in 0..MIPS - 1 {
                device.set_pass_constants(&Mips {
                    input: outputs.map(|texture| device.texture_uav(texture, mip)),
                    output: outputs.map(|texture| device.texture_uav(texture, mip + 1)),
                })?;
                let size = RESOLUTION >> (mip + 1);
                device.dispatch_2d(pipelines.get(self.mips), size, size, 8);
            }
            device.read_textures(&outputs);
            self.constants.cascades[index].displacement = device.texture_srv(cascade.displacement);
            self.constants.cascades[index].derivatives = device.texture_srv(cascade.derivatives);
        }

        // Foam. Crests squeezed to less than `bias` of their resting width
        // are breaking; the threshold is where measured seas have their
        // whitecaps (under 1% of the surface in a fresh breeze, 5% in a
        // near gale).
        let foam = ocean.foam.max(0.0);
        device.write_textures(&[self.foam]);
        device.set_pass_constants(&Foam {
            ocean: self.constants,
            foam: device.texture_uav(self.foam, 0),
            size: FOAM_RESOLUTION as f32,
            decay: if regenerate { 0.0 } else { (-delta_time / FOAM_LIFETIME).exp() },
            bias: if foam > 0.0 { 0.52 + 0.2 * foam.min(2.0) } else { -10.0 },
            amount: 6.0 * foam,
            _pad: [0.0; 3],
        })?;
        device.dispatch_2d(pipelines.get(self.foam_update), FOAM_RESOLUTION, FOAM_RESOLUTION, 8);
        for mip in 0..FOAM_MIPS - 1 {
            device.set_pass_constants(&Mips {
                input: [device.texture_uav(self.foam, mip), u32::MAX],
                output: [device.texture_uav(self.foam, mip + 1), u32::MAX],
            })?;
            let size = FOAM_RESOLUTION >> (mip + 1);
            device.dispatch_2d(pipelines.get(self.foam_mips), size, size, 8);
        }
        device.read_textures(&[self.foam]);
        device.write_buffer(self.constants_buffer, 0, bytemuck::bytes_of(&self.constants))?;
        device.transition_buffer(self.constants_buffer, ResourceState::ShaderRead);
        device.end_scope(scope);
        Ok(())
    }

    /// Whether the waves were simulated this frame, and so whether
    /// [`render`](Self::render) copied the scene before drawing water.
    pub(crate) fn simulated(&self) -> bool {
        self.simulated
    }

    /// Bindless index of a `StructuredBuffer<OceanConstants>` holding this
    /// frame's waves, or `None` while they are not simulated.
    pub(crate) fn constants_srv(&self, device: &Device) -> Option<u32> {
        self.simulated.then(|| device.buffer_srv(self.constants_buffer))
    }

    /// Draws the ocean over the lit scene in `targets.scene_color`,
    /// updating depth and motion vectors where water is in front.
    pub(crate) fn render(
        &mut self,
        device: &mut Device,
        pipelines: &Pipelines,
        targets: &Targets,
        clouds: Option<CloudLayer>,
        (ocean, inland): (&Ocean, Option<InlandWaterMesh>),
    ) -> Result<()> {
        #[repr(C)]
        #[derive(Clone, Copy, Pod, Zeroable)]
        struct Pass {
            ocean: OceanConstants,
            screen: WaterScreen,
        }
        if !self.simulated {
            return Ok(());
        }
        let scope = device.begin_scope("Water surfaces");
        // Water looks through itself at the scene behind it, so it needs a
        // copy of the image and depth it is about to draw over.
        device.copy_texture(targets.scene_color, targets.opaque_color);
        device.copy_texture(targets.depth, targets.opaque_depth);
        device.read_textures(&[targets.opaque_color, targets.opaque_depth]);
        for cascade in &self.cascades {
            device.read_textures(&[cascade.displacement, cascade.derivatives]);
        }
        device.read_textures(&[self.foam]);
        let cloud_indices = match clouds {
            Some(clouds) => {
                device.read_textures(&[clouds.color, clouds.distance]);
                [device.texture_srv(clouds.color), device.texture_srv(clouds.distance)]
            }
            None => [u32::MAX; 2],
        };
        device.bind_render_targets(
            &[ColorTarget::load(targets.scene_color), ColorTarget::load(targets.motion)],
            Some(DepthTarget { texture: targets.depth, clear: false }),
        );
        let screen = WaterScreen {
            opaque_color: device.texture_srv(targets.opaque_color),
            opaque_depth: device.texture_srv(targets.opaque_depth),
            clouds: cloud_indices,
            absorption: ocean.absorption.extend(0.0),
            scatter: ocean.scatter.extend(0.0),
        };
        if let Some(mesh) = inland {
            // Fresh water is clearer than the sea and a little greener.
            let fresh = WaterScreen {
                absorption: (ocean.absorption * vec3(0.7, 0.9, 1.3)).extend(0.0),
                scatter: (ocean.scatter * vec3(1.0, 0.9, 0.55)).extend(0.0),
                ..screen
            };
            device.set_pass_constants(&Pass { ocean: self.constants, screen: fresh })?;
            device.bind_pipeline(pipelines.get(self.inland));
            device.set_root_constants(&[device.buffer_srv(mesh.vertices)]);
            device.bind_index_buffer(mesh.indices);
            device.draw_indexed(mesh.index_count, 0, 1);
        }
        if self.enabled {
            device.set_pass_constants(&Pass { ocean: self.constants, screen })?;
            device.bind_pipeline(pipelines.get(self.surface));
            device.bind_index_buffer(self.grid_indices);
            device.draw_indexed(self.grid_index_count, 0, GRID_LEVELS);
        }
        device.end_scope(scope);
        Ok(())
    }
}

/// Triangle indices for a square grid of `cells` x `cells` cells whose
/// vertices are numbered row by row.
fn grid_indices(cells: u32) -> Vec<u32> {
    let side = cells + 1;
    let mut indices = Vec::with_capacity((cells * cells * 6) as usize);
    for row in 0..cells {
        for column in 0..cells {
            let corner = row * side + column;
            indices.extend([corner, corner + side, corner + 1]);
            indices.extend([corner + 1, corner + side, corner + side + 1]);
        }
    }
    indices
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constants_match_the_shader_layout() {
        assert_eq!(size_of::<CascadeConstants>(), 32);
        assert_eq!(size_of::<OceanConstants>(), 3 * 32 + 32);
        assert_eq!(size_of::<WaterScreen>(), 48);
    }

    #[test]
    fn grid_covers_every_cell_with_two_triangles() {
        let indices = grid_indices(4);
        assert_eq!(indices.len(), 4 * 4 * 6);
        assert_eq!(*indices.iter().max().unwrap(), 5 * 5 - 1);
    }

    #[test]
    fn stronger_wind_makes_a_rougher_sea() {
        let calm = slope_variance(0.05, 50.0, 4.0, 100_000.0);
        let fresh = slope_variance(0.05, 50.0, 10.0, 100_000.0);
        assert!(calm > 0.0 && fresh > calm);
        // Measured seas have slope variances of a few hundredths.
        assert!(fresh > 0.005 && fresh < 0.1, "{fresh}");
    }

    #[test]
    fn spectrum_peaks_at_the_peak_frequency() {
        let (wind, fetch) = (10.0, 200_000.0);
        let peak = peak_frequency(wind, fetch);
        let at_peak = jonswap(peak, wind, fetch);
        assert!(at_peak > jonswap(peak * 0.8, wind, fetch));
        assert!(at_peak > jonswap(peak * 1.25, wind, fetch));
    }
}
