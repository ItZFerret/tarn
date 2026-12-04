//! Compiles every shader under `shaders/`, so that a shader that does not
//! compile is caught by `cargo test` rather than by a viewer run. (A viewer
//! compiles its shaders from disk at startup.)

use std::path::{Path, PathBuf};

use tarn_shader::{Compiler, ShaderDesc, Stage};

fn hlsl_files(dir: &Path, files: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("readable shader directory") {
        let path = entry.expect("directory entry").path();
        if path.is_dir() {
            hlsl_files(&path, files);
        } else if path.extension().is_some_and(|extension| extension == "hlsl") {
            files.push(path);
        }
    }
}

#[test]
fn every_shader_compiles() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders");
    let compiler = Compiler::new(&root, None).expect("DXC loads");
    let mut files = Vec::new();
    hlsl_files(&root, &mut files);
    files.sort();
    let mut compiled = 0;
    let mut failures = Vec::new();
    for file in &files {
        let source = std::fs::read_to_string(file).expect("readable shader");
        let relative = file.strip_prefix(&root).expect("under the root");
        let relative = relative.to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/");
        // Entry points by name; files without any are included by others.
        let mut entries = Vec::new();
        if source.contains("[numthreads") && source.contains("void main(") {
            entries.push(("main", Stage::Compute));
        }
        if source.contains(" vs_main(") {
            entries.push(("vs_main", Stage::Vertex));
        }
        if source.contains(" ps_main(") {
            entries.push(("ps_main", Stage::Pixel));
        }
        for (entry, stage) in entries {
            match compiler.compile(&ShaderDesc::new(&relative, entry, stage)) {
                Ok(_) => compiled += 1,
                Err(error) => failures.push(format!("{relative} ({entry}): {error}")),
            }
        }
    }
    assert!(failures.is_empty(), "shaders that do not compile:\n{}", failures.join("\n"));
    assert!(compiled > 40, "found only {compiled} entry points under {}", root.display());
}
