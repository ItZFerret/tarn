use std::cell::RefCell;
use std::rc::Rc;

use tarn_rhi::{BufferUsage, Format, TextureUsage};

use super::*;

/// A backend that hands out numbers and writes down what it was asked.
#[derive(Default)]
struct Recorder {
    next: u32,
    log: Vec<String>,
}

impl Backend for Recorder {
    type Texture = u32;
    type Buffer = u32;
    type Scope = &'static str;

    fn create_texture(&mut self, desc: &TextureDesc) -> Result<u32> {
        self.next += 1;
        self.log.push(format!("create {} as {}", desc.name, self.next));
        Ok(self.next)
    }
    fn destroy_texture(&mut self, texture: u32) {
        self.log.push(format!("destroy {texture}"));
    }
    fn create_buffer(&mut self, desc: &BufferDesc) -> Result<u32> {
        self.next += 1;
        self.log.push(format!("create {} as {}", desc.name, self.next));
        Ok(self.next)
    }
    fn destroy_buffer(&mut self, buffer: u32) {
        self.log.push(format!("destroy {buffer}"));
    }
    fn transition_texture(&mut self, texture: u32, state: ResourceState) {
        self.log.push(format!("texture {texture} to {state:?}"));
    }
    fn transition_buffer(&mut self, buffer: u32, state: ResourceState) {
        self.log.push(format!("buffer {buffer} to {state:?}"));
    }
    fn begin_pass(&mut self, name: &'static str) -> &'static str {
        self.log.push(format!("begin {name}"));
        name
    }
    fn end_pass(&mut self, name: &'static str) {
        self.log.push(format!("end {name}"));
    }
}

fn texture(name: &str) -> TextureDesc {
    TextureDesc::new_2d(
        name,
        64,
        64,
        Format::Rgba16Float,
        TextureUsage::SAMPLED | TextureUsage::STORAGE,
    )
}

/// Records which passes ran, in order.
fn tracker() -> Rc<RefCell<Vec<&'static str>>> {
    Rc::new(RefCell::new(Vec::new()))
}

#[test]
fn passes_nothing_uses_are_culled() {
    let (mut backend, mut pool) = (Recorder::default(), TransientPool::new());
    let ran = tracker();
    let mut graph = RenderGraph::new();
    let output = graph.import_texture("output", 100);
    let a = graph.create_texture(texture("a"));
    let unused = graph.create_texture(texture("unused"));
    for (name, reads, writes) in
        [("make a", None, a), ("make unused", None, unused), ("use a", Some(a), output)]
    {
        let ran = ran.clone();
        let mut pass = graph.pass(name).write(writes);
        if let Some(input) = reads {
            pass = pass.read(input);
        }
        pass.run(move |_| {
            ran.borrow_mut().push(name);
            Ok(())
        });
    }
    let report = graph.execute(&mut backend, &mut pool).expect("valid graph");
    assert_eq!(*ran.borrow(), ["make a", "use a"]);
    assert_eq!(report.passes, [("make a", true), ("make unused", false), ("use a", true)]);
    assert!(!backend.log.iter().any(|line| line.contains("create unused")));
    assert!(report.to_string().contains("culled: make unused"));
}

#[test]
fn kept_passes_run_even_if_unread() {
    let (mut backend, mut pool) = (Recorder::default(), TransientPool::new());
    let mut graph = RenderGraph::new();
    let scratch = graph.create_texture(texture("scratch"));
    graph.pass("readback").write(scratch).keep().run(|_| Ok(()));
    let report = graph.execute(&mut backend, &mut pool).expect("valid graph");
    assert_eq!(report.passes, [("readback", true)]);
}

#[test]
fn transients_share_memory_when_lifetimes_do_not_overlap() {
    let (mut backend, mut pool) = (Recorder::default(), TransientPool::new());
    let resolved = Rc::new(RefCell::new(Vec::new()));
    let mut graph = RenderGraph::new();
    let output = graph.import_texture("output", 100);
    let a = graph.create_texture(texture("a"));
    let b = graph.create_texture(texture("b"));
    let c = graph.create_texture(texture("c"));
    // a lives over passes 0-1, b over 1-2, c over 2-3: a and c can share.
    graph.pass("0").write(a).run(|_| Ok(()));
    let seen = resolved.clone();
    graph.pass("1").read(a).write(b).run(move |pass| {
        seen.borrow_mut().extend([pass.texture(a), pass.texture(b)]);
        Ok(())
    });
    let seen = resolved.clone();
    graph.pass("2").read(b).write(c).run(move |pass| {
        seen.borrow_mut().push(pass.texture(c));
        Ok(())
    });
    graph.pass("3").read(c).write(output).run(|_| Ok(()));
    let report = graph.execute(&mut backend, &mut pool).expect("valid graph");
    let resolved = resolved.borrow();
    assert_ne!(resolved[0], resolved[1], "a and b overlap");
    assert_eq!(resolved[0], resolved[2], "c reuses a");
    assert_eq!(report.transient_textures, 3);
    assert_eq!(report.pooled_textures, 2);
}

#[test]
fn the_pool_survives_frames_and_frees_what_goes_unused() {
    let (mut backend, mut pool) = (Recorder::default(), TransientPool::new());
    let frame = |backend: &mut Recorder, pool: &mut TransientPool<Recorder>, use_it: bool| {
        let mut graph = RenderGraph::new();
        let output = graph.import_texture("output", 100);
        if use_it {
            let a = graph.create_texture(texture("a"));
            graph.pass("make").write(a).run(|_| Ok(()));
            graph.pass("use").read(a).write(output).run(|_| Ok(()));
        }
        graph.execute(backend, pool).expect("valid graph");
    };
    frame(&mut backend, &mut pool, true);
    frame(&mut backend, &mut pool, true);
    let creations =
        |backend: &Recorder| backend.log.iter().filter(|line| line.starts_with("create")).count();
    assert_eq!(creations(&backend), 1, "the second frame reuses the first one's texture");
    for _ in 0..=POOL_KEEP_FRAMES {
        frame(&mut backend, &mut pool, false);
    }
    assert!(backend.log.iter().any(|line| line == "destroy 1"));
}

#[test]
fn resources_are_transitioned_before_each_pass() {
    let (mut backend, mut pool) = (Recorder::default(), TransientPool::new());
    let mut graph = RenderGraph::new();
    let output = graph.import_texture("output", 100);
    let list = graph.create_buffer(BufferDesc::structured("list", 16, 4, BufferUsage::SHADER_READ));
    graph.pass("fill").buffer(list, Access::Write).run(|_| Ok(()));
    graph
        .pass("draw")
        .buffer(list, Access::Read)
        .texture(output, Access::RenderTarget)
        .run(|_| Ok(()));
    graph.execute(&mut backend, &mut pool).expect("valid graph");
    let log: Vec<&str> = backend.log.iter().map(String::as_str).collect();
    assert_eq!(
        log,
        [
            "create list as 1",
            "buffer 1 to UnorderedAccess",
            "begin fill",
            "end fill",
            "buffer 1 to ShaderRead",
            "texture 100 to RenderTarget",
            "begin draw",
            "end draw",
        ]
    );
}

#[test]
fn reading_a_transient_nobody_wrote_is_an_error() {
    let (mut backend, mut pool) = (Recorder::default(), TransientPool::new());
    let mut graph = RenderGraph::new();
    let output = graph.import_texture("output", 100);
    let never = graph.create_texture(texture("never written"));
    graph.pass("use").read(never).write(output).run(|_| Ok(()));
    let error = graph.execute(&mut backend, &mut pool).expect_err("invalid graph");
    assert!(error.to_string().contains("never written"));
}

#[test]
fn a_failing_pass_still_ends_its_timing_scope() {
    let (mut backend, mut pool) = (Recorder::default(), TransientPool::new());
    let mut graph = RenderGraph::new();
    let output = graph.import_texture("output", 100);
    graph.pass("broken").write(output).run(|_| Err(Error::Unsupported("test".into())));
    assert!(graph.execute(&mut backend, &mut pool).is_err());
    assert_eq!(backend.log.last().map(String::as_str), Some("end broken"));
}
