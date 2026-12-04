//! The render graph.
//!
//! Each frame, the renderer declares passes together with the resources they
//! read and write, then hands the graph to [`RenderGraph::execute`]. The
//! graph:
//!
//! - **culls** passes whose results nothing uses: a pass runs only if it
//!   writes an imported resource (one that outlives the frame), is marked
//!   with [`PassBuilder::keep`], or writes something such a pass reads;
//! - **allocates** the frame's temporary ("transient") textures and buffers
//!   from a [`TransientPool`] kept between frames, giving two transients the
//!   same GPU resource when their lifetimes do not overlap;
//! - **transitions** every resource into the state each pass needs before it
//!   runs;
//! - **times** every pass on the GPU, under the pass's name.
//!
//! Passes run in the order they were declared, on one command list.
//!
//! ```
//! # use tarn_graph::*;
//! # use tarn_rhi::{Format, TextureDesc, TextureUsage};
//! # fn frame<B: Backend>(backend: &mut B, pool: &mut TransientPool<B>, color: B::Texture)
//! #     -> tarn_core::Result<()> {
//! let mut graph = RenderGraph::new();
//! let scene = graph.import_texture("scene color", color);
//! let usage = TextureUsage::SAMPLED | TextureUsage::STORAGE;
//! let half = graph.create_texture(TextureDesc::new_2d("half", 960, 540, Format::Rgba16Float, usage));
//! graph.pass("Downsample").read(scene).write(half).run(move |pass| {
//!     let (_input, _output) = (pass.texture(scene), pass.texture(half));
//!     // ... record the dispatch with pass.backend() ...
//!     Ok(())
//! });
//! graph.pass("Composite").read(half).write(scene).run(|_pass| Ok(()));
//! graph.execute(backend, pool)?;
//! # Ok(())
//! # }
//! ```
//!
//! Design: `docs/design/03-render-graph-and-shaders.md`.

use std::fmt;

use tarn_core::{Error, Handle, Result};
use tarn_rhi::{Buffer, BufferDesc, Device, GpuScope, ResourceState, Texture, TextureDesc};

/// What the graph needs from the GPU layer: creating and destroying
/// resources, transitioning them, and timing passes. [`Device`] is the real
/// one; tests use a recording stand-in.
pub trait Backend {
    /// A texture as the backend names it.
    type Texture: Copy + PartialEq + fmt::Debug;
    /// A buffer as the backend names it.
    type Buffer: Copy + PartialEq + fmt::Debug;
    /// What [`begin_pass`](Self::begin_pass) returns to end the pass with.
    type Scope;

    /// Creates a texture.
    fn create_texture(&mut self, desc: &TextureDesc) -> Result<Self::Texture>;
    /// Destroys a texture once the GPU is done with it.
    fn destroy_texture(&mut self, texture: Self::Texture);
    /// Creates a buffer.
    fn create_buffer(&mut self, desc: &BufferDesc) -> Result<Self::Buffer>;
    /// Destroys a buffer once the GPU is done with it.
    fn destroy_buffer(&mut self, buffer: Self::Buffer);
    /// Moves a texture into `state`.
    fn transition_texture(&mut self, texture: Self::Texture, state: ResourceState);
    /// Moves a buffer into `state`.
    fn transition_buffer(&mut self, buffer: Self::Buffer, state: ResourceState);
    /// Starts timing a pass.
    fn begin_pass(&mut self, name: &'static str) -> Self::Scope;
    /// Stops timing a pass.
    fn end_pass(&mut self, scope: Self::Scope);
}

impl Backend for Device {
    type Texture = Handle<Texture>;
    type Buffer = Handle<Buffer>;
    type Scope = GpuScope;

    fn create_texture(&mut self, desc: &TextureDesc) -> Result<Self::Texture> {
        Device::create_texture(self, desc)
    }
    fn destroy_texture(&mut self, texture: Self::Texture) {
        Device::destroy_texture(self, texture);
    }
    fn create_buffer(&mut self, desc: &BufferDesc) -> Result<Self::Buffer> {
        Device::create_buffer(self, desc)
    }
    fn destroy_buffer(&mut self, buffer: Self::Buffer) {
        Device::destroy_buffer(self, buffer);
    }
    fn transition_texture(&mut self, texture: Self::Texture, state: ResourceState) {
        Device::transition_texture(self, texture, state);
    }
    fn transition_buffer(&mut self, buffer: Self::Buffer, state: ResourceState) {
        Device::transition_buffer(self, buffer, state);
    }
    fn begin_pass(&mut self, name: &'static str) -> Self::Scope {
        self.begin_scope(name)
    }
    fn end_pass(&mut self, scope: Self::Scope) {
        self.end_scope(scope);
    }
}

/// A texture in a [`RenderGraph`], imported or transient. Only meaningful
/// in the graph that made it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TextureId(u32);

/// A buffer in a [`RenderGraph`], imported or transient. Only meaningful in
/// the graph that made it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BufferId(u32);

/// How a pass uses a resource.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Read in a shader (sampled texture, structured or raw buffer).
    Read,
    /// Written (and perhaps read) in a shader as an unordered-access view.
    Write,
    /// Drawn into as a color target.
    RenderTarget,
    /// Drawn into (and depth-tested against) as a depth target.
    DepthWrite,
    /// The source of a copy.
    CopySource,
    /// The destination of a copy.
    CopyDest,
}

impl Access {
    /// Whether the pass changes the resource's contents.
    pub fn writes(self) -> bool {
        matches!(self, Self::Write | Self::RenderTarget | Self::DepthWrite | Self::CopyDest)
    }

    /// The state the resource must be in during the pass.
    pub fn state(self) -> ResourceState {
        match self {
            Self::Read => ResourceState::ShaderRead,
            Self::Write => ResourceState::UnorderedAccess,
            Self::RenderTarget => ResourceState::RenderTarget,
            Self::DepthWrite => ResourceState::DepthWrite,
            Self::CopySource => ResourceState::CopySource,
            Self::CopyDest => ResourceState::CopyDest,
        }
    }
}

/// Where a resource comes from.
enum Source<T, D> {
    /// Made outside the graph and kept after it: results that later frames
    /// or the screen use.
    Imported(T),
    /// Lives for this frame only; the graph supplies the memory.
    Transient(D),
}

struct Resource<T, D> {
    name: String,
    source: Source<T, D>,
}

/// Something a pass touches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Texture(u32),
    Buffer(u32),
}

type Record<'a, B> = Box<dyn FnOnce(&mut PassContext<'_, B>) -> Result<()> + 'a>;

struct Pass<'a, B: Backend> {
    name: &'static str,
    accesses: Vec<(Target, Access)>,
    keep: bool,
    record: Option<Record<'a, B>>,
}

/// One frame's passes and resources. Declare everything, then
/// [`execute`](Self::execute).
pub struct RenderGraph<'a, B: Backend> {
    textures: Vec<Resource<B::Texture, TextureDesc>>,
    buffers: Vec<Resource<B::Buffer, BufferDesc>>,
    passes: Vec<Pass<'a, B>>,
}

impl<B: Backend> Default for RenderGraph<'_, B> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'a, B: Backend> RenderGraph<'a, B> {
    /// An empty graph.
    pub fn new() -> Self {
        Self { textures: Vec::new(), buffers: Vec::new(), passes: Vec::new() }
    }

    /// Brings in a texture that exists outside the graph. Passes that write
    /// it are never culled.
    pub fn import_texture(&mut self, name: &str, texture: B::Texture) -> TextureId {
        self.textures.push(Resource { name: name.to_owned(), source: Source::Imported(texture) });
        TextureId(self.textures.len() as u32 - 1)
    }

    /// Declares a texture for this frame only. Its contents are undefined
    /// until a pass writes it.
    pub fn create_texture(&mut self, desc: TextureDesc) -> TextureId {
        self.textures.push(Resource { name: desc.name.clone(), source: Source::Transient(desc) });
        TextureId(self.textures.len() as u32 - 1)
    }

    /// Brings in a buffer that exists outside the graph. Passes that write
    /// it are never culled.
    pub fn import_buffer(&mut self, name: &str, buffer: B::Buffer) -> BufferId {
        self.buffers.push(Resource { name: name.to_owned(), source: Source::Imported(buffer) });
        BufferId(self.buffers.len() as u32 - 1)
    }

    /// Declares a buffer for this frame only. Its contents are undefined
    /// until a pass writes it.
    pub fn create_buffer(&mut self, desc: BufferDesc) -> BufferId {
        self.buffers.push(Resource { name: desc.name.clone(), source: Source::Transient(desc) });
        BufferId(self.buffers.len() as u32 - 1)
    }

    /// Starts declaring a pass named `name` (also the name its GPU time is
    /// reported under). Finish with [`PassBuilder::run`].
    pub fn pass(&mut self, name: &'static str) -> PassBuilder<'_, 'a, B> {
        PassBuilder { graph: self, name, accesses: Vec::new(), keep: false }
    }

    /// The passes that must run, by index: those with effects outside the
    /// graph, and those whose results they read.
    fn needed_passes(&self) -> Result<Vec<bool>> {
        let imported = |target: Target| match target {
            Target::Texture(index) => {
                matches!(self.textures[index as usize].source, Source::Imported(_))
            }
            Target::Buffer(index) => {
                matches!(self.buffers[index as usize].source, Source::Imported(_))
            }
        };
        let mut needed: Vec<bool> = self
            .passes
            .iter()
            .map(|pass| {
                pass.keep
                    || pass
                        .accesses
                        .iter()
                        .any(|&(target, access)| access.writes() && imported(target))
            })
            .collect();
        // Walk backward: whatever a needed pass reads, the earlier passes
        // that wrote it are needed too.
        for index in (0..self.passes.len()).rev() {
            if !needed[index] {
                continue;
            }
            // Writes count too: a pass that draws over part of a target
            // keeps the rest of what earlier passes put there.
            for &(target, access) in &self.passes[index].accesses {
                let mut written = false;
                for earlier in (0..index).rev() {
                    let writes_it = self.passes[earlier]
                        .accesses
                        .iter()
                        .any(|&(other, access)| other == target && access.writes());
                    if writes_it {
                        needed[earlier] = true;
                        written = true;
                    }
                }
                let transient = !imported(target);
                if transient && !written && access == Access::Read {
                    return Err(Error::Config(format!(
                        "render graph: pass \"{}\" reads \"{}\" before any pass writes it",
                        self.passes[index].name,
                        self.target_name(target)
                    )));
                }
            }
        }
        Ok(needed)
    }

    fn target_name(&self, target: Target) -> &str {
        match target {
            Target::Texture(index) => &self.textures[index as usize].name,
            Target::Buffer(index) => &self.buffers[index as usize].name,
        }
    }

    /// Culls, allocates and runs the passes, in declaration order, and
    /// returns what it did.
    pub fn execute(mut self, backend: &mut B, pool: &mut TransientPool<B>) -> Result<GraphReport> {
        let needed = self.needed_passes()?;
        let order: Vec<usize> = (0..self.passes.len()).filter(|&index| needed[index]).collect();

        // Each transient's first and last use, in positions of `order`.
        let mut texture_life = vec![None::<(usize, usize)>; self.textures.len()];
        let mut buffer_life = vec![None::<(usize, usize)>; self.buffers.len()];
        for (position, &index) in order.iter().enumerate() {
            for &(target, _) in &self.passes[index].accesses {
                let life = match target {
                    Target::Texture(i) => &mut texture_life[i as usize],
                    Target::Buffer(i) => &mut buffer_life[i as usize],
                };
                *life = Some(life.map_or((position, position), |(first, _)| (first, position)));
            }
        }

        pool.begin_frame(backend);
        let mut textures = vec![None; self.textures.len()];
        for (index, resource) in self.textures.iter().enumerate() {
            textures[index] = match (&resource.source, texture_life[index]) {
                (Source::Imported(texture), _) => Some(*texture),
                (Source::Transient(desc), Some(life)) => Some(pool.texture(backend, desc, life)?),
                (Source::Transient(_), None) => None,
            };
        }
        let mut buffers = vec![None; self.buffers.len()];
        for (index, resource) in self.buffers.iter().enumerate() {
            buffers[index] = match (&resource.source, buffer_life[index]) {
                (Source::Imported(buffer), _) => Some(*buffer),
                (Source::Transient(desc), Some(life)) => Some(pool.buffer(backend, desc, life)?),
                (Source::Transient(_), None) => None,
            };
        }

        let mut report = GraphReport {
            passes: self.passes.iter().zip(&needed).map(|(pass, &run)| (pass.name, run)).collect(),
            transient_textures: texture_life
                .iter()
                .zip(&self.textures)
                .filter(|(life, resource)| {
                    life.is_some() && matches!(resource.source, Source::Transient(_))
                })
                .count(),
            pooled_textures: pool.textures.len(),
        };
        for &index in &order {
            let pass = &mut self.passes[index];
            for &(target, access) in &pass.accesses {
                match target {
                    Target::Texture(i) => backend.transition_texture(
                        textures[i as usize].expect("used, so allocated"),
                        access.state(),
                    ),
                    Target::Buffer(i) => backend.transition_buffer(
                        buffers[i as usize].expect("used, so allocated"),
                        access.state(),
                    ),
                }
            }
            let scope = backend.begin_pass(pass.name);
            let record = pass.record.take().expect("each pass runs once");
            let mut context = PassContext { backend, textures: &textures, buffers: &buffers };
            let result = record(&mut context);
            backend.end_pass(scope);
            result?;
        }
        report.pooled_textures = pool.textures.len();
        Ok(report)
    }
}

/// Declares how a pass uses resources; [`run`](Self::run) adds it to the
/// graph.
pub struct PassBuilder<'g, 'a, B: Backend> {
    graph: &'g mut RenderGraph<'a, B>,
    name: &'static str,
    accesses: Vec<(Target, Access)>,
    keep: bool,
}

impl<'a, B: Backend> PassBuilder<'_, 'a, B> {
    /// The pass uses `texture` as `access`.
    pub fn texture(mut self, texture: TextureId, access: Access) -> Self {
        self.accesses.push((Target::Texture(texture.0), access));
        self
    }

    /// The pass uses `buffer` as `access`.
    pub fn buffer(mut self, buffer: BufferId, access: Access) -> Self {
        self.accesses.push((Target::Buffer(buffer.0), access));
        self
    }

    /// The pass reads `texture` in a shader.
    pub fn read(self, texture: TextureId) -> Self {
        self.texture(texture, Access::Read)
    }

    /// The pass writes `texture` in a shader (unordered access).
    pub fn write(self, texture: TextureId) -> Self {
        self.texture(texture, Access::Write)
    }

    /// The pass runs even if nothing reads what it writes (it has effects
    /// the graph cannot see, such as reading back to the CPU).
    pub fn keep(mut self) -> Self {
        self.keep = true;
        self
    }

    /// Adds the pass, with the code that records it.
    pub fn run(self, record: impl FnOnce(&mut PassContext<'_, B>) -> Result<()> + 'a) {
        self.graph.passes.push(Pass {
            name: self.name,
            accesses: self.accesses,
            keep: self.keep,
            record: Some(Box::new(record)),
        });
    }
}

/// What a pass's recording code gets: the backend, and the real resources
/// behind the graph's ids.
pub struct PassContext<'r, B: Backend> {
    backend: &'r mut B,
    textures: &'r [Option<B::Texture>],
    buffers: &'r [Option<B::Buffer>],
}

impl<B: Backend> PassContext<'_, B> {
    /// The backend (the [`Device`]) to record with.
    pub fn backend(&mut self) -> &mut B {
        self.backend
    }

    /// The texture behind `id`.
    ///
    /// # Panics
    ///
    /// If the pass did not declare that it uses `id`.
    pub fn texture(&self, id: TextureId) -> B::Texture {
        self.textures[id.0 as usize].expect("the pass did not declare this texture")
    }

    /// The buffer behind `id`.
    ///
    /// # Panics
    ///
    /// If the pass did not declare that it uses `id`.
    pub fn buffer(&self, id: BufferId) -> B::Buffer {
        self.buffers[id.0 as usize].expect("the pass did not declare this buffer")
    }
}

/// What [`RenderGraph::execute`] did, for logs and the viewer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GraphReport {
    /// Every declared pass in order, and whether it ran.
    pub passes: Vec<(&'static str, bool)>,
    /// Transient textures the frame used.
    pub transient_textures: usize,
    /// GPU textures the pool holds for them (fewer when lifetimes allowed
    /// sharing).
    pub pooled_textures: usize,
}

impl fmt::Display for GraphReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ran = self.passes.iter().filter(|(_, ran)| *ran).count();
        write!(
            f,
            "{ran} of {} passes ran; {} transient textures in {} GPU textures",
            self.passes.len(),
            self.transient_textures,
            self.pooled_textures
        )?;
        let culled: Vec<&str> =
            self.passes.iter().filter(|(_, ran)| !ran).map(|(name, _)| *name).collect();
        if !culled.is_empty() {
            write!(f, "; culled: {}", culled.join(", "))?;
        }
        Ok(())
    }
}

/// Frames a pooled resource may go unused before it is freed.
const POOL_KEEP_FRAMES: u64 = 8;

struct Pooled<T, D> {
    desc: D,
    resource: T,
    /// The last frame that used it.
    frame: u64,
    /// Position in this frame's pass order after which it is free again,
    /// if this frame already uses it.
    busy_until: Option<usize>,
}

/// The GPU resources behind transient textures and buffers, kept from frame
/// to frame so they are not recreated every time.
pub struct TransientPool<B: Backend> {
    textures: Vec<Pooled<B::Texture, TextureDesc>>,
    buffers: Vec<Pooled<B::Buffer, BufferDesc>>,
    frame: u64,
}

impl<B: Backend> Default for TransientPool<B> {
    fn default() -> Self {
        Self::new()
    }
}

impl<B: Backend> TransientPool<B> {
    /// An empty pool.
    pub fn new() -> Self {
        Self { textures: Vec::new(), buffers: Vec::new(), frame: 0 }
    }

    /// Frees everything (after a resize, say).
    pub fn clear(&mut self, backend: &mut B) {
        for entry in self.textures.drain(..) {
            backend.destroy_texture(entry.resource);
        }
        for entry in self.buffers.drain(..) {
            backend.destroy_buffer(entry.resource);
        }
    }

    /// Starts a frame: frees what has gone unused for a while and marks the
    /// rest free.
    fn begin_frame(&mut self, backend: &mut B) {
        self.frame += 1;
        let frame = self.frame;
        self.textures.retain(|entry| {
            let keep = frame - entry.frame <= POOL_KEEP_FRAMES;
            if !keep {
                backend.destroy_texture(entry.resource);
            }
            keep
        });
        self.buffers.retain(|entry| {
            let keep = frame - entry.frame <= POOL_KEEP_FRAMES;
            if !keep {
                backend.destroy_buffer(entry.resource);
            }
            keep
        });
        for entry in &mut self.textures {
            entry.busy_until = None;
        }
        for entry in &mut self.buffers {
            entry.busy_until = None;
        }
    }

    /// A texture matching `desc` (apart from its name) that is free over
    /// `life`, made if there is none.
    fn texture(
        &mut self,
        backend: &mut B,
        desc: &TextureDesc,
        life: (usize, usize),
    ) -> Result<B::Texture> {
        let same = |pooled: &TextureDesc| TextureDesc { name: String::new(), ..pooled.clone() };
        let wanted = same(desc);
        let frame = self.frame;
        let free = self.textures.iter_mut().find(|entry| {
            same(&entry.desc) == wanted && entry.busy_until.is_none_or(|until| until < life.0)
        });
        if let Some(entry) = free {
            entry.busy_until = Some(life.1);
            entry.frame = frame;
            return Ok(entry.resource);
        }
        let resource = backend.create_texture(desc)?;
        self.textures.push(Pooled {
            desc: desc.clone(),
            resource,
            frame,
            busy_until: Some(life.1),
        });
        Ok(resource)
    }

    /// A buffer matching `desc` (apart from its name) that is free over
    /// `life`, made if there is none.
    fn buffer(
        &mut self,
        backend: &mut B,
        desc: &BufferDesc,
        life: (usize, usize),
    ) -> Result<B::Buffer> {
        let same = |pooled: &BufferDesc| BufferDesc { name: String::new(), ..pooled.clone() };
        let wanted = same(desc);
        let frame = self.frame;
        let free = self.buffers.iter_mut().find(|entry| {
            same(&entry.desc) == wanted && entry.busy_until.is_none_or(|until| until < life.0)
        });
        if let Some(entry) = free {
            entry.busy_until = Some(life.1);
            entry.frame = frame;
            return Ok(entry.resource);
        }
        let resource = backend.create_buffer(desc)?;
        self.buffers.push(Pooled { desc: desc.clone(), resource, frame, busy_until: Some(life.1) });
        Ok(resource)
    }
}

#[cfg(test)]
mod tests;
