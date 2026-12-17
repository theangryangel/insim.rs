//! Host commands: settings LFS has no packet for, typed as `/` commands and
//! sent in an [`Mst`](insim::insim::Mst).

pub mod start;
pub mod time;

use insim::{core::track::Track, insim::Mst};
pub use start::StartOrder;

/// Clear the grid (`/clear`).
pub fn clear() -> Mst {
    Mst::new("/clear")
}

/// Change track (`/track <CODE>`).
pub fn track(track: Track) -> Mst {
    Mst::new(format!("/track {track}"))
}

/// Set qualifying duration in minutes (`/qual <mins>`, `0` disables qualifying).
pub fn qual(mins: u8) -> Mst {
    Mst::new(format!("/qual {mins}"))
}

/// Set wind strength (`/wind <0..=2>`).
pub fn wind(strength: u8) -> Mst {
    Mst::new(format!("/wind {strength}"))
}

/// Require or disable a mandatory pit stop (`/mustpit yes|no`).
pub fn must_pit(required: bool) -> Mst {
    Mst::new(if required {
        "/mustpit yes"
    } else {
        "/mustpit no"
    })
}

/// Allow or disallow mod vehicles (`/allowmods yes|no`).
pub fn allow_mods(allowed: bool) -> Mst {
    Mst::new(if allowed {
        "/allowmods yes"
    } else {
        "/allowmods no"
    })
}

/// Allow or disallow unapproved mod vehicles (`/unapproved yes|no`).
pub fn unapproved_mods(allowed: bool) -> Mst {
    Mst::new(if allowed {
        "/unapproved yes"
    } else {
        "/unapproved no"
    })
}

/// Clear all autocross layout objects (`/axclear`).
pub fn axclear() -> Mst {
    Mst::new("/axclear")
}

/// Load a server-side autocross layout (`/axload <name>`).
pub fn axload(name: &str) -> Mst {
    Mst::new(format!("/axload {name}"))
}

/// Restart the current session (`/restart`).
pub fn restart() -> Mst {
    Mst::new("/restart")
}

/// Start a qualifying session (`/qualify`).
pub fn qualify() -> Mst {
    Mst::new("/qualify")
}

/// End the current session and return to the lobby (`/end`).
pub fn end() -> Mst {
    Mst::new("/end")
}
