//! Moving features of the landscape that are not solid ground: waterfalls,
//! lava, and particles (volcanic smoke, steam, spray and lava bursts). See
//! [`tarn_scene::Effects`].
//!
//! All of them are drawn after the lit scene, with the water surfaces,
//! straight into the scene color:
//!
//! - **Waterfalls** are ribbons along each fall's center line, facing out
//!   from the rock. `shaders/effects/waterfall.hlsl` streams aerated white
//!   water down them and lets the scene show through their thin edges.
//! - **Lava** lakes are discs and flows ribbons, at the lava's surface.
//!   `shaders/effects/lava.hlsl` drags a cracked, glowing crust along with
//!   the flow.
//! - **Particles** are billboards whose every position is a function of
//!   time (`shaders/effects/particles.hlsl`): nothing is simulated or stored
//!   from one frame to the next. Each emitter owns a fixed range of
//!   particles that are born, live and die on a loop.
//!
//! None of these are in the ray tracing scene: they cast no shadows and do
//! not show in reflections. The light lava gives off reaches the rest of
//! the scene through ordinary local lights, which the application places
//! (see `Renderer::set_lights`).

use bytemuck::{Pod, Zeroable};
use tarn_core::math::*;
use tarn_core::{Handle, Result};
use tarn_rhi::*;
use tarn_scene::{Effects, Emitter, EmitterKind, Lava, Waterfall, lava_burst_glow};

use crate::pipelines::{PipelineId, Pipelines, RasterDesc};
use crate::targets::Targets;

/// One vertex of a waterfall ribbon. Mirrors `FallVertex` in
/// `shaders/effects/waterfall.hlsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
struct FallVertex {
    position: [f32; 3],
    /// Meters along the fall from its lip.
    along: f32,
    /// Unit normal, facing away from the rock.
    normal: [f32; 3],
    /// -1 on one edge of the ribbon, 1 on the other.
    across: f32,
    /// Meters fallen since the lip.
    fallen: f32,
    /// Meters still to fall to the foot.
    remaining: f32,
    /// Width of the ribbon here, in meters.
    width: f32,
    /// Speed over the lip, in m/s.
    speed: f32,
}

/// One vertex of a lava surface. Mirrors `LavaVertex` in
/// `shaders/effects/lava.hlsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
struct LavaVertex {
    position: [f32; 3],
    /// How hot the lava is here, 0..1: hottest where it wells up.
    heat: f32,
    /// Velocity of the surface, world xz, m/s.
    flow: [f32; 2],
    /// 0 in the middle of the lava, 1 at its edge.
    edge: f32,
    _pad: f32,
}

/// One particle emitter. Mirrors `GpuEmitter` in
/// `shaders/effects/particles.hlsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
struct GpuEmitter {
    position: [f32; 3],
    kind: u32,
    radius: f32,
    strength: f32,
    seed: u32,
    /// Index of its first particle among all particles.
    first: u32,
    /// Particles it owns.
    count: u32,
    _pad: [u32; 3],
}

/// Constants for all three shaders. Mirrors `EffectsPass` in
/// `shaders/effects/effects_common.hlsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Pass {
    opaque_color: u32,
    opaque_depth: u32,
    emitters: u32,
    emitter_count: u32,
    /// rgb: illuminance (lux) the lava throws up onto smoke right above
    /// it, w: how strong the current lava burst is (0..1).
    glow: [f32; 4],
}

/// An indexed triangle mesh whose vertices are in a structured buffer.
struct Mesh {
    vertices: Handle<Buffer>,
    indices: Handle<Buffer>,
    index_count: u32,
}

impl Mesh {
    fn upload<V: Pod>(device: &mut Device, name: &str, vertices: &[V], indices: &[u32]) -> Result<Option<Self>> {
        if indices.is_empty() {
            return Ok(None);
        }
        let vertex_buffer = device.create_buffer_with_data(
            &BufferDesc::structured(
                &format!("{name} vertices"),
                vertices.len() as u64,
                size_of::<V>() as u32,
                BufferUsage::SHADER_READ,
            ),
            bytemuck::cast_slice(vertices),
        )?;
        let index_buffer = device.create_buffer_with_data(
            &BufferDesc::raw(&format!("{name} indices"), indices.len() as u64 * 4, BufferUsage::INDEX),
            bytemuck::cast_slice(indices),
        )?;
        device.transition_buffer(vertex_buffer, ResourceState::ShaderRead);
        device.transition_buffer(index_buffer, ResourceState::IndexBuffer);
        Ok(Some(Self { vertices: vertex_buffer, indices: index_buffer, index_count: indices.len() as u32 }))
    }

    fn destroy(self, device: &mut Device) {
        device.destroy_buffer(self.vertices);
        device.destroy_buffer(self.indices);
    }

    fn draw(&self, device: &mut Device, pipeline: Handle<Pipeline>) {
        device.bind_pipeline(pipeline);
        device.set_root_constants(&[device.buffer_srv(self.vertices)]);
        device.bind_index_buffer(self.indices);
        device.draw_indexed(self.index_count, 0, 1);
    }
}

/// The GPU side of [`Effects`].
pub(crate) struct EffectsSystem {
    waterfall: PipelineId,
    lava: PipelineId,
    particles: PipelineId,
    falls: Option<Mesh>,
    lava_mesh: Option<Mesh>,
    /// The emitters, how many there are and how many particles they own.
    emitters: Option<(Handle<Buffer>, u32, u32)>,
    /// Seed of the first lava burst emitter, whose bursts light the smoke.
    burst_seed: Option<u32>,
}

impl EffectsSystem {
    pub(crate) fn new(device: &mut Device, pipelines: &mut Pipelines) -> Result<Self> {
        let targets = vec![Format::Rgba16Float, Targets::GBUFFER_FORMATS[3]];
        let mut raster = |shader: &str, depth, blend| {
            pipelines.raster(
                device,
                RasterDesc {
                    shader: shader.into(),
                    defines: Vec::new(),
                    color_formats: targets.clone(),
                    depth_format: Some(Format::D32Float),
                    depth,
                    cull: CullMode::None,
                    blend,
                },
            )
        };
        Ok(Self {
            waterfall: raster("effects/waterfall.hlsl", DepthMode::TestAndWrite, BlendMode::PremultipliedAlpha)?,
            lava: raster("effects/lava.hlsl", DepthMode::TestAndWrite, BlendMode::Opaque)?,
            particles: raster("effects/particles.hlsl", DepthMode::TestOnly, BlendMode::PremultipliedAlpha)?,
            falls: None,
            lava_mesh: None,
            emitters: None,
            burst_seed: None,
        })
    }

    /// Replaces the effects drawn.
    pub(crate) fn set(&mut self, device: &mut Device, effects: &Effects) -> Result<()> {
        if let Some(mesh) = self.falls.take() {
            mesh.destroy(device);
        }
        if let Some(mesh) = self.lava_mesh.take() {
            mesh.destroy(device);
        }
        if let Some((buffer, _, _)) = self.emitters.take() {
            device.destroy_buffer(buffer);
        }
        let (vertices, indices) = waterfall_mesh(&effects.waterfalls);
        self.falls = Mesh::upload(device, "waterfall", &vertices, &indices)?;
        let (vertices, indices) = lava_mesh(&effects.lava);
        self.lava_mesh = Mesh::upload(device, "lava", &vertices, &indices)?;

        let mut first = 0;
        let emitters: Vec<GpuEmitter> = effects
            .emitters
            .iter()
            .map(|emitter| {
                let count = emitter.particle_count();
                let gpu = gpu_emitter(emitter, first, count);
                first += count;
                gpu
            })
            .collect();
        if first > 0 {
            let buffer = device.create_buffer_with_data(
                &BufferDesc::structured(
                    "particle emitters",
                    emitters.len() as u64,
                    size_of::<GpuEmitter>() as u32,
                    BufferUsage::SHADER_READ,
                ),
                bytemuck::cast_slice(&emitters),
            )?;
            device.transition_buffer(buffer, ResourceState::ShaderRead);
            self.emitters = Some((buffer, emitters.len() as u32, first));
        }
        self.burst_seed = effects
            .emitters
            .iter()
            .find(|emitter| emitter.kind == EmitterKind::LavaBursts)
            .map(|emitter| emitter.seed);
        Ok(())
    }

    /// Whether there is anything to draw.
    pub(crate) fn is_empty(&self) -> bool {
        self.falls.is_none() && self.lava_mesh.is_none() && self.emitters.is_none()
    }

    /// Draws everything over the lit scene in `targets.scene_color`.
    /// `opaque_copied` says whether `targets.opaque_color` and
    /// `opaque_depth` already hold the scene as it was before any water
    /// was drawn; if not they are copied now. `time` is the frame's time in
    /// seconds.
    pub(crate) fn render(
        &mut self,
        device: &mut Device,
        pipelines: &Pipelines,
        targets: &Targets,
        opaque_copied: bool,
        time: f32,
    ) -> Result<()> {
        if self.is_empty() {
            return Ok(());
        }
        let scope = device.begin_scope("Waterfalls, lava and particles");
        if !opaque_copied {
            device.copy_texture(targets.scene_color, targets.opaque_color);
            device.copy_texture(targets.depth, targets.opaque_depth);
        }
        device.read_textures(&[targets.opaque_color, targets.opaque_depth]);
        device.bind_render_targets(
            &[ColorTarget::load(targets.scene_color), ColorTarget::load(targets.motion)],
            Some(DepthTarget { texture: targets.depth, clear: false }),
        );
        // The lava lights the smoke above it, more so in a burst.
        let burst = self.burst_seed.map_or(0.0, |seed| lava_burst_glow(seed, time));
        let glow = vec3(1.0, 0.36, 0.08) * 60.0 * (1.0 + 2.5 * burst);
        let (emitters, emitter_count, particles) = match self.emitters {
            Some((buffer, count, particles)) => (device.buffer_srv(buffer), count, particles),
            None => (u32::MAX, 0, 0),
        };
        device.set_pass_constants(&Pass {
            opaque_color: device.texture_srv(targets.opaque_color),
            opaque_depth: device.texture_srv(targets.opaque_depth),
            emitters,
            emitter_count,
            glow: glow.extend(burst).to_array(),
        })?;
        if let Some(mesh) = &self.lava_mesh {
            mesh.draw(device, pipelines.get(self.lava));
        }
        if let Some(mesh) = &self.falls {
            mesh.draw(device, pipelines.get(self.waterfall));
        }
        if particles > 0 {
            device.bind_pipeline(pipelines.get(self.particles));
            device.draw(6 * particles, 1);
        }
        device.end_scope(scope);
        Ok(())
    }
}

fn gpu_emitter(emitter: &Emitter, first: u32, count: u32) -> GpuEmitter {
    GpuEmitter {
        position: emitter.position.to_array(),
        kind: match emitter.kind {
            EmitterKind::Smoke => 0,
            EmitterKind::Steam => 1,
            EmitterKind::Mist => 2,
            EmitterKind::LavaBursts => 3,
        },
        radius: emitter.radius,
        strength: emitter.strength,
        seed: emitter.seed,
        first,
        count,
        _pad: [0; 3],
    }
}

/// A horizontal unit vector along `direction` (xz), or `fallback` where it
/// points straight up or down.
fn horizontal(direction: Vec3, fallback: Vec2) -> Vec2 {
    vec2(direction.x, direction.z).try_normalize().unwrap_or(fallback)
}

/// Ribbons for all the waterfalls: two vertices per center-line point.
fn waterfall_mesh(falls: &[Waterfall]) -> (Vec<FallVertex>, Vec<u32>) {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    for fall in falls {
        let points = &fall.points;
        if points.len() < 2 {
            continue;
        }
        let top = points[0].y;
        let bottom = points[points.len() - 1].y;
        let first = vertices.len() as u32;
        let mut heading = horizontal(points[1] - points[0], Vec2::X);
        let mut along = 0.0;
        for (k, &point) in points.iter().enumerate() {
            if k > 0 {
                along += point.distance(points[k - 1]);
            }
            let before = points[k.saturating_sub(1)];
            let after = points[(k + 1).min(points.len() - 1)];
            let tangent = (after - before).try_normalize().unwrap_or(Vec3::NEG_Y);
            heading = horizontal(tangent, heading);
            let across = vec3(-heading.y, 0.0, heading.x);
            // Facing out over the drop, away from the rock.
            let mut normal = across.cross(tangent).normalize_or(Vec3::Y);
            if normal.dot(vec3(heading.x, 0.3, heading.y)) < 0.0 {
                normal = -normal;
            }
            let fallen = top - point.y;
            // Falling water spreads, most of it in the first tens of meters.
            let width = fall.width * (1.0 + 1.5 * (1.0 - (-fallen / 30.0).exp()));
            for side in [-1.0f32, 1.0] {
                vertices.push(FallVertex {
                    position: (point + across * (0.5 * width * side)).to_array(),
                    along,
                    normal: normal.to_array(),
                    across: side,
                    fallen,
                    remaining: point.y - bottom,
                    width,
                    speed: fall.speed,
                });
            }
        }
        for k in 0..points.len() as u32 - 1 {
            let (a, b) = (first + 2 * k, first + 2 * k + 1);
            indices.extend([a, b, a + 2, a + 2, b, b + 2]);
        }
    }
    (vertices, indices)
}

/// Discs for the lava lakes and ribbons for the flows.
fn lava_mesh(lava: &[Lava]) -> (Vec<LavaVertex>, Vec<u32>) {
    const SEGMENTS: u32 = 72;
    const RINGS: u32 = 8;
    const ACROSS: u32 = 5;
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    for item in lava {
        let first = vertices.len() as u32;
        match item {
            Lava::Lake { center, radius } => {
                // Wider than the lake, to run under the crater walls.
                let outer = radius * 1.2;
                for ring in 0..=RINGS {
                    let t = ring as f32 / RINGS as f32;
                    for segment in 0..SEGMENTS {
                        let angle = segment as f32 / SEGMENTS as f32 * std::f32::consts::TAU;
                        let out = vec2(angle.cos(), angle.sin());
                        let offset = out * outer * t;
                        // Slow convection from the middle out to the walls.
                        let flow = out * 0.25 * t;
                        vertices.push(LavaVertex {
                            position: [center.x + offset.x, center.y, center.z + offset.y],
                            heat: 1.0 - 0.45 * t * t,
                            flow: flow.to_array(),
                            edge: t,
                            _pad: 0.0,
                        });
                    }
                }
                for ring in 0..RINGS {
                    for segment in 0..SEGMENTS {
                        let next = (segment + 1) % SEGMENTS;
                        let a = first + ring * SEGMENTS + segment;
                        let b = first + ring * SEGMENTS + next;
                        let c = a + SEGMENTS;
                        let d = b + SEGMENTS;
                        indices.extend([a, c, b, b, c, d]);
                    }
                }
            }
            Lava::Flow { points, width } => {
                if points.len() < 2 {
                    continue;
                }
                let count = points.len();
                let mut heading = horizontal(points[1] - points[0], Vec2::X);
                for (k, &point) in points.iter().enumerate() {
                    let before = points[k.saturating_sub(2)];
                    let after = points[(k + 2).min(count - 1)];
                    let run = after - before;
                    heading = horizontal(run, heading);
                    let slope = (before.y - after.y).max(0.0) / vec2(run.x, run.z).length().max(1.0);
                    // Steeper ground, faster lava.
                    let speed = (0.4 + 8.0 * slope).min(4.0);
                    let progress = k as f32 / (count - 1) as f32;
                    let across = vec2(-heading.y, heading.x);
                    for side in 0..ACROSS {
                        let s = side as f32 / (ACROSS - 1) as f32 * 2.0 - 1.0;
                        let offset = across * (0.55 * width * s);
                        // Fastest and hottest mid-stream; it cools on its way.
                        let flow = heading * speed * (1.0 - 0.6 * s * s);
                        vertices.push(LavaVertex {
                            position: [point.x + offset.x, point.y, point.z + offset.y],
                            heat: (1.0 - 0.5 * s * s) * (1.0 - 0.35 * progress),
                            flow: flow.to_array(),
                            edge: s.abs(),
                            _pad: 0.0,
                        });
                    }
                }
                for k in 0..count as u32 - 1 {
                    for side in 0..ACROSS - 1 {
                        let a = first + k * ACROSS + side;
                        let b = a + 1;
                        let c = a + ACROSS;
                        let d = c + 1;
                        indices.extend([a, c, b, b, c, d]);
                    }
                }
            }
        }
    }
    (vertices, indices)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_match_the_shaders() {
        assert_eq!(size_of::<FallVertex>(), 48);
        assert_eq!(size_of::<LavaVertex>(), 32);
        assert_eq!(size_of::<GpuEmitter>(), 48);
        assert_eq!(size_of::<Pass>(), 32);
    }

    #[test]
    fn waterfall_ribbon_faces_out_over_the_drop() {
        // Straight down a cliff, heading east over the lip.
        let points = vec![vec3(0.0, 50.0, 0.0), vec3(1.0, 45.0, 0.0), vec3(1.5, 30.0, 0.0), vec3(1.6, 10.0, 0.0)];
        let (vertices, indices) = waterfall_mesh(&[Waterfall { points, width: 4.0, speed: 2.0 }]);
        assert_eq!(vertices.len(), 8);
        assert_eq!(indices.len(), 18);
        for vertex in &vertices {
            assert!(vertex.normal[0] > 0.5, "normal {:?} faces the rock", vertex.normal);
        }
        assert_eq!(vertices[7].remaining, 0.0);
        assert_eq!(vertices[0].fallen, 0.0);
        // It spreads as it falls.
        assert!(vertices[6].width > vertices[0].width);
    }

    #[test]
    fn lava_meshes_cover_lakes_and_flows() {
        let lake = Lava::Lake { center: vec3(0.0, 300.0, 0.0), radius: 100.0 };
        let flow = Lava::Flow {
            points: (0..10).map(|k| vec3(k as f32 * 4.0, 300.0 - k as f32, 0.0)).collect(),
            width: 12.0,
        };
        let (vertices, indices) = lava_mesh(&[lake, flow]);
        assert_eq!(vertices.len(), 9 * 72 + 10 * 5);
        assert!(indices.iter().all(|&index| (index as usize) < vertices.len()));
        assert!(vertices.iter().all(|vertex| (0.0..=1.0).contains(&vertex.heat)));
    }
}
