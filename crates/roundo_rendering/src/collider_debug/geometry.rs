use avian3d::parry::{
    math::Pose,
    shape::{SharedShape, SupportMap, TypedShape},
    transformation::try_convex_hull,
};
use bevy::{
    asset::RenderAssetUsages, gizmos::GizmoAsset, mesh::Indices, prelude::*,
    render::render_resource::PrimitiveTopology,
};
use std::collections::HashMap;

// Same radial tessellation as Avian's curved debug outlines.
const CURVE_SUBDIVISIONS: u32 = 32;

type Surface = (Vec<Vec3>, Vec<[u32; 3]>);
type Outline = (Vec<Vec3>, Vec<[u32; 2]>);

#[derive(Default)]
pub(super) struct ColliderGeometry {
    positions: Vec<[f32; 3]>,
    indices: Vec<u32>,
    outline: GizmoAsset,
}

impl ColliderGeometry {
    pub(super) fn build(
        shape: &SharedShape,
        color: Color,
    ) -> Result<(Option<Mesh>, GizmoAsset), String> {
        let mut geometry = Self::default();
        geometry.append(shape.as_typed_shape(), Pose::IDENTITY, color)?;
        let mesh = (!geometry.indices.is_empty()).then(|| {
            Mesh::new(
                PrimitiveTopology::TriangleList,
                RenderAssetUsages::RENDER_WORLD,
            )
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, geometry.positions)
            .with_inserted_indices(Indices::U32(geometry.indices))
            .with_computed_smooth_normals()
        });
        Ok((mesh, geometry.outline))
    }

    fn append(&mut self, shape: TypedShape<'_>, pose: Pose, color: Color) -> Result<(), String> {
        use TypedShape::*;
        let n = CURVE_SUBDIVISIONS;
        match shape {
            Compound(compound) => {
                for (child_pose, shape) in compound.shapes() {
                    self.append(shape.as_typed_shape(), pose * *child_pose, color)?;
                }
            }
            Cuboid(cuboid) => {
                self.surface_with_outline(cuboid.to_trimesh(), cuboid.to_outline(), pose, color);
            }
            TriMesh(mesh) => self.polyhedral(mesh.vertices(), mesh.indices(), pose, color),
            Triangle(triangle) => {
                self.polyhedral(
                    &[triangle.a, triangle.b, triangle.c],
                    &[[0, 1, 2]],
                    pose,
                    color,
                );
            }
            ConvexPolyhedron(polyhedron) => {
                let (vertices, triangles) = polyhedron.to_trimesh();
                self.polyhedral(&vertices, &triangles, pose, color);
            }
            HeightField(field) => {
                let (vertices, triangles) = field.to_trimesh();
                self.polyhedral(&vertices, &triangles, pose, color);
            }
            Voxels(voxels) => {
                self.surface_with_outline(voxels.to_trimesh(), voxels.to_outline(), pose, color);
            }
            Segment(segment) => self.outline.line(pose * segment.a, pose * segment.b, color),
            Polyline(polyline) => self.lines(polyline.vertices(), polyline.indices(), pose, color),
            Ball(ball) => {
                self.surface_with_outline(ball.to_trimesh(n, n), ball.to_outline(n), pose, color);
            }
            Capsule(capsule) => {
                self.surface_with_outline(
                    capsule.to_trimesh(n, n),
                    capsule.to_outline(n),
                    pose,
                    color,
                );
            }
            Cylinder(cylinder) => {
                self.surface_with_outline(
                    cylinder.to_trimesh(n),
                    cylinder.to_outline(n),
                    pose,
                    color,
                );
            }
            Cone(cone) => {
                self.surface_with_outline(cone.to_trimesh(n), cone.to_outline(n), pose, color);
            }
            RoundCuboid(rounded) => self.rounded(rounded.to_outline(n), pose, color)?,
            RoundConvexPolyhedron(rounded) => self.rounded(rounded.to_outline(n), pose, color)?,
            RoundCylinder(rounded) => self.rounded(rounded.to_outline(n, n), pose, color)?,
            RoundCone(rounded) => self.rounded(rounded.to_outline(n, n), pose, color)?,
            RoundTriangle(rounded) => {
                let directions = avian3d::parry::shape::Ball::new(1.0).to_trimesh(n, n).0;
                let points: Vec<_> = directions
                    .into_iter()
                    .map(|direction| rounded.local_support_point(direction))
                    .collect();
                let (vertices, triangles) = hull(&points)?;
                self.polyhedral(&vertices, &triangles, pose, color);
            }
            HalfSpace(_) => return Err("an unbounded half-space has no finite outline".into()),
            Custom(_) => return Err("the custom collider does not expose debug geometry".into()),
        }
        Ok(())
    }

    fn surface_with_outline(
        &mut self,
        (vertices, triangles): Surface,
        (points, edges): Outline,
        pose: Pose,
        color: Color,
    ) {
        self.faces(&vertices, &triangles, pose);
        self.lines(&points, &edges, pose, color);
    }

    fn rounded(&mut self, outline: Outline, pose: Pose, color: Color) -> Result<(), String> {
        let surface = hull(&outline.0)?;
        self.surface_with_outline(surface, outline, pose, color);
        Ok(())
    }

    fn faces(&mut self, vertices: &[Vec3], triangles: &[[u32; 3]], pose: Pose) {
        let offset = u32::try_from(self.positions.len()).expect("debug mesh fits in u32 indices");
        self.positions
            .extend(vertices.iter().map(|&point| (pose * point).to_array()));
        self.indices
            .extend(triangles.iter().flatten().map(|&index| offset + index));
    }

    fn lines(&mut self, vertices: &[Vec3], edges: &[[u32; 2]], pose: Pose, color: Color) {
        for &[a, b] in edges {
            self.outline.line(
                pose * vertices[a as usize],
                pose * vertices[b as usize],
                color,
            );
        }
    }

    fn polyhedral(&mut self, vertices: &[Vec3], triangles: &[[u32; 3]], pose: Pose, color: Color) {
        self.faces(vertices, triangles, pose);
        let mut edges = HashMap::new();
        for triangle in triangles {
            let [a, b, c] = triangle.map(|i| vertices[i as usize]);
            let Some(normal) = (b - a).cross(c - a).try_normalize() else {
                continue;
            };
            for (start, end) in [(a, b), (b, c), (c, a)] {
                // Adjacent voxel faces can share positions without sharing vertex indices.
                let mut key = [point_bits(start), point_bits(end)];
                key.sort_unstable();
                let edge = edges.entry(key).or_insert((normal, 0_u32, true));
                edge.1 += 1;
                edge.2 &= edge.0.abs_diff_eq(normal, f32::EPSILON)
                    || edge.0.abs_diff_eq(-normal, f32::EPSILON);
            }
        }
        for (key, (_, count, coplanar)) in edges {
            // Retain boundary edges and creases, not diagonals or coplanar tile seams.
            if count != 2 || !coplanar {
                let [a, b] = key.map(|bits| Vec3::from_array(bits.map(f32::from_bits)));
                self.outline.line(pose * a, pose * b, color);
            }
        }
    }
}

fn hull(points: &[Vec3]) -> Result<Surface, String> {
    try_convex_hull(points)
        .map_err(|error| format!("cannot tessellate rounded collider: {error:?}"))
}

fn point_bits(point: Vec3) -> [u32; 3] {
    point
        .to_array()
        .map(|value| if value == 0.0 { 0 } else { value.to_bits() })
}
