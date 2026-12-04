//! Cheaper versions of a mesh for drawing it far away ("levels of detail").
//!
//! Two methods, for two kinds of geometry:
//!
//! - [`thin_cards`] for foliage, which is made of thousands of small separate
//!   pieces (leaf and twig cards). It removes most of the pieces and enlarges
//!   the rest, so the plant keeps its shape and how much of the view it
//!   covers.
//! - [`simplify`] for solid shapes such as rocks and trunks. It merges
//!   vertices that are close together, which removes detail smaller than a
//!   chosen size.

use std::collections::HashMap;

use glam::{Vec2, Vec3, Vec4};
use tarn_scene::{MeshData, Vertex};

/// Finds the connected pieces of a mesh: returns, for every vertex, the
/// number of the piece it belongs to, and the number of pieces. Two vertices
/// are in the same piece if a chain of triangles links them.
fn pieces(mesh: &MeshData) -> (Vec<u32>, u32) {
    // Union-find over vertices.
    let mut parent: Vec<u32> = (0..mesh.vertices.len() as u32).collect();
    fn root(parent: &mut [u32], mut vertex: u32) -> u32 {
        while parent[vertex as usize] != vertex {
            // Path halving keeps the trees shallow.
            parent[vertex as usize] = parent[parent[vertex as usize] as usize];
            vertex = parent[vertex as usize];
        }
        vertex
    }
    for triangle in mesh.indices.as_chunks::<3>().0 {
        let a = root(&mut parent, triangle[0]);
        for &corner in &triangle[1..] {
            let b = root(&mut parent, corner);
            parent[b as usize] = a;
        }
    }
    let mut numbers = HashMap::new();
    let mut piece_of = vec![0; mesh.vertices.len()];
    for vertex in 0..mesh.vertices.len() as u32 {
        let top = root(&mut parent, vertex);
        let next = numbers.len() as u32;
        piece_of[vertex as usize] = *numbers.entry(top).or_insert(next);
    }
    (piece_of, numbers.len() as u32)
}

/// A repeatable pseudo-random value in 0..1 for a piece number.
fn chance(piece: u32, seed: u32) -> f32 {
    let mut h = piece.wrapping_mul(0x9e37_79b1) ^ seed.wrapping_mul(0x85eb_ca77);
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb_352d);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846c_a68b);
    h ^= h >> 16;
    (h >> 8) as f32 / (1u32 << 24) as f32
}

/// Keeps about the fraction `keep` (0..1) of a mesh's separate pieces, chosen
/// at random, and enlarges each one about its center so the whole still
/// covers a similar area. Meant for foliage: a tree with a tenth of its twigs,
/// each three times the size, looks the same from far enough away.
///
/// `seed` selects which pieces survive. Using the same seed for every level
/// of detail of a mesh makes each level a subset of the one before, so
/// switching between them is less visible.
///
/// ```
/// use tarn_asset::thin_cards;
/// use tarn_scene::MeshData;
/// use glam::Vec3;
///
/// // Twenty separate squares.
/// let mut mesh = MeshData::default();
/// for i in 0..20u32 {
///     let mut card = MeshData::plane(1.0, 1, 1.0);
///     for vertex in &mut card.vertices {
///         vertex.position[0] += i as f32 * 3.0;
///     }
///     let base = mesh.vertices.len() as u32;
///     mesh.vertices.extend(card.vertices);
///     mesh.indices.extend(card.indices.iter().map(|index| index + base));
/// }
/// let thinned = thin_cards(&mesh, 0.25, 7);
/// assert!(thinned.triangle_count() < mesh.triangle_count() / 2);
/// assert!(thinned.triangle_count() > 0);
/// ```
pub fn thin_cards(mesh: &MeshData, keep: f32, seed: u32) -> MeshData {
    let keep = keep.clamp(0.0, 1.0);
    let (piece_of, count) = pieces(mesh);
    if count == 0 {
        return MeshData::default();
    }
    // Center of each piece.
    let mut centers = vec![(Vec3::ZERO, 0u32); count as usize];
    for (vertex, &piece) in mesh.vertices.iter().zip(&piece_of) {
        let center = &mut centers[piece as usize];
        center.0 += Vec3::from(vertex.position);
        center.1 += 1;
    }
    // Enlarging by 1 / sqrt(keep) would keep the covered area exactly, but
    // large cards overlap more, so a little less looks closer.
    let scale = if keep > 0.0 { keep.powf(-0.45) } else { 1.0 };
    let survives = |piece: u32| chance(piece, seed) < keep;

    let mut result = MeshData::default();
    let mut remap = vec![u32::MAX; mesh.vertices.len()];
    for (index, (vertex, &piece)) in mesh.vertices.iter().zip(&piece_of).enumerate() {
        if !survives(piece) {
            continue;
        }
        let (sum, vertices) = centers[piece as usize];
        let center = sum / vertices as f32;
        let position = center + (Vec3::from(vertex.position) - center) * scale;
        remap[index] = result.vertices.len() as u32;
        result.vertices.push(Vertex { position: position.to_array(), ..*vertex });
    }
    for triangle in mesh.indices.as_chunks::<3>().0 {
        if remap[triangle[0] as usize] != u32::MAX {
            result.indices.extend(triangle.iter().map(|&index| remap[index as usize]));
        }
    }
    result
}

/// Simplifies a solid mesh by merging all vertices that fall into the same
/// cell of a grid with `cells` cells along the mesh's longest side, and
/// dropping the triangles that collapse. Detail smaller than a cell
/// disappears; the overall shape stays.
///
/// Vertices that are merged get the average of their normals, tangents and
/// texture coordinates. Vertices on opposite sides of a texture seam land in
/// the same cell but are kept apart, so textures do not smear across seams.
///
/// ```
/// use tarn_asset::simplify;
/// use tarn_scene::MeshData;
///
/// let sphere = MeshData::sphere(1.0, 96);
/// let coarse = simplify(&sphere, 12);
/// assert!(coarse.triangle_count() < sphere.triangle_count() / 4);
/// assert!(coarse.triangle_count() > 100);
/// ```
pub fn simplify(mesh: &MeshData, cells: u32) -> MeshData {
    if mesh.vertices.is_empty() {
        return MeshData::default();
    }
    let (min, max) = mesh.bounds();
    let size = (max - min).max_element().max(1e-6);
    let cell = size / cells.max(1) as f32;
    // Texture coordinates are bucketed too, coarsely, to keep the two sides
    // of a seam apart.
    const UV_CELLS: f32 = 6.0;

    struct Cluster {
        position: Vec3,
        normal: Vec3,
        tangent: Vec4,
        uv: Vec2,
        count: f32,
    }
    let mut clusters: Vec<Cluster> = Vec::new();
    let mut lookup: HashMap<[i32; 5], u32> = HashMap::new();
    let remap: Vec<u32> = mesh
        .vertices
        .iter()
        .map(|vertex| {
            let position = Vec3::from(vertex.position);
            let grid = ((position - min) / cell).floor();
            let uv = Vec2::from(vertex.uv);
            let key = [
                grid.x as i32,
                grid.y as i32,
                grid.z as i32,
                (uv.x * UV_CELLS).floor() as i32,
                (uv.y * UV_CELLS).floor() as i32,
            ];
            let index = *lookup.entry(key).or_insert_with(|| {
                clusters.push(Cluster {
                    position: Vec3::ZERO,
                    normal: Vec3::ZERO,
                    tangent: Vec4::ZERO,
                    uv: Vec2::ZERO,
                    count: 0.0,
                });
                clusters.len() as u32 - 1
            });
            let cluster = &mut clusters[index as usize];
            cluster.position += position;
            cluster.normal += Vec3::from(vertex.normal);
            cluster.tangent += Vec4::from(vertex.tangent);
            cluster.uv += uv;
            cluster.count += 1.0;
            index
        })
        .collect();

    let vertices = clusters
        .iter()
        .map(|cluster| {
            let tangent = cluster.tangent.truncate().normalize_or(Vec3::X);
            Vertex {
                position: (cluster.position / cluster.count).to_array(),
                normal: cluster.normal.normalize_or(Vec3::Y).to_array(),
                tangent: [tangent.x, tangent.y, tangent.z, cluster.tangent.w.signum()],
                uv: (cluster.uv / cluster.count).to_array(),
            }
        })
        .collect();
    let mut result = MeshData { vertices, ..MeshData::default() };
    for triangle in mesh.indices.as_chunks::<3>().0 {
        let [a, b, c] = [0, 1, 2].map(|corner| remap[triangle[corner] as usize]);
        if a != b && b != c && a != c {
            result.indices.extend([a, b, c]);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cards(count: u32) -> MeshData {
        let mut mesh = MeshData::default();
        for i in 0..count {
            let mut card = MeshData::plane(1.0, 2, 1.0);
            for vertex in &mut card.vertices {
                vertex.position[0] += i as f32 * 3.0;
            }
            let base = mesh.vertices.len() as u32;
            mesh.vertices.extend(card.vertices);
            mesh.indices.extend(card.indices.iter().map(|index| index + base));
        }
        mesh
    }

    #[test]
    fn pieces_are_found() {
        let mesh = cards(7);
        let (piece_of, count) = pieces(&mesh);
        assert_eq!(count, 7);
        // All nine vertices of a card share a piece.
        assert!(
            piece_of
                .as_chunks::<9>()
                .0
                .iter()
                .all(|card| card.iter().all(|&piece| piece == card[0]))
        );
    }

    #[test]
    fn thinning_keeps_whole_pieces_and_enlarges_them() {
        let mesh = cards(400);
        let thinned = thin_cards(&mesh, 0.1, 3);
        let kept = thinned.triangle_count() / 8;
        assert_eq!(thinned.triangle_count() % 8, 0, "cards are kept whole");
        assert!((20..=70).contains(&kept), "kept {kept} of 400");
        // Each surviving card is larger than before but centered where it was.
        let first: Vec<Vec3> =
            thinned.vertices[..9].iter().map(|vertex| Vec3::from(vertex.position)).collect();
        let width = first.iter().map(|p| p.z).fold(f32::MIN, f32::max)
            - first.iter().map(|p| p.z).fold(f32::MAX, f32::min);
        assert!(width > 2.0 && width < 4.0, "{width}");
        // A lower level with the same seed is a subset of a higher one.
        let thinner = thin_cards(&mesh, 0.02, 3);
        assert!(thinner.triangle_count() < thinned.triangle_count());
        assert!(thin_cards(&mesh, 1.0, 3).triangle_count() == mesh.triangle_count());
        assert!(thin_cards(&mesh, 0.0, 3).indices.is_empty());
    }

    #[test]
    fn simplifying_keeps_the_shape() {
        let sphere = MeshData::sphere(2.0, 128);
        let coarse = simplify(&sphere, 10);
        assert!(coarse.triangle_count() < sphere.triangle_count() / 10);
        let (min, max) = coarse.bounds();
        assert!((max - min).min_element() > 3.4, "still about four meters across");
        for vertex in &coarse.vertices {
            let position = Vec3::from(vertex.position);
            assert!(position.length() > 1.6 && position.length() < 2.05);
            // Normals still point outward.
            assert!(Vec3::from(vertex.normal).dot(position.normalize()) > 0.7);
        }
        assert!(coarse.indices.iter().all(|&index| (index as usize) < coarse.vertices.len()));
    }
}
