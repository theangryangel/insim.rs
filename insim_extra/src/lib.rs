//! Standalone/Reusable Insim components.

// Lets `#[derive(ChatCommand)]`, which names `::insim_extra`, work in this crate.
#[cfg(feature = "chat")]
extern crate self as insim_extra;

#[cfg(feature = "chat")]
pub mod chat;
#[cfg(feature = "commands")]
pub mod commands;
#[cfg(feature = "director")]
pub mod director;
#[cfg(feature = "kitcar")]
pub mod kitcar;
#[cfg(feature = "timers")]
pub mod timers;
#[cfg(feature = "ui")]
#[allow(missing_docs)]
pub mod ui;
#[cfg(feature = "world")]
pub mod world;
