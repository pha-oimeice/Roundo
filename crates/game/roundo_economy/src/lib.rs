//! Compile-time currencies with process-lifetime quality configured at startup.
//!
//! Declare currencies in Rust with `#[derive(Currency)]`, register the types with
//! [`CurrencyLoader`], then load `currency.toml` once. The table key defaults to
//! the exact struct name, including case. Use `#[currency(id = "...")]` only
//! when an explicit configuration key is needed. For a `Gold` struct:
//!
//! ```toml
//! [Gold]
//! quality = 1
//! ```
//!
//! Pass `config/<group>/currency.toml` to the loader. Optional defaults live
//! in `config/<group>/default_config/currency.toml` and use the same TOML format.
//! `quality` must be a positive TOML integer (1 through `i64::MAX`). The active
//! file wins; missing values are copied from the defaults into the active file.
//! A quality absent from both files causes a panic. TOML cannot introduce
//! currency types. Bevy reflection is used for decoding only; the published
//! snapshot contains just the validated qualities keyed by Rust type.

use bevy_reflect::{FromReflect, Reflect, TypeRegistry, serde::TypedReflectDeserializer};
use roundo_user_config::ConfigTable;
use serde::de::DeserializeSeed;
use std::{
    any::TypeId,
    collections::{BTreeMap, HashMap, btree_map::Entry},
    marker::PhantomData,
    num::NonZeroU64,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
};
use thiserror::Error;

pub use roundo_proc_macro::Currency;

#[doc(hidden)]
pub mod __private {
    pub use bevy_reflect::TypePath;

    pub trait Sealed: TypePath {}
}

/// A concrete currency type declared by `#[derive(Currency)]`.
/// The type identifies the currency, not a balance or a configured value.
pub trait Currency: __private::Sealed {
    const ID: &'static str;
}

#[derive(Reflect)]
#[reflect(no_auto_register)]
struct CurrencyConfig<C: Currency> {
    #[reflect(default)]
    quality: Option<NonZeroU64>,
    #[reflect(ignore)]
    _currency: PhantomData<fn() -> C>,
}

type QualityDecoder = fn(&TypeRegistry, toml::Table) -> Result<Option<NonZeroU64>, toml::de::Error>;

struct Registration {
    currency: TypeId,
    decode: QualityDecoder,
}

impl Registration {
    fn read_quality(
        &self,
        reflection: &TypeRegistry,
        path: &Path,
        id: &'static str,
        value: Option<&toml::Value>,
    ) -> Result<Option<NonZeroU64>, CurrencyError> {
        let Some(value) = value else { return Ok(None) };
        let table = value
            .as_table()
            .ok_or_else(|| CurrencyError::ExpectedTable {
                path: path.to_owned(),
                id,
            })?;
        (self.decode)(reflection, table.clone()).map_err(|source| CurrencyError::InvalidTable {
            path: path.to_owned(),
            id,
            source,
        })
    }
}

static INITIALIZATION: Mutex<()> = Mutex::new(());
static QUALITIES: OnceLock<HashMap<TypeId, NonZeroU64>> = OnceLock::new();

/// Startup-only registry of compiled-in currency types. No configuration or
/// values are published while it is being assembled.
#[derive(Default)]
pub struct CurrencyLoader {
    currencies: BTreeMap<&'static str, Registration>,
    reflection: TypeRegistry,
}

impl CurrencyLoader {
    /// Registers a compiled type. Reusing a configuration key is an error,
    /// including when registering the very same type again.
    pub fn register<C: Currency>(&mut self) -> Result<(), CurrencyError> {
        let Entry::Vacant(entry) = self.currencies.entry(C::ID) else {
            return Err(CurrencyError::DuplicateId(C::ID));
        };
        self.reflection.register::<CurrencyConfig<C>>();
        entry.insert(Registration {
            currency: TypeId::of::<C>(),
            decode: decode::<C>,
        });
        Ok(())
    }

    /// Reads `currency.toml` at `path` and defaults from its group's `default_config`.
    /// Both files are validated. Missing qualities are filled into the active
    /// file before publication; the defaults file is never written. After
    /// success, further loads are rejected. Invalid values are not replaced.
    ///
    /// # Panics
    ///
    /// A registered currency has neither a configured quality nor a default.
    /// The panic reports the path and currency, without saving or publishing.
    pub fn load(self, path: impl AsRef<Path>) -> Result<(), CurrencyError> {
        match self.initialize(path.as_ref()) {
            Err(error @ CurrencyError::MissingQuality { .. }) => panic!("{error}"),
            result => result,
        }
    }

    fn initialize(self, path: &Path) -> Result<(), CurrencyError> {
        let _initialization = INITIALIZATION
            .lock()
            .map_err(|_| CurrencyError::InitializationUnavailable)?;
        if QUALITIES.get().is_some() {
            return Err(CurrencyError::AlreadyInitialized);
        }
        let mut document = ConfigTable::open_optional(path).map_err(CurrencyError::Document)?;
        let (defaults_path, defaults) =
            document.read_defaults().map_err(CurrencyError::Document)?;
        for (source, values) in [
            (path, &document.values),
            (defaults_path.as_path(), &defaults),
        ] {
            if let Some(id) = values
                .keys()
                .find(|id| !self.currencies.contains_key(id.as_str()))
            {
                return Err(CurrencyError::UnknownId {
                    path: source.to_owned(),
                    id: id.clone(),
                });
            }
        }

        let mut qualities = HashMap::with_capacity(self.currencies.len());
        let mut filled = false;
        for (id, registration) in self.currencies {
            let configured =
                registration.read_quality(&self.reflection, path, id, document.values.get(id))?;
            let default = registration.read_quality(
                &self.reflection,
                &defaults_path,
                id,
                defaults.get(id),
            )?;
            let quality = if let Some(configured) = configured {
                configured
            } else {
                let Some(default) = default else {
                    return Err(CurrencyError::MissingQuality {
                        path: path.to_owned(),
                        defaults: defaults_path,
                        id,
                    });
                };
                let table = document
                    .values
                    .entry(id)
                    .or_insert_with(|| toml::Value::Table(toml::Table::new()))
                    .as_table_mut()
                    .expect("validated currency table");
                let value = i64::try_from(default.get()).expect("quality came from a TOML integer");
                table.insert("quality".into(), toml::Value::Integer(value));
                filled = true;
                default
            };
            qualities.insert(registration.currency, quality);
        }
        if filled {
            document.save().map_err(CurrencyError::Document)?;
        }
        QUALITIES
            .set(qualities)
            .map_err(|_| CurrencyError::AlreadyInitialized)
    }
}

fn decode<C: Currency>(
    reflection: &TypeRegistry,
    table: toml::Table,
) -> Result<Option<NonZeroU64>, toml::de::Error> {
    let config =
        TypedReflectDeserializer::of::<CurrencyConfig<C>>(reflection).deserialize(table)?;
    CurrencyConfig::<C>::from_reflect(config.as_ref())
        .map(|config| config.quality)
        .ok_or_else(|| {
            serde::de::Error::custom("cannot materialize reflected currency configuration")
        })
}

/// Reads the configured quality by exact Rust type, without reflection.
/// It fails before a successful load or if that load did not register `C`.
pub fn quality<C: Currency>() -> Result<NonZeroU64, CurrencyError> {
    QUALITIES
        .get()
        .ok_or(CurrencyError::NotInitialized)?
        .get(&TypeId::of::<C>())
        .copied()
        .ok_or(CurrencyError::NotRegistered(C::ID))
}

#[derive(Debug, Error)]
pub enum CurrencyError {
    #[error("currency configuration is already initialized")]
    AlreadyInitialized,
    #[error("currency configuration has not been initialized")]
    NotInitialized,
    #[error("currency initialization lock is poisoned")]
    InitializationUnavailable,
    #[error("currency ID `{0}` is already registered")]
    DuplicateId(&'static str),
    #[error("currency type with ID `{0}` was not registered at initialization")]
    NotRegistered(&'static str),
    #[error("{0}")]
    Document(String),
    #[error("{}: unknown currency ID `{id}`", path.display())]
    UnknownId { path: PathBuf, id: String },
    #[error("{}: currency `{id}` must be configured as a table", path.display())]
    ExpectedTable { path: PathBuf, id: &'static str },
    #[error("{}: invalid configuration for currency `{id}`: {source}", path.display())]
    InvalidTable {
        path: PathBuf,
        id: &'static str,
        source: toml::de::Error,
    },
    #[error("currency `{id}` is missing `quality` in {} and {}", path.display(), defaults.display())]
    MissingQuality {
        path: PathBuf,
        defaults: PathBuf,
        id: &'static str,
    },
}
