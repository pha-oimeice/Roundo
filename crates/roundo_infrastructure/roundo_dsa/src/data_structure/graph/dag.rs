//! Deterministic analysis of a simple DAG. Vertices are supplied independently
//! of edges so that isolated vertices survive. Distances count edges.

use rustworkx_core::{petgraph::graph::UnGraph, planar::is_planar};
use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

pub mod layout;

#[derive(Debug, PartialEq, Eq)]
pub enum DagError<N> {
    DuplicateNode(N),
    UnknownNode(N),
    DuplicateEdge(N, N),
    /// A closed walk in edge direction, including the repeated endpoint.
    Cycle(Vec<N>),
}

#[derive(Debug, Default)]
pub struct Distances {
    pub shortest: usize,
    pub longest: usize,
}

#[derive(Debug)]
pub struct Node<N> {
    pub predecessors: BTreeSet<N>,
    pub successors: BTreeSet<N>,
    /// Strict transitive closures, not path counts.
    pub ancestors: BTreeSet<N>,
    pub descendants: BTreeSet<N>,
    /// Endpoints of paths to/from this node, including zero-length paths.
    pub sources: BTreeSet<N>,
    pub sinks: BTreeSet<N>,
    pub depth: Distances,
    pub height: Distances,
}

impl<N> Default for Node<N> {
    fn default() -> Self {
        Self {
            predecessors: BTreeSet::new(),
            successors: BTreeSet::new(),
            ancestors: BTreeSet::new(),
            descendants: BTreeSet::new(),
            sources: BTreeSet::new(),
            sinks: BTreeSet::new(),
            depth: Distances::default(),
            height: Distances::default(),
        }
    }
}

/// One snapshot. Rebuild from the edited edge set rather than mutating cached closures.
#[derive(Debug)]
pub struct Dag<N> {
    pub nodes: BTreeMap<N, Node<N>>,
    pub edge_count: usize,
    pub sources: BTreeSet<N>,
    pub sinks: BTreeSet<N>,
    pub topological_order: Vec<N>,
    pub weak_component_count: usize,
    pub longest_path: Option<usize>,
    pub isolated_count: usize,
    pub branch_count: usize,
    pub merge_count: usize,
}

impl<N: Ord + Copy> Dag<N> {
    /// Tests the underlying undirected graph, independently of any particular drawing.
    /// A simple DAG cannot have loops, parallel or oppositely directed edges.
    pub fn is_planar(&self) -> bool {
        let mut graph = UnGraph::<(), (), usize>::with_capacity(self.nodes.len(), self.edge_count);
        let ids: BTreeMap<_, _> = self
            .nodes
            .keys()
            .map(|&id| (id, graph.add_node(())))
            .collect();
        for (id, node) in &self.nodes {
            for next in &node.successors {
                graph.add_edge(ids[id], ids[next], ());
            }
        }
        is_planar(&graph)
    }

    pub fn analyze(
        vertices: impl IntoIterator<Item = N>,
        edges: impl IntoIterator<Item = (N, N)>,
    ) -> Result<Self, DagError<N>> {
        let mut nodes = BTreeMap::new();
        for id in vertices {
            let Entry::Vacant(slot) = nodes.entry(id) else {
                return Err(DagError::DuplicateNode(id));
            };
            slot.insert(Node::default());
        }
        let mut edge_count = 0;
        for (from, to) in edges {
            let parent = nodes.get_mut(&from).ok_or(DagError::UnknownNode(from))?;
            if !parent.successors.insert(to) {
                return Err(DagError::DuplicateEdge(from, to));
            }
            nodes
                .get_mut(&to)
                .ok_or(DagError::UnknownNode(to))?
                .predecessors
                .insert(from);
            edge_count += 1;
        }
        let mut sources = BTreeSet::new();
        let mut sinks = BTreeSet::new();
        let mut pending = BTreeMap::new();
        for (&id, node) in &nodes {
            if node.predecessors.is_empty() {
                sources.insert(id);
            } else {
                pending.insert(id, node.predecessors.len());
            }
            if node.successors.is_empty() {
                sinks.insert(id);
            }
        }
        let mut ready = sources.clone();
        let mut order = Vec::with_capacity(nodes.len());
        while let Some(id) = ready.pop_first() {
            order.push(id);
            for &next in &nodes[&id].successors {
                let count = pending.get_mut(&next).expect("unprocessed successor");
                *count -= 1;
                if *count == 0 {
                    pending.remove(&next);
                    ready.insert(next);
                }
            }
        }
        if let Some((&first, _)) = pending.first_key_value() {
            // Every remaining node has a remaining predecessor. Following these
            // backwards excludes tails that were blocked by, but not in, a cycle.
            let mut path = Vec::new();
            let mut seen = BTreeMap::new();
            let mut id = first;
            loop {
                if let Some(start) = seen.insert(id, path.len()) {
                    path.push(id);
                    path.drain(..start);
                    path.reverse();
                    return Err(DagError::Cycle(path));
                }
                path.push(id);
                id = *nodes[&id]
                    .predecessors
                    .iter()
                    .find(|&p| pending.contains_key(p))
                    .expect("remaining predecessor");
            }
        }
        for &id in &order {
            let (ancestors, depth) = extend(&nodes[&id].predecessors, |p| {
                let node = &nodes[p];
                (&node.ancestors, &node.depth)
            });
            let node = nodes.get_mut(&id).expect("ordered node");
            if node.predecessors.is_empty() {
                node.sources.insert(id);
            } else {
                node.sources.extend(ancestors.intersection(&sources));
            }
            node.ancestors = ancestors;
            node.depth = depth;
        }
        for &id in order.iter().rev() {
            let (descendants, height) = extend(&nodes[&id].successors, |p| {
                let node = &nodes[p];
                (&node.descendants, &node.height)
            });
            let node = nodes.get_mut(&id).expect("ordered node");
            if node.successors.is_empty() {
                node.sinks.insert(id);
            } else {
                node.sinks.extend(descendants.intersection(&sinks));
            }
            node.descendants = descendants;
            node.height = height;
        }
        let mut weak_component_count = 0;
        let mut unseen: BTreeSet<_> = nodes.keys().copied().collect();
        while let Some(start) = unseen.pop_first() {
            weak_component_count += 1;
            let mut stack = vec![start];
            while let Some(id) = stack.pop() {
                let node = &nodes[&id];
                for &next in node.predecessors.iter().chain(&node.successors) {
                    if unseen.remove(&next) {
                        stack.push(next);
                    }
                }
            }
        }
        Ok(Self {
            longest_path: nodes.values().map(|node| node.depth.longest).max(),
            isolated_count: sources.intersection(&sinks).count(),
            branch_count: nodes
                .values()
                .filter(|node| node.successors.len() > 1)
                .count(),
            merge_count: nodes
                .values()
                .filter(|node| node.predecessors.len() > 1)
                .count(),
            nodes,
            edge_count,
            sources,
            sinks,
            topological_order: order,
            weak_component_count,
        })
    }
}

fn extend<'a, N: Copy + Ord + 'a>(
    adjacent: &BTreeSet<N>,
    prior: impl Fn(&N) -> (&'a BTreeSet<N>, &'a Distances),
) -> (BTreeSet<N>, Distances) {
    let mut closure = adjacent.clone();
    let mut distance = Distances::default();
    for id in adjacent {
        let (reachable, other) = prior(id);
        closure.extend(reachable);
        let short = other.shortest + 1;
        if distance.shortest == 0 || short < distance.shortest {
            distance.shortest = short;
        }
        distance.longest = distance.longest.max(other.longest + 1);
    }
    (closure, distance)
}
