//! Deterministic, disjoint bubble placement in chunk space, independent of terrain.

use super::{ChunkCoordinate, spatial_seed::hash_cell};
use rand::{RngExt, SeedableRng};
use rand_chacha::ChaCha8Rng;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BubbleLayoutError {
    RadiusTooSmall,
    RadiusRangeNotIncreasing,
}

/// A sphere centered at a world chunk-grid vertex. Coordinates are widened so
/// a bubble center remains exact even next to the limits of `ChunkCoordinate`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Bubble {
    pub center_in_chunks: [i128; 3],
    pub radius_in_chunks: u32,
}

impl Bubble {
    /// A chunk belongs to this bubble only when its entire cube fits.
    pub fn contains_chunk(self, position: ChunkCoordinate) -> bool {
        let radius = u128::from(self.radius_in_chunks);
        let mut distance_squared = 0;
        for (minimum, center) in position
            .map(i128::from)
            .into_iter()
            .zip(self.center_in_chunks)
        {
            let farthest = minimum.abs_diff(center).max((minimum + 1).abs_diff(center));
            if farthest > radius {
                return false;
            }
            distance_squared += farthest * farthest;
        }
        distance_squared <= radius * radius
    }
}

/// A seeded Poisson placement process on chunk-grid vertices, with local
/// thinning for separation. Bins index candidates but impose no occupancy quota.
/// Retained spheres are disjoint and each has a nearest neighbor within
/// `2R..=4R`, where `R` is the mean of the configured candidate radii.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BubbleLayout {
    minimum_radius: u32,
    maximum_radius: u32,
    mean_diameter: i64,
}

impl BubbleLayout {
    /// Takes inclusive radii in chunks. The minimum must fit a whole chunk at
    /// a grid vertex and the range must allow different radii.
    pub fn new(minimum_radius: u32, maximum_radius: u32) -> Result<Self, BubbleLayoutError> {
        if minimum_radius < 2 {
            return Err(BubbleLayoutError::RadiusTooSmall);
        }
        if maximum_radius <= minimum_radius {
            return Err(BubbleLayoutError::RadiusRangeNotIncreasing);
        }

        Ok(Self {
            minimum_radius,
            maximum_radius,
            mean_diameter: i64::from(minimum_radius) + i64::from(maximum_radius),
        })
    }

    /// Returns the unique bubble that can use this whole chunk, if any.
    pub fn bubble_at(self, position: ChunkCoordinate, seed: u64) -> Option<Bubble> {
        let mut query = BubbleQuery {
            layout: self,
            seed,
            bins: HashMap::new(),
        };
        query
            .find_nearby(
                position.map(i128::from),
                i128::from(self.maximum_radius),
                |query, candidate, _| {
                    candidate.bubble.contains_chunk(position)
                        && query.is_uncontested(candidate)
                        && query.has_neighbor(candidate)
                },
            )
            .map(|candidate| candidate.bubble)
    }

    fn candidates_in_bin(self, bin: [i64; 3], seed: u64) -> Vec<Candidate> {
        let mut random = ChaCha8Rng::seed_from_u64(hash_cell(seed, bin));
        let edge = self.mean_diameter;
        // Splitting a Poisson(1) count uniformly over the bin gives every
        // vertex the same candidate intensity, including at bin boundaries.
        let mut count = 0;
        let mut product = random.random::<f64>();
        while product > 1.0 / std::f64::consts::E {
            count += 1;
            product *= random.random::<f64>();
        }
        (0..count)
            .map(|ordinal| Candidate {
                bubble: Bubble {
                    center_in_chunks: bin.map(|axis| {
                        i128::from(axis) * i128::from(edge)
                            + i128::from(random.random_range(0..edge))
                    }),
                    radius_in_chunks: random
                        .random_range(self.minimum_radius..=self.maximum_radius),
                },
                priority: random.random(),
                ordinal,
            })
            .collect()
    }
}

#[derive(Clone, Copy)]
struct Candidate {
    bubble: Bubble,
    priority: u64,
    ordinal: usize,
}

impl Candidate {
    fn rank(self) -> (u64, [i128; 3], usize) {
        (self.priority, self.bubble.center_in_chunks, self.ordinal)
    }
}

struct BubbleQuery {
    layout: BubbleLayout,
    seed: u64,
    bins: HashMap<[i64; 3], Vec<Candidate>>,
}

impl BubbleQuery {
    fn find_nearby(
        &mut self,
        center: [i128; 3],
        radius: i128,
        mut accepts: impl FnMut(&mut Self, Candidate, i128) -> bool,
    ) -> Option<Candidate> {
        let layout = self.layout;
        let seed = self.seed;
        let bin_axis = |axis: i128| {
            i64::try_from(axis.div_euclid(i128::from(layout.mean_diameter)))
                .expect("a bounded neighborhood of an i64 chunk fits in i64 bin coordinates")
        };
        let minimum = center.map(|axis| bin_axis(axis - radius));
        let maximum = center.map(|axis| bin_axis(axis + radius));
        for x in minimum[0]..=maximum[0] {
            for y in minimum[1]..=maximum[1] {
                for z in minimum[2]..=maximum[2] {
                    let bin = [x, y, z];
                    let count = self
                        .bins
                        .entry(bin)
                        .or_insert_with(|| layout.candidates_in_bin(bin, seed))
                        .len();
                    for index in 0..count {
                        // The predicate can query other bins; this bin is cached
                        // unchanged, with no references into the map held across it.
                        let candidate = self.bins[&bin][index];
                        let distance = distance_squared(center, candidate.bubble.center_in_chunks);
                        if distance <= radius * radius && accepts(self, candidate, distance) {
                            return Some(candidate);
                        }
                    }
                }
            }
        }
        None
    }

    fn is_uncontested(&mut self, candidate: Candidate) -> bool {
        let diameter = i128::from(self.layout.mean_diameter);
        let radius = i128::from(candidate.bubble.radius_in_chunks);
        let reach = diameter.max(radius + i128::from(self.layout.maximum_radius));
        let rank = candidate.rank();
        // Matérn type II: a lower-ranked raw candidate suppresses a conflict
        // even if that candidate is itself suppressed. No recursive queries.
        self.find_nearby(
            candidate.bubble.center_in_chunks,
            reach,
            |_, other, distance| {
                if other.rank() >= rank {
                    return false;
                }
                let sum = radius + i128::from(other.bubble.radius_in_chunks);
                distance < diameter * diameter || distance <= sum * sum
            },
        )
        .is_none()
    }

    fn has_neighbor(&mut self, candidate: Candidate) -> bool {
        // An uncontested pair within 4R witnesses both members at once. Dropping
        // isolated bubbles therefore cannot leave another bubble isolated.
        self.find_nearby(
            candidate.bubble.center_in_chunks,
            2 * i128::from(self.layout.mean_diameter),
            |query, other, distance| distance != 0 && query.is_uncontested(other),
        )
        .is_some()
    }
}

fn distance_squared(first: [i128; 3], second: [i128; 3]) -> i128 {
    // Internal callers only compare a point to candidates in nearby bins.
    first
        .into_iter()
        .zip(second)
        .map(|(a, b)| (a - b).pow(2))
        .sum()
}
