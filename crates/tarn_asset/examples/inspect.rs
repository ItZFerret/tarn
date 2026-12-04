//! Prints what `tarn_asset` makes of model and texture files.
//!
//! ```text
//! cargo run -p tarn_asset --example inspect -- <file or folder>...
//! ```
//!
//! `.gltf` and `.glb` files are loaded with [`tarn_asset::load_gltf`] and
//! `.png`, `.jpg`, `.exr` and `.hdr` files with [`tarn_asset::load_image`].
//! Folders are searched recursively. The exit code is non-zero if anything
//! failed to load.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;
use std::{env, fs};

use tarn_asset::{MergedMesh, Model};
use tarn_core::math::Vec3;

fn main() -> ExitCode {
    let arguments: Vec<PathBuf> = env::args_os().skip(1).map(PathBuf::from).collect();
    if arguments.is_empty() {
        eprintln!("usage: inspect <file or folder>...");
        return ExitCode::FAILURE;
    }
    let mut files = Vec::new();
    for argument in &arguments {
        collect(argument, &mut files);
    }
    files.sort();

    let (mut models, mut textures, mut failures) = (0, 0, 0);
    for file in &files {
        let started = Instant::now();
        let result = match kind(file) {
            Some(Kind::Model) => tarn_asset::load_gltf(file).map(|model| {
                models += 1;
                print_model(file, &model, started);
            }),
            Some(Kind::Texture) => tarn_asset::load_image(file, is_color(file)).map(|image| {
                textures += 1;
                let (width, height, format) = (image.width, image.height, image.format);
                println!("{}: {width}x{height} {format:?}", file.display());
            }),
            None => continue,
        };
        if let Err(error) = result {
            failures += 1;
            println!("{}: FAILED: {error}", file.display());
        }
    }
    println!("\n{models} models and {textures} textures loaded, {failures} failed");
    if failures == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

enum Kind {
    Model,
    Texture,
}

fn kind(path: &Path) -> Option<Kind> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "gltf" | "glb" => Some(Kind::Model),
        "png" | "jpg" | "jpeg" | "exr" | "hdr" => Some(Kind::Texture),
        _ => None,
    }
}

/// Whether a texture file holds color (sRGB) rather than data, going by the
/// Poly Haven map names.
fn is_color(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    name.contains("_diff_") || name.contains("_col_")
}

/// Adds `path`, or every file below it if it is a folder, to `files`.
fn collect(path: &Path, files: &mut Vec<PathBuf>) {
    match fs::read_dir(path) {
        Ok(entries) => {
            for entry in entries.flatten() {
                collect(&entry.path(), files);
            }
        }
        // Not a folder (or unreadable): let the loader report on it.
        Err(_) => files.push(path.to_owned()),
    }
}

fn print_model(path: &Path, model: &Model, started: Instant) {
    let seconds = started.elapsed().as_secs_f32();
    let vertices: usize = model.parts.iter().map(|part| part.mesh.vertices.len()).sum();
    println!("{}", path.display());
    println!(
        "  {} parts, {} triangles, {} vertices, {} materials, {} textures ({seconds:.2} s to load)",
        model.parts.len(),
        model.triangle_count(),
        vertices,
        model.materials.len(),
        model.images.len(),
    );
    let (min, max) = model.bounds;
    println!("  bounds {} .. {}, size {} m", vector(min), vector(max), vector(max - min));
    println!(
        "  {:.1}% of triangles wind counter-clockwise around their vertex normals",
        front_facing_fraction(model) * 100.0
    );

    for (index, material) in model.materials.iter().enumerate() {
        let texture = |slot: Option<usize>| match slot {
            Some(image) => {
                let image = &model.images[image];
                format!("{} {}x{}", image.name, image.data.width, image.data.height)
            }
            None => "-".to_owned(),
        };
        let triangles: usize = model
            .parts
            .iter()
            .filter(|part| part.material == index)
            .map(|part| part.mesh.triangle_count())
            .sum();
        let cutout = match (material.alpha_cutoff, material.base_color_texture) {
            (Some(cutoff), Some(image)) => {
                // How much of the texture survives the alpha test.
                let texels = model.images[image].data.mips[0].as_chunks::<4>().0;
                let threshold = cutoff * material.base_color[3].recip() * 255.0;
                let kept = texels.iter().filter(|texel| f32::from(texel[3]) >= threshold).count();
                let percent = kept as f32 * 100.0 / texels.len().max(1) as f32;
                format!("alpha cutoff {cutoff} ({percent:.0}% of texels kept)")
            }
            (Some(cutoff), None) => format!("alpha cutoff {cutoff}"),
            (None, _) => "opaque".to_owned(),
        };
        let sides = if material.double_sided { "double-sided" } else { "single-sided" };
        println!(
            "  material {index} `{}`: {triangles} triangles, {cutout}, {sides}",
            material.name
        );
        println!("    base color {}", texture(material.base_color_texture));
        println!("    normal     {}", texture(material.normal_texture));
        println!("    ORM        {}", texture(material.orm_texture));
        if material.emissive_texture.is_some() {
            println!("    emissive   {}", texture(material.emissive_texture));
        }
    }

    for (index, object) in model.objects.iter().enumerate() {
        let merged = model.merged_object(index);
        let triangles: usize = merged.iter().map(|entry| entry.mesh.triangle_count()).sum();
        let (min, max) = merged_bounds(&merged);
        let per_material: Vec<String> = merged
            .iter()
            .map(|entry| {
                let name = &model.materials[entry.material].name;
                format!("{name} {}", entry.mesh.triangle_count())
            })
            .collect();
        println!(
            "  object {index} `{}`: {triangles} triangles, size {} m, base at y = {:.2} [{}]",
            object.name,
            vector(max - min),
            min.y,
            per_material.join(", "),
        );
    }
}

/// The fraction of triangles whose winding agrees with their vertex normals.
/// Close to 1 for a correctly imported model; a low value means flipped faces.
fn front_facing_fraction(model: &Model) -> f64 {
    let (mut agreeing, mut total) = (0u64, 0u64);
    for part in &model.parts {
        let vertices = &part.mesh.vertices;
        for triangle in part.mesh.indices.as_chunks::<3>().0 {
            let [a, b, c] = triangle.map(|index| vertices[index as usize]);
            let [pa, pb, pc] = [a, b, c].map(|vertex| Vec3::from(vertex.position));
            let face = (pb - pa).cross(pc - pa);
            let shading = Vec3::from(a.normal) + Vec3::from(b.normal) + Vec3::from(c.normal);
            total += 1;
            agreeing += u64::from(face.dot(shading) > 0.0);
        }
    }
    if total == 0 { 1.0 } else { agreeing as f64 / total as f64 }
}

/// The bounding box of the merged meshes of one object.
fn merged_bounds(merged: &[MergedMesh]) -> (Vec3, Vec3) {
    merged
        .iter()
        .map(|entry| entry.mesh.bounds())
        .reduce(|(min, max), (other_min, other_max)| (min.min(other_min), max.max(other_max)))
        .unwrap_or_default()
}

fn vector(value: Vec3) -> String {
    format!("({:.2}, {:.2}, {:.2})", value.x, value.y, value.z)
}
