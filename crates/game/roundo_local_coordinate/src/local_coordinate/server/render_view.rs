use super::super::pcg::local_chunk_position;
use crate::{
    CHUNK_EDGE_LENGTH, ChunkCoordinate, CoordinateIncarnation, LocalCoordinate, LocalCoordinateId,
};
use bevy::prelude::{Component, Vec3};
use roundo_infrastructure::user_config::{MAX_CHUNK_VIEW_DISTANCE, MIN_CHUNK_VIEW_DISTANCE};
use std::ops::RangeInclusive;

/// Opts a procedural coordinate into view-driven generation and rendering.
/// The default is an inactive view: physics can retain chunks, but none are
/// drawn. A coordinate without this component keeps its ordinary presentation.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq)]
pub struct PcgRenderView(Option<SphericalView>);

#[derive(Clone, Copy, Debug, PartialEq)]
struct SphericalView {
    installation: CoordinateIncarnation,
    center: [f64; 3],
    radius_squared: f64,
    minimum: ChunkCoordinate,
    maximum: ChunkCoordinate,
}

impl PcgRenderView {
    /// Selects whole chunks intersecting a sphere in coordinate-local voxel units.
    pub fn spherical(
        installation: CoordinateIncarnation,
        center: Vec3,
        radius: f32,
    ) -> Result<Self, &'static str> {
        if !(MIN_CHUNK_VIEW_DISTANCE..=MAX_CHUNK_VIEW_DISTANCE).contains(&radius) {
            return Err("render radius is outside the client setting's range");
        }
        if !center.is_finite() {
            return Err("render view origin must be finite");
        }
        let center = center.to_array().map(f64::from);
        if local_chunk_position(center.map(chunk_axis)).is_none() {
            return Err("render view origin is outside local chunk storage");
        }
        let radius = f64::from(radius);
        Ok(Self(Some(SphericalView {
            installation,
            center,
            radius_squared: radius * radius,
            minimum: center
                .map(|value| ((value - radius) / CHUNK_EDGE_LENGTH as f64).ceil() as i64 - 1),
            maximum: center.map(|value| chunk_axis(value + radius)),
        })))
    }

    pub(crate) fn for_installation(
        self,
        coordinate: &LocalCoordinate,
        identity: LocalCoordinateId,
    ) -> Self {
        if self.0.is_some_and(|view| {
            coordinate.incarnation == Some(view.installation)
                && identity == view.installation.identity()
        }) {
            self
        } else {
            Self::default()
        }
    }

    pub(crate) fn contains(self, position: ChunkCoordinate) -> bool {
        self.0
            .is_some_and(|view| view.distance_squared(position) <= view.radius_squared)
    }

    pub(super) fn positions(
        self,
        nonempty: [RangeInclusive<i64>; 3],
    ) -> impl Iterator<Item = ChunkCoordinate> {
        self.0.into_iter().flat_map(move |view| {
            let [x, y, z] = std::array::from_fn(|axis| {
                view.minimum[axis].max(*nonempty[axis].start())
                    ..=view.maximum[axis].min(*nonempty[axis].end())
            });
            z.flat_map(move |z| {
                let x = x.clone();
                y.clone()
                    .flat_map(move |y| x.clone().map(move |x| [x, y, z]))
            })
            .filter(move |&position| {
                view.distance_squared(position) <= view.radius_squared
                    && local_chunk_position(position).is_some()
            })
        })
    }

    pub(super) fn distance_squared(self, position: ChunkCoordinate) -> f64 {
        self.0.map_or(0.0, |view| view.distance_squared(position))
    }
}

impl SphericalView {
    fn distance_squared(self, position: ChunkCoordinate) -> f64 {
        let edge = CHUNK_EDGE_LENGTH as f64;
        self.center
            .into_iter()
            .zip(position)
            .map(|(center, axis)| {
                let minimum = axis as f64 * edge;
                (center - center.clamp(minimum, minimum + edge)).powi(2)
            })
            .sum()
    }
}

fn chunk_axis(value: f64) -> i64 {
    (value / CHUNK_EDGE_LENGTH as f64).floor() as i64
}
