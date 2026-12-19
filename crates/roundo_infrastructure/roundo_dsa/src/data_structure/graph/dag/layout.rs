//! Layered drawings of DAGs. Coordinates are in column/row units, starting at
//! half a cell. The caller determines cell size and the order of the first row.

use super::Dag;
use std::collections::BTreeMap;

#[derive(Debug)]
pub struct Layout<N> {
    pub positions: BTreeMap<N, [f32; 2]>,
    pub routes: BTreeMap<(N, N), Vec<[f32; 2]>>,
    pub size: [f32; 2],
}

#[derive(Default)]
struct Slot {
    parents: Vec<usize>,
    children: Vec<usize>,
    x: f64,
    layer: usize,
}

impl<N: Copy + Ord> Dag<N> {
    /// Keep all sources (including isolates) in the supplied order. A long edge
    /// occupies a temporary slot at each skipped layer, never a domain vertex.
    pub fn layered_layout(&self, source_rank: impl Fn(N) -> usize) -> Layout<N> {
        let mut slots = Vec::new();
        let mut rows = vec![Vec::new(); self.longest_path.map_or(0, |n| n + 1)];
        let mut ids = BTreeMap::new();
        let mut routes = BTreeMap::new();
        let mut sources: Vec<_> = self.sources.iter().copied().collect();
        sources.sort_by_key(|&n| source_rank(n));
        for n in sources.into_iter().chain(
            self.nodes
                .keys()
                .copied()
                .filter(|n| !self.sources.contains(n)),
        ) {
            let layer = self.nodes[&n].depth.longest;
            ids.insert(n, slots.len());
            rows[layer].push(slots.len());
            slots.push(Slot {
                layer,
                ..Slot::default()
            });
        }
        for (&from, node) in &self.nodes {
            for &to in &node.successors {
                let start = ids[&from];
                let end = ids[&to];
                let mut route = vec![start];
                for layer in slots[start].layer + 1..slots[end].layer {
                    route.push(slots.len());
                    rows[layer].push(slots.len());
                    slots.push(Slot {
                        layer,
                        ..Slot::default()
                    });
                }
                route.push(end);
                for pair in route.windows(2) {
                    slots[pair[0]].children.push(pair[1]);
                    slots[pair[1]].parents.push(pair[0]);
                }
                routes.insert((from, to), route);
            }
        }
        for (i, &id) in rows.first().into_iter().flatten().enumerate() {
            slots[id].x = i as f64;
        }
        // Barycentric sweeps. Stable ties preserve the previous ordering, with
        // the vertex and edge keys as deterministic initial tie breakers.
        for row in rows.iter_mut().skip(1) {
            place(row, &mut slots, true);
        }
        // An upward sweep can improve merges at the expense of crossings
        // near the fixed source row. Never discard a better drawing.
        let mut best = crossings(&rows, &slots);
        if best != 0 {
            let mut positions: Vec<_> = slots.iter().map(|s| s.x).collect();
            for downward in [false, true] {
                if downward {
                    for row in rows.iter_mut().skip(1) {
                        place(row, &mut slots, true);
                    }
                } else {
                    for row in rows.iter_mut().skip(1).rev().skip(1) {
                        place(row, &mut slots, false);
                    }
                }
                let count = crossings(&rows, &slots);
                if count < best {
                    best = count;
                    for (x, slot) in positions.iter_mut().zip(&slots) {
                        *x = slot.x;
                    }
                }
                if best == 0 {
                    break;
                }
            }
            for (slot, x) in slots.iter_mut().zip(positions) {
                slot.x = x;
            }
        }
        let min = slots.iter().map(|s| s.x).fold(0., f64::min);
        let max = slots.iter().map(|s| s.x).fold(0., f64::max);
        let point = |i: usize| [(slots[i].x - min) as f32 + 0.5, slots[i].layer as f32 + 0.5];
        Layout {
            positions: ids.into_iter().map(|(key, id)| (key, point(id))).collect(),
            routes: routes
                .into_iter()
                .map(|(edge, ids)| (edge, ids.into_iter().map(point).collect()))
                .collect(),
            size: [
                if slots.is_empty() {
                    0.
                } else {
                    (max - min) as f32 + 1.
                },
                rows.len() as f32,
            ],
        }
    }
}

/// Count inversions of endpoint ranks on each pair of rows with a Fenwick
/// tree. Query a parent's edges together so shared endpoints never count.
fn crossings(rows: &[Vec<usize>], slots: &[Slot]) -> u64 {
    let mut rank = vec![0; slots.len()];
    let mut total = 0;
    for pair in rows.windows(2) {
        for (i, &id) in pair[1].iter().enumerate() {
            rank[id] = i + 1;
        }
        let mut prefix = vec![0u64; pair[1].len() + 1];
        let mut seen = 0;
        for &id in &pair[0] {
            for &child in &slots[id].children {
                let mut i = rank[child];
                let mut greater = seen;
                while i > 0 {
                    greater -= prefix[i];
                    i &= i - 1;
                }
                total += greater;
            }
            for &child in &slots[id].children {
                seen += 1;
                let mut i = rank[child];
                while i < prefix.len() {
                    prefix[i] += 1;
                    i += i & i.wrapping_neg();
                }
            }
        }
    }
    total
}

fn place(row: &mut [usize], slots: &mut [Slot], downward: bool) {
    for &id in row.iter() {
        let adjacent = if downward {
            &slots[id].parents
        } else {
            &slots[id].children
        };
        if !adjacent.is_empty() {
            slots[id].x =
                adjacent.iter().map(|&other| slots[other].x).sum::<f64>() / adjacent.len() as f64;
        }
    }
    row.sort_by(|&a, &b| slots[a].x.total_cmp(&slots[b].x));
    // Project the desired coordinates onto x[i+1] >= x[i]+1. Pooling violating
    // blocks of (x[i]-i) keeps siblings centered instead of pushing them right.
    let mut blocks: Vec<(f64, usize)> = Vec::new();
    for (index, &id) in row.iter().enumerate() {
        let mut sum = slots[id].x - index as f64;
        let mut count = 1;
        while let Some(&(total, len)) = blocks.last() {
            if total / len as f64 <= sum / count as f64 {
                break;
            }
            blocks.pop();
            sum += total;
            count += len;
        }
        blocks.push((sum, count));
    }
    let mut index = 0;
    for (sum, count) in blocks {
        for _ in 0..count {
            slots[row[index]].x = sum / count as f64 + index as f64;
            index += 1;
        }
    }
}
