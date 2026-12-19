//! Compiled attribute types and editable, instance-independent definitions.

mod graph;
mod profile;

use std::{any::TypeId, collections::BTreeMap, sync::OnceLock};

pub use graph::{AttributeGraph, Definition, Profile, Snapshot};
pub use profile::{AttributeProfiles, load_profiles};
pub use roundo_proc_macro::Attribute;

pub trait Attribute: __private::Sealed + 'static {
    const NAME: &'static str;
}

#[doc(hidden)]
pub mod __private {
    use super::{Attribute, TypeId};
    pub use inventory;

    pub trait Sealed {}

    pub struct Registration {
        pub(super) name: &'static str,
        pub(super) id: TypeId,
    }

    impl Registration {
        pub const fn of<A: Attribute>() -> Self {
            Self {
                name: A::NAME,
                id: TypeId::of::<A>(),
            }
        }
    }

    inventory::collect!(Registration);
}

/// Only declarations linked into the binary can populate this catalogue.
pub struct Catalogue(&'static BTreeMap<&'static str, TypeId>);

impl Catalogue {
    pub fn discover() -> Result<Self, String> {
        // Every deserializer sees precisely the same closed set of linked types.
        static TYPES: OnceLock<Result<BTreeMap<&'static str, TypeId>, String>> = OnceLock::new();
        TYPES
            .get_or_init(|| {
                let mut entries = BTreeMap::new();
                for declaration in inventory::iter::<__private::Registration> {
                    if entries.insert(declaration.name, declaration.id).is_some() {
                        return Err(format!("Duplicate attribute name `{}`", declaration.name));
                    }
                }
                Ok(entries)
            })
            .as_ref()
            .map(Self)
            .map_err(Clone::clone)
    }

    pub fn names(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.0.keys().copied()
    }

    fn resolve(&self, name: &str) -> Result<&'static str, String> {
        self.0
            .get_key_value(name)
            .map(|(&key, _)| key)
            .ok_or_else(|| format!("Unknown attribute type `{name}`"))
    }
}

#[derive(Attribute)]
pub struct Strength;

#[derive(Attribute)]
pub struct Dexterity;

#[derive(Attribute)]
pub struct Constitution;

#[derive(Attribute)]
pub struct Intelligence;

#[derive(Attribute)]
pub struct Wisdom;

#[derive(Attribute)]
pub struct Charisma;

#[derive(Attribute)]
pub struct ExplosivePower;
