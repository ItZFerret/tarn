//! Shader compilation: HLSL in, DXIL out.
//!
//! Tarn's shaders are HLSL 2021 files under the repository's `shaders/`
//! directory, compiled at run time by the DirectX Shader Compiler (DXC). This
//! crate wraps DXC with the three things a renderer needs around it:
//!
//! - **A disk cache.** A compiled shader is stored under a hash of everything
//!   that went into it (the source, every file it includes, the entry point,
//!   the defines), so the second start is instant.
//! - **Dependency tracking.** [`Shader::dependencies`] lists every file the
//!   shader was built from.
//! - **Change detection.** A [`Watch`] over those files tells the renderer
//!   when to recompile, which is what makes shaders hot-reloadable.
//!
//! Design: `docs/design/03-render-graph-and-shaders.md`.
//!
//! ```no_run
//! use tarn_shader::{Compiler, ShaderDesc, Stage};
//!
//! # fn main() -> tarn_core::Result<()> {
//! let compiler = Compiler::new("shaders", None)?;
//! let shader = compiler.compile(&ShaderDesc::new("post/tonemap.hlsl", "main", Stage::Compute))?;
//! println!("{} bytes of DXIL from {} files", shader.bytes.len(), shader.dependencies.len());
//! # Ok(())
//! # }
//! ```

use std::collections::BTreeSet;
use std::ffi::c_void;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use sha2::{Digest, Sha256};
use tarn_core::{Error, Result};
use tracing::{debug, warn};
use windows::Win32::Graphics::Direct3D::D3D_SIT_CBUFFER;
use windows::Win32::Graphics::Direct3D::Dxc::*;
use windows::Win32::Graphics::Direct3D12::{
    D3D12_SHADER_BUFFER_DESC, D3D12_SHADER_DESC, D3D12_SHADER_INPUT_BIND_DESC,
    ID3D12ShaderReflection,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::core::{GUID, HRESULT, Interface, PCWSTR, s, w};

/// Bumped whenever the compiler arguments change, to invalidate cached shaders.
const CACHE_VERSION: u32 = 2;

/// Which kind of shader to compile.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stage {
    /// A vertex shader.
    Vertex,
    /// A pixel shader.
    Pixel,
    /// A compute shader.
    Compute,
}

impl Stage {
    fn profile(self) -> &'static str {
        match self {
            Stage::Vertex => "vs_6_6",
            Stage::Pixel => "ps_6_6",
            Stage::Compute => "cs_6_6",
        }
    }
}

/// What to compile: a file, an entry point in it, and preprocessor defines.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ShaderDesc {
    /// Path of the HLSL file, relative to the shader root, with forward slashes.
    pub path: String,
    /// Name of the entry-point function.
    pub entry: String,
    /// The shader stage.
    pub stage: Stage,
    /// Preprocessor definitions as `(name, value)` pairs.
    pub defines: Vec<(String, String)>,
}

impl ShaderDesc {
    /// A shader with no defines.
    pub fn new(path: &str, entry: &str, stage: Stage) -> Self {
        Self { path: path.to_owned(), entry: entry.to_owned(), stage, defines: Vec::new() }
    }

    /// A compute shader whose entry point is `main`.
    pub fn compute(path: &str) -> Self {
        Self::new(path, "main", Stage::Compute)
    }

    /// Adds a preprocessor definition.
    pub fn define(mut self, name: &str, value: impl ToString) -> Self {
        self.defines.push((name.to_owned(), value.to_string()));
        self
    }
}

/// A compiled shader.
#[derive(Clone, Debug)]
pub struct Shader {
    /// The DXIL container, ready for pipeline creation.
    pub bytes: Vec<u8>,
    /// Every file the shader was built from: the source and all it includes.
    pub dependencies: Vec<PathBuf>,
    /// Size in bytes of the pass constants it reads (the constant buffer at
    /// register `b2`, rounded up to 16 bytes), or 0 if it has none or its
    /// reflection could not be read. Renderers pass this on to
    /// `Device::expect_pass_constants`, so that a shader changed on disk
    /// cannot read past the constants an older program gives it.
    pub pass_constants: u32,
}

/// The shader compiler.
pub struct Compiler {
    compiler: IDxcCompiler3,
    utils: IDxcUtils,
    include_handler: IDxcIncludeHandler,
    root: PathBuf,
    cache: Option<PathBuf>,
}

impl Compiler {
    /// Creates a compiler for the shaders under `root`.
    ///
    /// Compiled shaders are cached in the `cache` directory if one is given.
    /// Fails if `dxcompiler.dll` cannot be loaded; `cargo xtask stage` copies
    /// it next to the executable.
    pub fn new(root: impl Into<PathBuf>, cache: Option<PathBuf>) -> Result<Self> {
        let root = root.into();
        if !root.is_dir() {
            return Err(Error::Shader(format!(
                "the shader directory '{}' does not exist",
                root.display()
            )));
        }
        let root = fs::canonicalize(&root)?;
        if let Some(cache) = &cache {
            fs::create_dir_all(cache)?;
        }
        type CreateInstance =
            unsafe extern "system" fn(*const GUID, *const GUID, *mut *mut c_void) -> HRESULT;
        // SAFETY: `DxcCreateInstance` has the signature above in every DXC
        // release; the library is never unloaded, so the function pointer and
        // the objects it creates stay valid.
        let (compiler, utils, include_handler) = unsafe {
            let library = LoadLibraryW(w!("dxcompiler.dll")).map_err(|e| {
                Error::Shader(format!(
                    "dxcompiler.dll could not be loaded ({e}). Run `cargo xtask stage`."
                ))
            })?;
            let create = GetProcAddress(library, s!("DxcCreateInstance")).ok_or_else(|| {
                Error::Shader("dxcompiler.dll does not export DxcCreateInstance".into())
            })?;
            let create: CreateInstance = std::mem::transmute(create);
            let instance = |class: &GUID, interface: &GUID| -> Result<*mut c_void> {
                let mut object = std::ptr::null_mut();
                create(class, interface, &mut object)
                    .ok()
                    .map_err(|e| Error::Shader(format!("creating a DXC object failed: {e}")))?;
                Ok(object)
            };
            let compiler =
                IDxcCompiler3::from_raw(instance(&CLSID_DxcCompiler, &IDxcCompiler3::IID)?);
            let utils = IDxcUtils::from_raw(instance(&CLSID_DxcUtils, &IDxcUtils::IID)?);
            let include_handler = utils
                .CreateDefaultIncludeHandler()
                .map_err(|e| Error::Shader(format!("creating the include handler failed: {e}")))?;
            (compiler, utils, include_handler)
        };
        Ok(Self { compiler, utils, include_handler, root, cache })
    }

    /// The directory shader paths are relative to.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Compiles a shader, or fetches it from the cache.
    ///
    /// On failure the error carries the compiler's full output.
    pub fn compile(&self, desc: &ShaderDesc) -> Result<Shader> {
        let source_path = self.root.join(&desc.path);
        let dependencies = self.dependencies(&source_path)?;

        let mut hasher = Sha256::new();
        hasher.update(CACHE_VERSION.to_le_bytes());
        hasher.update(format!("{desc:?}"));
        for path in &dependencies {
            hasher.update(fs::read(path)?);
        }
        let key: String = hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
        let cached = self.cache.as_ref().map(|dir| dir.join(format!("{key}.dxil")));
        if let Some(path) = &cached
            && let Ok(bytes) = fs::read(path)
        {
            let pass_constants = self.pass_constants_size(&bytes, &desc.path);
            return Ok(Shader { bytes, dependencies, pass_constants });
        }

        let started = std::time::Instant::now();
        let bytes = self.run_dxc(desc, &source_path)?;
        debug!(shader = %desc.path, entry = %desc.entry, ms = started.elapsed().as_millis(), "compiled");
        if let Some(path) = &cached
            && let Err(error) = fs::write(path, &bytes)
        {
            warn!("could not write shader cache file {}: {error}", path.display());
        }
        let pass_constants = self.pass_constants_size(&bytes, &desc.path);
        Ok(Shader { bytes, dependencies, pass_constants })
    }

    /// Reads from a compiled shader's reflection how many bytes its pass
    /// constants (`cbuffer ... : register(b2)`) take; see
    /// [`Shader::pass_constants`].
    fn pass_constants_size(&self, bytes: &[u8], path: &str) -> u32 {
        let buffer =
            DxcBuffer { Ptr: bytes.as_ptr().cast::<c_void>(), Size: bytes.len(), Encoding: 0 };
        let mut raw = std::ptr::null_mut();
        // SAFETY: `buffer` points at `bytes`, which outlives the call; the
        // reflection object copies what it needs. On success `raw` holds a
        // new reference to an `ID3D12ShaderReflection`, which `from_raw`
        // takes over.
        let created =
            unsafe { self.utils.CreateReflection(&buffer, &ID3D12ShaderReflection::IID, &mut raw) };
        let reflection = match created {
            // SAFETY: as above.
            Ok(()) if !raw.is_null() => unsafe { ID3D12ShaderReflection::from_raw(raw) },
            Ok(()) => return 0,
            Err(error) => {
                warn!(shader = %path, "no reflection, pass constants unchecked: {error}");
                return 0;
            }
        };
        let mut desc = D3D12_SHADER_DESC::default();
        // SAFETY: `desc` is a valid out-parameter.
        if unsafe { reflection.GetDesc(&mut desc) }.is_err() {
            return 0;
        }
        for index in 0..desc.BoundResources {
            let mut binding = D3D12_SHADER_INPUT_BIND_DESC::default();
            // SAFETY: `index` is below the reported resource count.
            if unsafe { reflection.GetResourceBindingDesc(index, &mut binding) }.is_err() {
                continue;
            }
            if binding.Type != D3D_SIT_CBUFFER || binding.BindPoint != 2 || binding.Space != 0 {
                continue;
            }
            // SAFETY: the name comes from the same reflection object.
            let Some(constants) = (unsafe { reflection.GetConstantBufferByName(binding.Name) })
            else {
                return 0;
            };
            let mut buffer_desc = D3D12_SHADER_BUFFER_DESC::default();
            // SAFETY: `buffer_desc` is a valid out-parameter.
            if unsafe { constants.GetDesc(&mut buffer_desc) }.is_ok() {
                return buffer_desc.Size;
            }
        }
        0
    }

    fn run_dxc(&self, desc: &ShaderDesc, source_path: &Path) -> Result<Vec<u8>> {
        let source = fs::read(source_path).map_err(|e| {
            Error::Shader(format!("cannot read shader '{}': {e}", source_path.display()))
        })?;
        let mut arguments: Vec<String> = vec![
            source_path.display().to_string(),
            "-E".into(),
            desc.entry.clone(),
            "-T".into(),
            desc.stage.profile().into(),
            "-HV".into(),
            "2021".into(),
            "-O3".into(),
            "-I".into(),
            self.root.display().to_string(),
        ];
        for (name, value) in &desc.defines {
            arguments.push("-D".into());
            arguments.push(format!("{name}={value}"));
        }
        let wide: Vec<Vec<u16>> = arguments
            .iter()
            .map(|argument| argument.encode_utf16().chain(std::iter::once(0)).collect())
            .collect();
        let pointers: Vec<PCWSTR> = wide.iter().map(|argument| PCWSTR(argument.as_ptr())).collect();
        let buffer =
            DxcBuffer { Ptr: source.as_ptr().cast(), Size: source.len(), Encoding: DXC_CP_UTF8.0 };

        // SAFETY: the source buffer and argument strings outlive the call;
        // output blobs are read within their reported sizes.
        unsafe {
            let result: IDxcResult = self
                .compiler
                .Compile(&buffer, Some(&pointers), &self.include_handler)
                .map_err(|e| Error::Shader(format!("{}: DXC failed to run: {e}", desc.path)))?;

            let mut messages = String::new();
            let mut errors: Option<IDxcBlobUtf8> = None;
            if result.GetOutput(DXC_OUT_ERRORS, std::ptr::null_mut(), &mut errors).is_ok()
                && let Some(errors) = errors
                && errors.GetStringLength() > 0
            {
                let bytes = std::slice::from_raw_parts(
                    errors.GetStringPointer().0,
                    errors.GetStringLength(),
                );
                messages = String::from_utf8_lossy(bytes).into_owned();
            }
            let status = result.GetStatus().unwrap_or(HRESULT(-1));
            if status.is_err() {
                return Err(Error::Shader(format!("{} ({}):\n{messages}", desc.path, desc.entry)));
            }
            if !messages.trim().is_empty() {
                warn!("{} ({}):\n{messages}", desc.path, desc.entry);
            }
            let mut object: Option<IDxcBlob> = None;
            result
                .GetOutput(DXC_OUT_OBJECT, std::ptr::null_mut(), &mut object)
                .map_err(|e| Error::Shader(format!("{}: no shader object: {e}", desc.path)))?;
            let object =
                object.ok_or_else(|| Error::Shader(format!("{}: no shader object", desc.path)))?;
            let bytes = std::slice::from_raw_parts(
                object.GetBufferPointer().cast::<u8>(),
                object.GetBufferSize(),
            );
            Ok(bytes.to_vec())
        }
    }

    /// Lists `source` and every file it includes, directly or indirectly.
    fn dependencies(&self, source: &Path) -> Result<Vec<PathBuf>> {
        let mut found = BTreeSet::new();
        let mut pending = vec![source.to_path_buf()];
        while let Some(path) = pending.pop() {
            if !found.insert(path.clone()) {
                continue;
            }
            let text = fs::read_to_string(&path).map_err(|e| {
                Error::Shader(format!("cannot read shader '{}': {e}", path.display()))
            })?;
            for include in includes(&text) {
                let local = path.parent().unwrap_or(&self.root).join(include);
                let rooted = self.root.join(include);
                if local.is_file() {
                    pending.push(local);
                } else if rooted.is_file() {
                    pending.push(rooted);
                }
                // A missing include is reported by DXC with a proper message.
            }
        }
        Ok(found.into_iter().collect())
    }
}

/// Extracts the targets of `#include "..."` lines.
fn includes(source: &str) -> impl Iterator<Item = &str> {
    source.lines().filter_map(|line| {
        let rest = line.trim_start().strip_prefix('#')?.trim_start().strip_prefix("include")?;
        let rest = rest.trim_start().strip_prefix('"')?;
        rest.split('"').next()
    })
}

/// Watches a set of files for modification.
///
/// ```
/// use tarn_shader::Watch;
///
/// let mut watch = Watch::new(&[std::env::current_exe().unwrap()]);
/// assert!(!watch.changed()); // nothing touched it since the watch was made
/// ```
#[derive(Clone, Debug)]
pub struct Watch {
    files: Vec<(PathBuf, Option<SystemTime>)>,
}

impl Watch {
    /// Starts watching `files`, remembering their current modification times.
    pub fn new(files: &[PathBuf]) -> Self {
        Self { files: files.iter().map(|path| (path.clone(), modified(path))).collect() }
    }

    /// Whether any file changed since the last call (or since creation).
    pub fn changed(&mut self) -> bool {
        let mut changed = false;
        for (path, time) in &mut self.files {
            let now = modified(path);
            if now != *time {
                *time = now;
                changed = true;
            }
        }
        changed
    }
}

fn modified(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).and_then(|metadata| metadata.modified()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_includes() {
        let source = "#include \"core/a.hlsl\"\n  #  include \"b.hlsl\" // why\n\
                      //#include \"no.hlsl\"\nfloat x;\n#include <system>\n";
        assert_eq!(includes(source).collect::<Vec<_>>(), ["core/a.hlsl", "b.hlsl"]);
    }

    #[test]
    fn reflection_reports_the_pass_constants_size() {
        let dir = std::env::temp_dir().join(format!("tarn_reflect_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        // Five uints and a float4: 5 * 4 = 20 bytes, padded to 32, then 16.
        fs::write(
            dir.join("pass.hlsl"),
            "cbuffer Pass : register(b2) { uint a, b, c, d, e; float4 f; };
             cbuffer Other : register(b1) { float4 g[4]; };
             RWStructuredBuffer<float4> output : register(u0);
             [numthreads(1, 1, 1)] void main() { output[0] = f * a * e + g[3]; }
",
        )
        .unwrap();
        fs::write(
            dir.join("none.hlsl"),
            "RWStructuredBuffer<uint> output : register(u0);
             [numthreads(1, 1, 1)] void main() { output[0] = 1; }
",
        )
        .unwrap();
        let compiler = Compiler::new(&dir, None).expect("dxcompiler.dll is staged for tests");
        let pass = compiler.compile(&ShaderDesc::compute("pass.hlsl")).unwrap();
        assert_eq!(pass.pass_constants, 48);
        let none = compiler.compile(&ShaderDesc::compute("none.hlsl")).unwrap();
        assert_eq!(none.pass_constants, 0);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn watch_detects_changes() {
        let dir = std::env::temp_dir().join(format!("tarn_watch_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.hlsl");
        fs::write(&file, "one").unwrap();
        let mut watch = Watch::new(std::slice::from_ref(&file));
        assert!(!watch.changed());
        fs::remove_file(&file).unwrap();
        assert!(watch.changed());
        assert!(!watch.changed());
        fs::remove_dir_all(&dir).unwrap();
    }
}
