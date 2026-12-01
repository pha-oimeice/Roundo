//! World-local Player presence and scene membership.
mod server;
pub use roundo_contracts::{PlayerId, SceneId};
pub use server::{PlayerScene, PresenceAdmin, ServerPlayer, ServerPlayerSnapshot};
