//! Tests for the glTF loader. Each one writes a tiny model into a scratch
//! folder and loads it back.

use std::path::PathBuf;

use glam::{Mat4, Vec2, Vec3};
use image::{GrayImage, Luma, Rgb, RgbImage, Rgba, RgbaImage};
use tarn_core::Error;
use tarn_rhi::Format;
use tarn_scene::MeshData;

use super::{UvTransform, fan_to_list, load_gltf, strip_to_list};
use crate::Model;
use crate::test_util::TempDir;

/// The corners of the test triangle: counter-clockwise seen from +Z.
const POSITIONS: [[f32; 3]; 3] = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
const UVS: [[f32; 2]; 3] = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];

/// The binary buffer all test models share. Layout (byte offsets):
/// positions 0, normals 36, UVs 72, `u16` indices 96, `u32` indices 104,
/// `u8` indices 116, tangents 120; 168 bytes in total.
fn triangle_bin() -> Vec<u8> {
    let mut bin = Vec::new();
    let mut floats = |values: &[f32]| {
        bin.extend(values.iter().flat_map(|value| value.to_le_bytes()));
    };
    floats(POSITIONS.as_flattened());
    floats(&[0.0, 0.0, 1.0].repeat(3));
    floats(UVS.as_flattened());
    bin.extend([0u16, 1, 2].iter().flat_map(|index| index.to_le_bytes()));
    bin.extend([0u8; 2]);
    bin.extend([0u32, 1, 2].iter().flat_map(|index| index.to_le_bytes()));
    bin.extend([0u8, 1, 2, 0]);
    bin.extend([1.0f32, 0.0, 0.0, 1.0].repeat(3).iter().flat_map(|value| value.to_le_bytes()));
    assert_eq!(bin.len(), 168);
    bin
}

/// Accessors 0-6 over [`triangle_bin`]: positions, normals, UVs, `u16`
/// indices, `u32` indices, `u8` indices, tangents.
const ACCESSORS: &str = r#"
    "bufferViews": [
        {"buffer": 0, "byteOffset": 0, "byteLength": 36},
        {"buffer": 0, "byteOffset": 36, "byteLength": 36},
        {"buffer": 0, "byteOffset": 72, "byteLength": 24},
        {"buffer": 0, "byteOffset": 96, "byteLength": 6},
        {"buffer": 0, "byteOffset": 104, "byteLength": 12},
        {"buffer": 0, "byteOffset": 116, "byteLength": 3},
        {"buffer": 0, "byteOffset": 120, "byteLength": 48}
    ],
    "accessors": [
        {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
         "min": [0, 0, 0], "max": [1, 1, 0]},
        {"bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC3"},
        {"bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC2"},
        {"bufferView": 3, "componentType": 5123, "count": 3, "type": "SCALAR"},
        {"bufferView": 4, "componentType": 5125, "count": 3, "type": "SCALAR"},
        {"bufferView": 5, "componentType": 5121, "count": 3, "type": "SCALAR"},
        {"bufferView": 6, "componentType": 5126, "count": 3, "type": "VEC4"}
    ]"#;

const FILE_BUFFER: &str = r#"{"uri": "tri.bin", "byteLength": 168}"#;
/// A mesh with every attribute and `u16` indices.
const FULL_MESH: &str = r#""meshes": [{"primitives": [{
    "attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2}, "indices": 3}]}]"#;
/// One node that places mesh 0, in one scene.
const ONE_NODE: &str = r#""nodes": [{"mesh": 0}], "scenes": [{"nodes": [0]}], "scene": 0"#;

/// A complete glTF document around [`ACCESSORS`]: `buffer` is the JSON of
/// its one buffer and `rest` the remaining top-level members.
fn document(buffer: &str, rest: &str) -> String {
    format!(r#"{{"asset": {{"version": "2.0"}}, "buffers": [{buffer}], {ACCESSORS}, {rest}}}"#)
}

/// Writes `tri.gltf` (with `rest` as its top-level members) and `tri.bin`.
fn write_model(dir: &TempDir, rest: &str) -> PathBuf {
    dir.write("tri.bin", triangle_bin());
    dir.write("tri.gltf", document(FILE_BUFFER, rest))
}

/// Writes and loads a model made of `rest`.
fn load(name: &str, rest: &str) -> Model {
    let dir = TempDir::new(name);
    load_gltf(&write_model(&dir, rest)).unwrap()
}

/// Loads a model that must fail and returns the error message, checking that
/// it is an asset error that names the glTF file.
fn load_error(name: &str, rest: &str) -> String {
    let dir = TempDir::new(name);
    asset_error_of(&write_model(&dir, rest))
}

fn asset_error_of(path: &std::path::Path) -> String {
    let error = load_gltf(path).expect_err("loading should fail");
    assert!(matches!(error, Error::Asset(_)), "{error:?}");
    let message = error.to_string();
    let file = path.file_name().unwrap().to_str().unwrap();
    assert!(message.contains(file), "the message should name {file}: {message}");
    message
}

/// The world-space corners of a part's first triangle, in index order.
fn world_triangle(model: &Model, part: usize) -> [Vec3; 3] {
    let part = &model.parts[part];
    [0, 1, 2].map(|corner| {
        let vertex = part.mesh.vertices[part.mesh.indices[corner] as usize];
        part.transform.transform_point3(Vec3::from(vertex.position))
    })
}

fn positions(mesh: &MeshData) -> Vec<[f32; 3]> {
    mesh.vertices.iter().map(|vertex| vertex.position).collect()
}

/// Standard base64 with padding, to build data URIs.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();
    for chunk in bytes.chunks(3) {
        let group = chunk.iter().fold(0u32, |group, &byte| group << 8 | u32::from(byte))
            << (8 * (3 - chunk.len()));
        for sextet in 0..4 {
            let value = (group >> (18 - 6 * sextet)) & 63;
            text.push(if sextet <= chunk.len() { ALPHABET[value as usize] as char } else { '=' });
        }
    }
    text
}

fn png_bytes(image: &RgbaImage) -> Vec<u8> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    bytes.into_inner()
}

#[test]
fn indexed_triangle() {
    let model = load("indexed", &format!("{FULL_MESH}, {ONE_NODE}"));
    assert_eq!(model.name, "tri");
    assert_eq!((model.parts.len(), model.objects.len(), model.images.len()), (1, 1, 0));
    assert_eq!(model.triangle_count(), 1);
    assert_eq!(model.bounds, (Vec3::ZERO, Vec3::new(1.0, 1.0, 0.0)));

    let part = &model.parts[0];
    assert_eq!(part.transform, Mat4::IDENTITY);
    assert_eq!((part.name.as_str(), part.object), ("node0", 0));
    assert_eq!(positions(&part.mesh), POSITIONS);
    assert_eq!(part.mesh.indices, [0, 1, 2]);
    for (vertex, uv) in part.mesh.vertices.iter().zip(UVS) {
        assert_eq!(vertex.normal, [0.0, 0.0, 1.0]);
        assert_eq!(vertex.uv, uv);
        // Generated from the UVs: U runs along +X.
        assert_eq!(vertex.tangent[..3], [1.0, 0.0, 0.0]);
        assert_eq!(vertex.tangent[3].abs(), 1.0);
    }

    // Geometry without a material gets the default one.
    assert_eq!(model.materials.len(), 1);
    assert_eq!(model.materials[part.material], crate::ModelMaterial::default());
}

#[test]
fn indices_of_any_width_or_none() {
    for (name, indices) in [("u32", r#", "indices": 4"#), ("u8", r#", "indices": 5"#), ("none", "")]
    {
        let mesh = format!(
            r#""meshes": [{{"primitives": [{{"attributes": {{"POSITION": 0}}{indices}}}]}}]"#
        );
        let model = load(&format!("indices-{name}"), &format!("{mesh}, {ONE_NODE}"));
        assert_eq!(model.parts[0].mesh.indices, [0, 1, 2], "{name}");
        assert_eq!(positions(&model.parts[0].mesh), POSITIONS, "{name}");
    }
}

#[test]
fn missing_normals_and_uvs_are_generated() {
    let mesh = r#""meshes": [{"name": "bare", "primitives": [{"attributes": {"POSITION": 0}}]}]"#;
    let model = load("bare", &format!("{mesh}, {ONE_NODE}"));
    assert_eq!(model.parts[0].name, "bare", "an unnamed node takes the mesh's name");
    for vertex in &model.parts[0].mesh.vertices {
        assert_eq!(vertex.normal, [0.0, 0.0, 1.0], "counter-clockwise in XY faces +Z");
        assert_eq!(vertex.uv, [0.0, 0.0]);
        let tangent = Vec3::from_slice(&vertex.tangent[..3]);
        assert!((tangent.length() - 1.0).abs() < 1e-5);
        assert!(tangent.dot(Vec3::Z).abs() < 1e-5, "the tangent is perpendicular to the normal");
    }
}

#[test]
fn tangents_from_the_file_are_kept() {
    let mesh = r#""meshes": [{"primitives": [{
        "attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2, "TANGENT": 6}}]}]"#;
    let model = load("tangents", &format!("{mesh}, {ONE_NODE}"));
    for vertex in &model.parts[0].mesh.vertices {
        assert_eq!(vertex.tangent, [1.0, 0.0, 0.0, 1.0]);
    }
}

#[test]
fn node_hierarchy_transforms_accumulate() {
    let nodes = r#""nodes": [
        {"name": "root", "children": [1], "translation": [10, 0, 0]},
        {"name": "leaf", "mesh": 0, "scale": [2, 2, 2]}],
        "scenes": [{"nodes": [0]}]"#;
    let model = load("hierarchy", &format!("{FULL_MESH}, {nodes}"));
    assert_eq!(model.parts.len(), 1);
    let part = &model.parts[0];
    assert_eq!(part.name, "leaf");
    let expected =
        Mat4::from_translation(Vec3::new(10.0, 0.0, 0.0)) * Mat4::from_scale(Vec3::splat(2.0));
    assert_eq!(part.transform, expected);
    assert_eq!(positions(&part.mesh), POSITIONS, "vertices stay in local space");
    assert_eq!(model.bounds, (Vec3::new(10.0, 0.0, 0.0), Vec3::new(12.0, 2.0, 0.0)));

    // The object is the root node; on its own it sits at the origin.
    assert_eq!(model.objects.len(), 1);
    assert_eq!(model.objects[0].name, "root");
    assert_eq!(model.objects[0].transform, Mat4::from_translation(Vec3::new(10.0, 0.0, 0.0)));
    let alone = model.merged_object(0);
    assert_eq!(alone[0].mesh.bounds(), (Vec3::ZERO, Vec3::new(2.0, 2.0, 0.0)));
    assert_eq!(model.merged()[0].mesh.bounds(), model.bounds);
}

#[test]
fn matrix_transforms_are_column_major() {
    let nodes = r#""nodes": [{"mesh": 0,
        "matrix": [1, 0, 0, 0,  0, 1, 0, 0,  0, 0, 1, 0,  3, 4, 5, 1]}],
        "scenes": [{"nodes": [0]}]"#;
    let model = load("matrix", &format!("{FULL_MESH}, {nodes}"));
    assert_eq!(model.parts[0].transform, Mat4::from_translation(Vec3::new(3.0, 4.0, 5.0)));
}

#[test]
fn mirrored_nodes_keep_front_faces_counter_clockwise() {
    let nodes = r#""nodes": [{"mesh": 0, "scale": [-1, 1, 1], "translation": [0, 0, 7]}],
        "scenes": [{"nodes": [0]}]"#;
    let model = load("mirror", &format!("{FULL_MESH}, {nodes}"));
    let part = &model.parts[0];
    assert!(part.transform.determinant() > 0.0, "the mirror moved into the vertices");

    // The triangle is where the mirrored node puts it...
    let [a, b, c] = world_triangle(&model, 0);
    let mut corners = [a, b, c];
    corners.sort_by(|left, right| left.x.total_cmp(&right.x).then(left.y.total_cmp(&right.y)));
    assert_eq!(
        corners,
        [Vec3::new(-1.0, 0.0, 7.0), Vec3::new(0.0, 0.0, 7.0), Vec3::new(0.0, 1.0, 7.0)]
    );
    // ...and still winds counter-clockwise around its normal, which a mirror
    // along X leaves pointing at +Z.
    assert_eq!(part.mesh.vertices[0].normal, [0.0, 0.0, 1.0]);
    assert!((b - a).cross(c - a).normalize().distance(Vec3::Z) < 1e-6);
    // The mirror flips the handedness of the tangent frame.
    let unmirrored = load("mirror-reference", &format!("{FULL_MESH}, {ONE_NODE}"));
    let (sign, reference) =
        (part.mesh.vertices[0].tangent[3], unmirrored.parts[0].mesh.vertices[0].tangent[3]);
    assert_eq!(sign, -reference);
    assert_eq!(part.mesh.vertices[0].tangent[..3], [-1.0, 0.0, 0.0]);
}

#[test]
fn every_scene_is_loaded_and_shared_meshes_are_copied() {
    let nodes = r#""nodes": [
        {"name": "a", "mesh": 0},
        {"name": "b", "mesh": 0, "translation": [5, 0, 0]},
        {"name": "empty"}],
        "scenes": [{"nodes": [0, 2]}, {"nodes": [1, 0]}]"#;
    let model = load("scenes", &format!("{FULL_MESH}, {nodes}"));
    let names: Vec<&str> = model.objects.iter().map(|object| object.name.as_str()).collect();
    assert_eq!(names, ["a", "b"], "nodes without geometry are not objects; `a` is loaded once");
    assert_eq!(model.parts.iter().map(|part| part.object).collect::<Vec<_>>(), [0, 1]);
    assert_eq!(model.bounds, (Vec3::ZERO, Vec3::new(6.0, 1.0, 0.0)));
    assert_eq!(model.merged().len(), 1);
    assert_eq!(model.merged()[0].mesh.triangle_count(), 2);
}

#[test]
fn files_without_scenes_load_all_root_nodes() {
    let nodes = r#""nodes": [{"children": [1]}, {"mesh": 0}]"#;
    let model = load("no-scenes", &format!("{FULL_MESH}, {nodes}"));
    assert_eq!((model.parts.len(), model.objects.len()), (1, 1));
}

#[test]
fn strips_and_fans_become_triangle_lists() {
    // 0-1-2-3-4 as a strip: every second triangle is flipped back.
    assert_eq!(strip_to_list(&[0, 1, 2, 3, 4]), [0, 1, 2, 2, 1, 3, 2, 3, 4]);
    assert_eq!(fan_to_list(&[0, 1, 2, 3, 4]), [0, 1, 2, 0, 2, 3, 0, 3, 4]);
    for short in [&[][..], &[0], &[0, 1]] {
        assert!(strip_to_list(short).is_empty());
        assert!(fan_to_list(short).is_empty());
    }

    for mode in [5, 6] {
        let mesh = format!(
            r#""meshes": [{{"primitives": [{{"attributes": {{"POSITION": 0}}, "mode": {mode}}}]}}]"#
        );
        let model = load(&format!("mode-{mode}"), &format!("{mesh}, {ONE_NODE}"));
        assert_eq!(model.parts[0].mesh.indices, [0, 1, 2]);
    }
}

#[test]
fn materials_and_textures() {
    let dir = TempDir::new("materials");
    RgbaImage::from_pixel(2, 2, Rgba([200, 100, 50, 128])).save(dir.path("base.png")).unwrap();
    RgbImage::from_pixel(2, 2, Rgb([128, 128, 255])).save(dir.path("normal.png")).unwrap();
    RgbImage::from_pixel(2, 2, Rgb([10, 128, 255])).save(dir.path("mr.png")).unwrap();
    GrayImage::from_pixel(2, 2, Luma([77])).save(dir.path("occ.png")).unwrap();
    let rest = format!(
        r#"{FULL_MESH}, {ONE_NODE},
        "images": [{{"uri": "base.png"}}, {{"uri": "normal.png"}}, {{"uri": "mr.png"}},
                   {{"uri": "occ.png", "name": "occlusion"}}],
        "textures": [{{"source": 0}}, {{"source": 1}}, {{"source": 2}}, {{"source": 3}}],
        "materials": [
            {{"name": "bark", "doubleSided": true, "alphaMode": "MASK", "alphaCutoff": 0.3,
              "emissiveFactor": [0.1, 0.2, 0.3], "emissiveTexture": {{"index": 0}},
              "normalTexture": {{"index": 1}}, "occlusionTexture": {{"index": 3}},
              "pbrMetallicRoughness": {{
                  "baseColorFactor": [0.5, 0.6, 0.7, 1.0], "baseColorTexture": {{"index": 0}},
                  "roughnessFactor": 0.8, "metallicFactor": 0.1,
                  "metallicRoughnessTexture": {{"index": 2}}}}}},
            {{"name": "leaf", "alphaMode": "BLEND", "pbrMetallicRoughness": {{
                  "baseColorTexture": {{"index": 0}},
                  "metallicRoughnessTexture": {{"index": 2}}}}}},
            {{"name": "combined", "occlusionTexture": {{"index": 2}}, "pbrMetallicRoughness": {{
                  "metallicRoughnessTexture": {{"index": 2}}}}}},
            {{"normalTexture": {{"index": 0}}}}
        ]"#
    );
    let model = load_gltf(&write_model(&dir, &rest)).unwrap();

    let names: Vec<&str> = model.images.iter().map(|image| image.name.as_str()).collect();
    let expected_names =
        ["base.png", "normal.png", "mr.png (ORM)", "mr.png (ORM)", "mr.png", "base.png"];
    assert_eq!(names, expected_names);
    let formats: Vec<Format> = model.images.iter().map(|image| image.data.format).collect();
    let (srgb, linear) = (Format::Rgba8Srgb, Format::Rgba8Unorm);
    assert_eq!(formats, [srgb, linear, linear, linear, linear, linear]);
    let first_pixel = |image: usize| &model.images[image].data.mips[0][..4];
    assert_eq!(first_pixel(0), [200, 100, 50, 128]);
    assert_eq!(first_pixel(1), [128, 128, 255, 255]);
    assert_eq!(first_pixel(2), [77, 128, 255, 255], "separate occlusion is packed into red");
    assert_eq!(first_pixel(3), [255, 128, 255, 255], "no occlusion means unoccluded");
    assert_eq!(first_pixel(4), [10, 128, 255, 255], "a shared image is used as it is");
    assert_eq!((model.images[0].data.width, model.images[0].data.height), (2, 2));

    assert_eq!(model.materials.len(), 5, "four from the file and the default");
    let [bark, leaf, combined, unnamed] = &model.materials[..4] else {
        panic!("expected four materials");
    };
    assert_eq!(bark.name, "bark");
    assert_eq!(bark.base_color, [0.5, 0.6, 0.7, 1.0]);
    assert_eq!(bark.emissive, [0.1, 0.2, 0.3]);
    assert_eq!((bark.roughness, bark.metallic), (0.8, 0.1));
    assert_eq!((bark.base_color_texture, bark.normal_texture), (Some(0), Some(1)));
    assert_eq!((bark.orm_texture, bark.emissive_texture), (Some(2), Some(0)));
    assert_eq!((bark.alpha_cutoff, bark.double_sided, bark.uv_scale), (Some(0.3), true, 1.0));

    assert_eq!(leaf.base_color_texture, Some(0), "the same image is decoded once");
    assert_eq!(leaf.orm_texture, Some(3));
    assert_eq!(leaf.alpha_cutoff, Some(0.5), "BLEND is treated as a cutout");
    assert!(!leaf.double_sided);
    assert_eq!((leaf.base_color, leaf.roughness, leaf.metallic), ([1.0; 4], 1.0, 1.0));

    assert_eq!(combined.orm_texture, Some(4));
    assert_eq!(combined.alpha_cutoff, None);
    assert_eq!(unnamed.name, "material3");
    assert_eq!(unnamed.normal_texture, Some(5), "color and data uses are separate images");
    assert_eq!(model.parts[0].material, 4, "the default material comes after the file's");
}

#[test]
fn polyhaven_alpha_and_arm_maps() {
    let dir = TempDir::new("polyhaven");
    std::fs::create_dir_all(dir.path("textures")).unwrap();
    RgbImage::from_pixel(2, 1, Rgb([30, 90, 20]))
        .save(dir.path("textures/leaf_diff_1k.png"))
        .unwrap();
    GrayImage::from_raw(2, 1, vec![0, 255])
        .unwrap()
        .save(dir.path("textures/leaf_alpha_1k.png"))
        .unwrap();
    RgbImage::from_pixel(2, 1, Rgb([40, 128, 0]))
        .save(dir.path("textures/leaf_arm_1k.png"))
        .unwrap();
    // A diffuse map with an alpha channel of its own keeps it.
    RgbaImage::from_pixel(2, 1, Rgba([1, 2, 3, 9]))
        .save(dir.path("textures/twig_diff_1k.png"))
        .unwrap();
    GrayImage::from_pixel(2, 1, Luma([255])).save(dir.path("textures/twig_alpha_1k.png")).unwrap();
    // A diffuse map without an alpha map stays opaque.
    RgbImage::from_pixel(2, 1, Rgb([9, 9, 9])).save(dir.path("textures/bark_diff_1k.png")).unwrap();

    let rest = format!(
        r#"{FULL_MESH}, {ONE_NODE},
        "images": [{{"uri": "textures/leaf_diff_1k.png"}}, {{"uri": "textures/leaf_arm_1k.png"}},
                   {{"uri": "textures/twig_diff_1k.png"}}, {{"uri": "textures/bark_diff_1k.png"}}],
        "textures": [{{"source": 0}}, {{"source": 1}}, {{"source": 2}}, {{"source": 3}}],
        "materials": [
            {{"name": "leaf", "pbrMetallicRoughness": {{
                "baseColorTexture": {{"index": 0}}, "metallicRoughnessTexture": {{"index": 1}}}}}},
            {{"name": "leaf_mask", "alphaMode": "MASK", "alphaCutoff": 0.25,
              "pbrMetallicRoughness": {{"baseColorTexture": {{"index": 0}}}}}},
            {{"name": "twig", "pbrMetallicRoughness": {{"baseColorTexture": {{"index": 2}}}}}},
            {{"name": "bark", "pbrMetallicRoughness": {{"baseColorTexture": {{"index": 3}}}}}}
        ]"#
    );
    let model = load_gltf(&write_model(&dir, &rest)).unwrap();
    let [leaf, leaf_mask, twig, bark] = &model.materials[..4] else {
        panic!("expected four materials");
    };

    // The alpha map lands in the diffuse map's alpha channel and makes the
    // material a cutout even though the file calls it opaque.
    let diffuse = &model.images[leaf.base_color_texture.unwrap()].data;
    assert_eq!(diffuse.format, Format::Rgba8Srgb);
    assert_eq!(diffuse.mips[0], [30, 90, 20, 0, 30, 90, 20, 255]);
    assert_eq!(leaf.alpha_cutoff, Some(0.5));
    assert_eq!(leaf_mask.alpha_cutoff, Some(0.25), "the file's own cutoff wins");
    assert_eq!(leaf_mask.base_color_texture, leaf.base_color_texture);

    // The `arm` map's red channel is kept as occlusion.
    let arm = &model.images[leaf.orm_texture.unwrap()];
    assert_eq!(arm.name, "leaf_arm_1k.png");
    assert_eq!(arm.data.mips[0][..4], [40, 128, 0, 255]);

    assert_eq!(model.images[twig.base_color_texture.unwrap()].data.mips[0][..4], [1, 2, 3, 9]);
    assert_eq!(twig.alpha_cutoff, None);
    assert_eq!(model.images[bark.base_color_texture.unwrap()].data.mips[0][..4], [9, 9, 9, 255]);
    assert_eq!(bark.alpha_cutoff, None);
}

#[test]
fn texture_transforms_are_baked_into_the_uvs() {
    let dir = TempDir::new("uv-transform");
    RgbImage::from_pixel(1, 1, Rgb([1, 2, 3])).save(dir.path("base.png")).unwrap();
    let rest = format!(
        r#""meshes": [{{"primitives": [{{
            "attributes": {{"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2}}, "material": 0}}]}}],
        {ONE_NODE},
        "extensionsUsed": ["KHR_texture_transform"],
        "extensionsRequired": ["KHR_texture_transform"],
        "images": [{{"uri": "base.png"}}], "textures": [{{"source": 0}}],
        "materials": [{{"pbrMetallicRoughness": {{"baseColorTexture": {{"index": 0,
            "extensions": {{"KHR_texture_transform": {{
                "offset": [0.5, 0.25], "scale": [2, 3]}}}}}}}}}}]"#
    );
    let model = load_gltf(&write_model(&dir, &rest)).unwrap();
    let uvs: Vec<[f32; 2]> = model.parts[0].mesh.vertices.iter().map(|vertex| vertex.uv).collect();
    assert_eq!(uvs, [[0.5, 0.25], [2.5, 0.25], [0.5, 3.25]]);
    assert_eq!(model.materials[0].uv_scale, 1.0);

    // Rotation follows the reference viewers: a quarter turn takes U to -V.
    let turn =
        UvTransform { offset: Vec2::ZERO, rotation: std::f32::consts::FRAC_PI_2, scale: Vec2::ONE };
    assert!(turn.apply(Vec2::X).distance(Vec2::NEG_Y) < 1e-6);
    assert!(turn.apply(Vec2::Y).distance(Vec2::X) < 1e-6);
    assert!(turn.reorients());
}

#[test]
fn binary_gltf_with_embedded_buffer_and_image() {
    let dir = TempDir::new("glb");
    let png = png_bytes(&RgbaImage::from_pixel(1, 1, Rgba([9, 8, 7, 6])));
    let mut bin = triangle_bin();
    bin.extend(&png);
    bin.resize(bin.len().next_multiple_of(4), 0);
    let rest = format!(
        r#""meshes": [{{"primitives": [{{
            "attributes": {{"POSITION": 0, "TEXCOORD_0": 2}}, "indices": 3, "material": 0}}]}}],
        {ONE_NODE},
        "images": [{{"bufferView": 7, "mimeType": "image/png", "name": "embedded"}}],
        "textures": [{{"source": 0}}],
        "materials": [{{"pbrMetallicRoughness": {{"baseColorTexture": {{"index": 0}}}}}}]"#
    );
    let view = format!(r#"{{"buffer": 0, "byteOffset": 168, "byteLength": {}}}"#, png.len());
    let mut json = document(&format!(r#"{{"byteLength": {}}}"#, bin.len()), &rest)
        .replace(
            r#""byteOffset": 120, "byteLength": 48}"#,
            &format!(r#""byteOffset": 120, "byteLength": 48}}, {view}"#),
        )
        .into_bytes();
    json.resize(json.len().next_multiple_of(4), b' ');

    let mut glb = Vec::new();
    let total = 12 + 8 + json.len() + 8 + bin.len();
    glb.extend(b"glTF");
    glb.extend(2u32.to_le_bytes());
    glb.extend((total as u32).to_le_bytes());
    glb.extend((json.len() as u32).to_le_bytes());
    glb.extend(b"JSON");
    glb.extend(&json);
    glb.extend((bin.len() as u32).to_le_bytes());
    glb.extend(b"BIN\0");
    glb.extend(&bin);

    let model = load_gltf(&dir.write("rock.glb", &glb)).unwrap();
    assert_eq!(model.name, "rock");
    assert_eq!(positions(&model.parts[0].mesh), POSITIONS);
    assert_eq!(model.images.len(), 1);
    assert_eq!(model.images[0].name, "embedded");
    assert_eq!(model.images[0].data.mips[0], [9, 8, 7, 6]);

    // A truncated file is an error, not a panic.
    asset_error_of(&dir.write("cut.glb", &glb[..glb.len() - 40]));
    asset_error_of(&dir.write("header.glb", &glb[..10]));
}

#[test]
fn data_uris_and_escaped_file_names() {
    let dir = TempDir::new("uris");
    let png = png_bytes(&RgbaImage::from_pixel(1, 1, Rgba([1, 2, 3, 4])));
    let rest = format!(
        r#""meshes": [{{"primitives": [{{
            "attributes": {{"POSITION": 0, "TEXCOORD_0": 2}}, "indices": 3, "material": 0}}]}}],
        {ONE_NODE},
        "images": [{{"uri": "data:image/png;base64,{}"}}], "textures": [{{"source": 0}}],
        "materials": [{{"pbrMetallicRoughness": {{"baseColorTexture": {{"index": 0}}}}}}]"#,
        base64(&png)
    );
    let buffer = format!(
        r#"{{"uri": "data:application/octet-stream;base64,{}", "byteLength": 168}}"#,
        base64(&triangle_bin())
    );
    let model = load_gltf(&dir.write("embedded.gltf", document(&buffer, &rest))).unwrap();
    assert_eq!(positions(&model.parts[0].mesh), POSITIONS);
    assert_eq!(model.images[0].data.mips[0], [1, 2, 3, 4]);
    assert_eq!(model.images[0].name, "image0");

    dir.write("my tri.bin", triangle_bin());
    let buffer = r#"{"uri": "my%20tri.bin", "byteLength": 168}"#;
    let escaped = dir.write("escaped.gltf", document(buffer, &format!("{FULL_MESH}, {ONE_NODE}")));
    assert_eq!(load_gltf(&escaped).unwrap().triangle_count(), 1);
}

#[test]
fn missing_and_malformed_files_are_errors() {
    let dir = TempDir::new("malformed");
    asset_error_of(&dir.path("absent.gltf"));
    asset_error_of(&dir.write("garbage.gltf", "this is not glTF"));
    asset_error_of(&dir.write("empty.gltf", ""));

    // The .bin is missing, then too short.
    let path = dir.write("tri.gltf", document(FILE_BUFFER, &format!("{FULL_MESH}, {ONE_NODE}")));
    assert!(asset_error_of(&path).contains("tri.bin"));
    dir.write("tri.bin", &triangle_bin()[..100]);
    assert!(asset_error_of(&path).contains("100 bytes"));

    // An index that points past the last vertex.
    let mut bin = triangle_bin();
    bin[96..98].copy_from_slice(&7u16.to_le_bytes());
    dir.write("tri.bin", bin);
    assert!(asset_error_of(&path).contains("index 7 is out of range"));
}

#[test]
fn accessors_outside_their_buffer_are_errors() {
    let scene = format!("{FULL_MESH}, {ONE_NODE}");
    let cases = [
        // More elements than the buffer view holds.
        ("count", r#""count": 3, "type": "VEC3""#, r#""count": 3000, "type": "VEC3""#),
        // A buffer view that runs past the end of the buffer.
        (
            "view",
            r#""byteOffset": 36, "byteLength": 36"#,
            r#""byteOffset": 36, "byteLength": 9000"#,
        ),
        // An offset that would overflow when added to the length.
        (
            "offset",
            r#""byteOffset": 96, "byteLength": 6"#,
            r#""byteOffset": 4294967290, "byteLength": 6"#,
        ),
    ];
    for (name, from, to) in cases {
        let dir = TempDir::new(&format!("bounds-{name}"));
        dir.write("tri.bin", triangle_bin());
        let json = document(FILE_BUFFER, &scene);
        assert!(json.contains(from), "{name}");
        let message = asset_error_of(&dir.write("tri.gltf", json.replacen(from, to, 1)));
        assert!(message.contains("outside its buffer"), "{name}: {message}");
    }
}

#[test]
fn unsupported_content_is_reported() {
    let points = r#""meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "mode": 0}]}]"#;
    let message = load_error("points", &format!("{points}, {ONE_NODE}"));
    assert!(message.contains("Points"), "{message}");

    let no_positions = r#""meshes": [{"primitives": [{"attributes": {"NORMAL": 1}}]}]"#;
    let message = load_error("no-positions", &format!("{no_positions}, {ONE_NODE}"));
    assert!(message.contains("POSITION"), "{message}");

    // Normals read through the UV accessor: two components instead of three.
    let wrong_type =
        r#""meshes": [{"primitives": [{"attributes": {"POSITION": 0, "NORMAL": 2}}]}]"#;
    let message = load_error("wrong-type", &format!("{wrong_type}, {ONE_NODE}"));
    assert!(message.contains("expected 3 components"), "{message}");

    // Float indices.
    let float_indices =
        r#""meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 0}]}]"#;
    let message = load_error("float-indices", &format!("{float_indices}, {ONE_NODE}"));
    assert!(message.contains("unsigned integers"), "{message}");

    let required = format!(r#"{FULL_MESH}, {ONE_NODE}, "extensionsRequired": ["EXT_made_up"]"#);
    load_error("required-extension", &required);

    let second_uv_set = format!(
        r#"{FULL_MESH}, {ONE_NODE}, "images": [{{"uri": "base.png"}}],
        "textures": [{{"source": 0}}],
        "materials": [{{"name": "lightmapped",
                       "occlusionTexture": {{"index": 0, "texCoord": 1}}}}]"#
    );
    let message = load_error("second-uv-set", &second_uv_set);
    assert!(message.contains("lightmapped") && message.contains("set 1"), "{message}");

    // A texture that is not an image names the image file.
    let dir = TempDir::new("bad-image");
    dir.write("base.png", "not a png");
    let bad_image = format!(
        r#"{FULL_MESH}, {ONE_NODE}, "images": [{{"uri": "base.png"}}],
        "textures": [{{"source": 0}}],
        "materials": [{{"pbrMetallicRoughness": {{"baseColorTexture": {{"index": 0}}}}}}]"#
    );
    let error = load_gltf(&write_model(&dir, &bad_image)).unwrap_err();
    assert!(matches!(error, Error::Asset(_)));
    assert!(error.to_string().contains("base.png"), "{error}");

    // So does one that is missing.
    let dir = TempDir::new("missing-image");
    let message = asset_error_of(&write_model(&dir, &bad_image));
    assert!(message.contains("base.png"), "{message}");
}
