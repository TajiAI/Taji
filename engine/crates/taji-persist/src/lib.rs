//! `taji-persist` — where Taji's state lives: the state directory
//! the settings, wire token, vault and halt plane sit under (the store and the
//! home are each their own directory), whether this launch keeps any (`TAJI_STATELESS`), and
//! [`write_atomic`] (and [`write_owner_only`]), the one durable write every state file goes through, and
//! [`private_dir`], how each root is made.

mod config;
mod write;

pub use config::{own_state_dir, state_dir, stateless};
pub use write::{private_dir, write_atomic, write_owner_only};
