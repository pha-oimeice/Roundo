use crate::{Attribute, Catalogue};
use roundo_dsa::data_structure::graph::dag::{Dag, DagError};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, ops::Deref, sync::Arc};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Definition {
    pub maximum: u64,
    #[serde(default)]
    pub default: u64,
    #[serde(default)]
    pub prerequisites: Vec<String>,
}

impl Definition {
    fn validate_points(name: &str, maximum: u64, default: u64) -> Result<(), String> {
        if maximum > i64::MAX as u64 || default > i64::MAX as u64 {
            return Err(format!("`{name}`: points exceed TOML integer range"));
        }
        Ok(())
    }
}

/// Only authored data is persisted. Edges are stored once, at the dependent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub attributes: BTreeMap<String, Definition>,
    pub source_order: Vec<String>,
}

impl Profile {
    /// Missing data for a compiled type is not a topology edge or a parse failure.
    pub fn fallback<A: Attribute>(&self) -> u64 {
        self.attributes
            .get(A::NAME)
            .map(|node| node.default)
            .unwrap_or_default()
    }

    fn link(&mut self, name: &str, prerequisite: &str) -> Result<(), String> {
        let node = self
            .attributes
            .get_mut(name)
            .ok_or_else(|| format!("Missing attribute `{name}`"))?;
        node.prerequisites.push(prerequisite.to_owned());
        self.source_order.retain(|p| p != name);
        Ok(())
    }

    fn unlink(&mut self, name: &str, prerequisite: &str) -> Result<(), String> {
        let node = self
            .attributes
            .get_mut(name)
            .ok_or_else(|| format!("Missing attribute `{name}`"))?;
        let index = node
            .prerequisites
            .iter()
            .position(|p| p == prerequisite)
            .ok_or_else(|| format!("Missing prerequisite `{prerequisite}` for `{name}`"))?;
        node.prerequisites.remove(index);
        if node.prerequisites.is_empty() {
            self.source_order.push(name.to_owned());
        }
        Ok(())
    }

    fn analyze(&self, catalogue: &Catalogue) -> Result<Dag<&'static str>, String> {
        let mut vertices = Vec::with_capacity(self.attributes.len());
        let mut edges = Vec::new();
        for (name, definition) in &self.attributes {
            let id = catalogue.resolve(name)?;
            vertices.push(id);
            Definition::validate_points(name, definition.maximum, definition.default)?;
            for dependency in &definition.prerequisites {
                edges.push((catalogue.resolve(dependency)?, id));
            }
        }
        let dag = Dag::analyze(vertices, edges).map_err(|error| match error {
            DagError::UnknownNode(name) => format!("Missing definition for prerequisite `{name}`"),
            DagError::DuplicateNode(name) => format!("Duplicate attribute `{name}`"),
            DagError::DuplicateEdge(from, to) => {
                format!("Duplicate prerequisite `{from}` for `{to}`")
            }
            DagError::Cycle(path) => format!("Attribute cycle: {}", path.join(" → ")),
        })?;
        let mut remaining = dag.sources.clone();
        for name in &self.source_order {
            if !remaining.remove(catalogue.resolve(name)?) {
                return Err(format!(
                    "Duplicate or non-source attribute `{name}` in source order"
                ));
            }
        }
        if !remaining.is_empty() {
            return Err(format!("Missing sources in source order: {remaining:?}"));
        }
        Ok(dag)
    }
}

/// A validated editing snapshot. A rejected edit leaves both the document and
/// the analysis of the last accepted topology unchanged.
#[derive(Clone, Deserialize)]
#[serde(try_from = "Profile")]
pub struct AttributeGraph(Snapshot);

impl TryFrom<Profile> for AttributeGraph {
    type Error = String;

    fn try_from(profile: Profile) -> Result<Self, Self::Error> {
        Self::compile(profile, &Catalogue::discover()?)
    }
}

impl Serialize for AttributeGraph {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.profile.serialize(serializer)
    }
}

impl PartialEq for AttributeGraph {
    fn eq(&self, other: &Self) -> bool {
        self.profile == other.profile
    }
}

/// Read-only projection. Only a successful structural edit may replace the analysis.
#[derive(Clone)]
pub struct Snapshot {
    pub profile: Profile,
    pub analysis: Arc<Dag<&'static str>>,
}

impl Deref for AttributeGraph {
    type Target = Snapshot;

    fn deref(&self) -> &Snapshot {
        &self.0
    }
}

impl AttributeGraph {
    pub fn compile(profile: Profile, catalogue: &Catalogue) -> Result<Self, String> {
        let analysis = profile.analyze(catalogue)?;
        Ok(Self(Snapshot {
            profile,
            analysis: Arc::new(analysis),
        }))
    }

    /// Newly introduced sources go last. Editing parameters alone preserves the analysis.
    pub fn set_points(
        &mut self,
        catalogue: &Catalogue,
        name: &str,
        maximum: u64,
        default: u64,
    ) -> Result<(), String> {
        catalogue.resolve(name)?;
        Definition::validate_points(name, maximum, default)?;
        if let Some(node) = self.0.profile.attributes.get_mut(name) {
            node.maximum = maximum;
            node.default = default;
            return Ok(());
        }
        let mut next = self.profile.clone();
        next.attributes.insert(
            name.to_owned(),
            Definition {
                maximum,
                default,
                prerequisites: Vec::new(),
            },
        );
        next.source_order.push(name.to_owned());
        *self = Self::compile(next, catalogue)?;
        Ok(())
    }

    pub fn add_prerequisite(
        &mut self,
        catalogue: &Catalogue,
        name: &str,
        prerequisite: &str,
    ) -> Result<(), String> {
        let mut next = self.profile.clone();
        next.link(name, prerequisite)?;
        *self = Self::compile(next, catalogue)?;
        Ok(())
    }

    pub fn remove_prerequisite(
        &mut self,
        catalogue: &Catalogue,
        name: &str,
        prerequisite: &str,
    ) -> Result<(), String> {
        let mut next = self.profile.clone();
        next.unlink(name, prerequisite)?;
        *self = Self::compile(next, catalogue)?;
        Ok(())
    }

    /// Validate the final direction before publishing either source-order change.
    pub fn reverse_prerequisite(
        &mut self,
        catalogue: &Catalogue,
        name: &str,
        prerequisite: &str,
    ) -> Result<(), String> {
        let mut next = self.profile.clone();
        next.unlink(name, prerequisite)?;
        next.link(prerequisite, name)?;
        *self = Self::compile(next, catalogue)?;
        Ok(())
    }

    /// Insert into the requested slot without reordering the other sources.
    pub fn move_source(&mut self, name: &str, to: usize) -> Result<(), String> {
        let order = &mut self.0.profile.source_order;
        let from = order
            .iter()
            .position(|s| s == name)
            .ok_or_else(|| format!("Not a source: `{name}`"))?;
        if to >= order.len() {
            return Err("Source position out of range".into());
        }
        let source = order.remove(from);
        order.insert(to, source);
        Ok(())
    }
}
