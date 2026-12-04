//! Triangle meshes as plain CPU data.

use bytemuck::{Pod, Zeroable};
use tarn_core::math::*;

/// One mesh vertex. The layout (48 bytes) matches `Vertex` in
/// `shaders/core/scene.hlsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Vertex {
    /// Position in the mesh's local space, in meters.
    pub position: [f32; 3],
    /// Unit surface normal.
    pub normal: [f32; 3],
    /// Unit tangent along increasing U in `xyz`. `w` is the bitangent sign:
    /// the bitangent (the "up" axis of a normal map) is
    /// `cross(normal, tangent) * w`, as in glTF.
    pub tangent: [f32; 4],
    /// Texture coordinate.
    pub uv: [f32; 2],
}

/// An indexed triangle list. Triangles are counter-clockwise when seen from
/// their front.
#[derive(Clone, Debug, Default)]
pub struct MeshData {
    /// The vertices.
    pub vertices: Vec<Vertex>,
    /// Three indices per triangle.
    pub indices: Vec<u32>,
}

impl MeshData {
    /// An axis-aligned box centered on the origin, with `half` as its
    /// half-extents. Each face has its own vertices and a 0..1 UV square.
    pub fn cuboid(half: Vec3) -> Self {
        let mut mesh = Self::default();
        // (normal, tangent) for the six faces; the bitangent is their cross product.
        let faces = [
            (Vec3::X, Vec3::NEG_Z),
            (Vec3::NEG_X, Vec3::Z),
            (Vec3::Y, Vec3::X),
            (Vec3::NEG_Y, Vec3::X),
            (Vec3::Z, Vec3::X),
            (Vec3::NEG_Z, Vec3::NEG_X),
        ];
        for (normal, tangent) in faces {
            let bitangent = normal.cross(tangent);
            let base = mesh.vertices.len() as u32;
            for (u, v) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
                let local: Vec3 = normal + tangent * (u * 2.0 - 1.0) + bitangent * (v * 2.0 - 1.0);
                mesh.vertices.push(Vertex {
                    position: (local * half).to_array(),
                    normal: normal.to_array(),
                    tangent: tangent.extend(1.0).to_array(),
                    uv: [u, 1.0 - v],
                });
            }
            mesh.indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
        }
        mesh
    }

    /// A flat square in the XZ plane facing +Y, `size` meters on a side,
    /// divided into `cells` x `cells` quads. UVs repeat `uv_repeat` times
    /// across it.
    pub fn plane(size: f32, cells: u32, uv_repeat: f32) -> Self {
        let cells = cells.max(1);
        let mut mesh = Self::default();
        for z in 0..=cells {
            for x in 0..=cells {
                let (u, v) = (x as f32 / cells as f32, z as f32 / cells as f32);
                mesh.vertices.push(Vertex {
                    position: [(u - 0.5) * size, 0.0, (v - 0.5) * size],
                    normal: [0.0, 1.0, 0.0],
                    tangent: [1.0, 0.0, 0.0, 1.0],
                    uv: [u * uv_repeat, v * uv_repeat],
                });
            }
        }
        let row = cells + 1;
        for z in 0..cells {
            for x in 0..cells {
                let a = z * row + x;
                mesh.indices.extend([a, a + row, a + 1, a + 1, a + row, a + row + 1]);
            }
        }
        mesh
    }

    /// A UV sphere of the given radius with `segments` longitudinal and
    /// `segments / 2` latitudinal divisions.
    pub fn sphere(radius: f32, segments: u32) -> Self {
        let segments = segments.max(4);
        let rings = segments / 2;
        let mut mesh = Self::default();
        for ring in 0..=rings {
            let v = ring as f32 / rings as f32;
            let (sin_theta, cos_theta) = (v * std::f32::consts::PI).sin_cos();
            for segment in 0..=segments {
                let u = segment as f32 / segments as f32;
                let (sin_phi, cos_phi) = (u * std::f32::consts::TAU).sin_cos();
                let normal = vec3(sin_theta * cos_phi, cos_theta, -sin_theta * sin_phi);
                mesh.vertices.push(Vertex {
                    position: (normal * radius).to_array(),
                    normal: normal.to_array(),
                    tangent: [-sin_phi, 0.0, -cos_phi, 1.0],
                    uv: [u, v],
                });
            }
        }
        let row = segments + 1;
        for ring in 0..rings {
            for segment in 0..segments {
                let a = ring * row + segment;
                mesh.indices.extend([a, a + row, a + 1, a + 1, a + row, a + row + 1]);
            }
        }
        mesh
    }

    /// The axis-aligned bounding box as `(min, max)`. Both are zero for an
    /// empty mesh.
    pub fn bounds(&self) -> (Vec3, Vec3) {
        let mut points = self.vertices.iter().map(|vertex| Vec3::from(vertex.position));
        let Some(first) = points.next() else {
            return (Vec3::ZERO, Vec3::ZERO);
        };
        points.fold((first, first), |(min, max), point| (min.min(point), max.max(point)))
    }

    /// Recomputes smooth vertex normals from the triangles, weighting each
    /// triangle by its area.
    pub fn compute_normals(&mut self) {
        let mut normals = vec![Vec3::ZERO; self.vertices.len()];
        for triangle in self.indices.as_chunks::<3>().0 {
            let [a, b, c] = [triangle[0] as usize, triangle[1] as usize, triangle[2] as usize];
            let (pa, pb, pc) = (
                Vec3::from(self.vertices[a].position),
                Vec3::from(self.vertices[b].position),
                Vec3::from(self.vertices[c].position),
            );
            let weighted = (pb - pa).cross(pc - pa);
            normals[a] += weighted;
            normals[b] += weighted;
            normals[c] += weighted;
        }
        for (vertex, normal) in self.vertices.iter_mut().zip(normals) {
            vertex.normal = normal.try_normalize().unwrap_or(Vec3::Y).to_array();
        }
    }

    /// Recomputes tangents from positions and UVs. Call after the normals are
    /// final. Meshes without usable UVs get an arbitrary tangent perpendicular
    /// to the normal.
    pub fn compute_tangents(&mut self) {
        let count = self.vertices.len();
        let mut tangents = vec![Vec3::ZERO; count];
        let mut bitangents = vec![Vec3::ZERO; count];
        for triangle in self.indices.as_chunks::<3>().0 {
            let [a, b, c] = [triangle[0] as usize, triangle[1] as usize, triangle[2] as usize];
            let (va, vb, vc) = (self.vertices[a], self.vertices[b], self.vertices[c]);
            let edge1 = Vec3::from(vb.position) - Vec3::from(va.position);
            let edge2 = Vec3::from(vc.position) - Vec3::from(va.position);
            let duv1 = Vec2::from(vb.uv) - Vec2::from(va.uv);
            let duv2 = Vec2::from(vc.uv) - Vec2::from(va.uv);
            let determinant = duv1.x * duv2.y - duv2.x * duv1.y;
            if determinant.abs() < 1e-12 {
                continue;
            }
            let tangent = (edge1 * duv2.y - edge2 * duv1.y) / determinant;
            let bitangent = (edge2 * duv1.x - edge1 * duv2.x) / determinant;
            for index in [a, b, c] {
                tangents[index] += tangent;
                bitangents[index] += bitangent;
            }
        }
        for (index, vertex) in self.vertices.iter_mut().enumerate() {
            let normal = Vec3::from(vertex.normal);
            // Gram-Schmidt: make the tangent perpendicular to the normal.
            let tangent = (tangents[index] - normal * normal.dot(tangents[index]))
                .try_normalize()
                .unwrap_or_else(|| normal.any_orthonormal_vector());
            // `bitangents` points along increasing V, which is "down" in a
            // normal map, so the sign is positive when the two disagree.
            let sign = if normal.cross(tangent).dot(bitangents[index]) > 0.0 { -1.0 } else { 1.0 };
            vertex.tangent = tangent.extend(sign).to_array();
        }
    }

    /// Number of triangles.
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every triangle of a closed shape centered on the origin should face outward.
    fn faces_outward(mesh: &MeshData) -> bool {
        mesh.indices.as_chunks::<3>().0.iter().all(|triangle| {
            let [a, b, c] =
                [0, 1, 2].map(|i| Vec3::from(mesh.vertices[triangle[i] as usize].position));
            let normal = (b - a).cross(c - a);
            normal.length_squared() < 1e-12 || normal.dot(a + b + c) > 0.0
        })
    }

    #[test]
    fn cuboid_is_closed_and_outward() {
        let mesh = MeshData::cuboid(vec3(1.0, 2.0, 3.0));
        assert_eq!(mesh.vertices.len(), 24);
        assert_eq!(mesh.triangle_count(), 12);
        assert!(faces_outward(&mesh));
        assert_eq!(mesh.bounds(), (vec3(-1.0, -2.0, -3.0), vec3(1.0, 2.0, 3.0)));
    }

    #[test]
    fn sphere_faces_outward() {
        assert!(faces_outward(&MeshData::sphere(2.0, 16)));
    }

    #[test]
    fn plane_faces_up() {
        let mesh = MeshData::plane(10.0, 4, 1.0);
        for triangle in mesh.indices.as_chunks::<3>().0 {
            let [a, b, c] =
                [0, 1, 2].map(|i| Vec3::from(mesh.vertices[triangle[i] as usize].position));
            assert!((b - a).cross(c - a).y > 0.0);
        }
    }

    #[test]
    fn computed_normals_and_tangents_match_analytic_ones() {
        let mut mesh = MeshData::plane(4.0, 2, 1.0);
        for vertex in &mut mesh.vertices {
            vertex.normal = [0.0; 3];
            vertex.tangent = [0.0; 4];
        }
        mesh.compute_normals();
        mesh.compute_tangents();
        for vertex in &mesh.vertices {
            assert!(Vec3::from(vertex.normal).distance(Vec3::Y) < 1e-5);
            assert!(Vec4::from(vertex.tangent).distance(vec4(1.0, 0.0, 0.0, 1.0)) < 1e-5);
        }
    }
}
