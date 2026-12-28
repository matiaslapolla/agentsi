//! The AgentSI core: the daemon of one user on one machine.
//! Spec: `docs/specs/agentsi-desktop-protocol.md`.

pub mod activity;
pub mod backup;
pub mod blocking;
pub mod clock;
pub mod converse;
pub mod desk;
pub mod desk_data;
pub mod dictate;
pub mod elevenlabs;
pub mod hook;
pub mod methods;
pub mod providers;
pub mod server;
pub mod session;
pub mod settings;
pub mod shell_path;
pub mod speech;
pub mod state;
pub mod terminal;
pub mod threads;
pub mod triggers;
pub mod voice_config;
