//! [`DirectorConfig`]: how the server is set up for a race.

use std::{fmt, time::Duration};

use insim::{
    core::{object::ObjectInfo, track::Track, vehicle::Vehicle},
    insim::RaceLaps,
};

use crate::commands::{StartOrder, time::TimeOfDay};

/// The layout a [`DirectorConfig`] loads.
#[derive(Debug, Clone)]
pub enum Layout {
    /// A layout saved on the server, loaded with `/axload`.
    Axload(String),
    /// Objects sent over InSim, such as from a `.lyt` file.
    Objects(Vec<ObjectInfo>),
}

/// Performance handicap for a vehicle: added mass (`h_mass`) and intake
/// restriction (`h_tres`).
///
/// Values are clamped to LFS's limits when sent: `mass` to `0..=200` kg and
/// `intake_restriction` to `0..=50`%.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Handicap {
    /// Added mass in kg (`0..=200`).
    pub mass: u8,
    /// Intake restriction percentage (`0..=50`).
    pub intake_restriction: u8,
}

impl Handicap {
    /// No handicap: 0 kg added mass and 0% intake restriction.
    pub const NONE: Self = Self {
        mass: 0,
        intake_restriction: 0,
    };

    /// Maximum added mass LFS accepts, in kg.
    pub const MAX_MASS: u8 = 200;

    /// Maximum intake restriction LFS accepts, in percent.
    pub const MAX_INTAKE_RESTRICTION: u8 = 50;

    /// A handicap with added `mass` (kg) and `intake_restriction` (%).
    pub const fn new(mass: u8, intake_restriction: u8) -> Self {
        Self {
            mass,
            intake_restriction,
        }
    }

    /// Added mass only, in kg.
    pub const fn mass(mass: u8) -> Self {
        Self {
            mass,
            intake_restriction: 0,
        }
    }

    /// Intake restriction only, in percent.
    pub const fn intake_restriction(intake_restriction: u8) -> Self {
        Self {
            mass: 0,
            intake_restriction,
        }
    }

    /// Whether both mass and intake restriction are zero.
    pub const fn is_none(&self) -> bool {
        self.mass == 0 && self.intake_restriction == 0
    }

    /// Added mass clamped to [`Self::MAX_MASS`].
    pub(super) const fn clamped_mass(&self) -> u8 {
        if self.mass > Self::MAX_MASS {
            Self::MAX_MASS
        } else {
            self.mass
        }
    }

    /// Intake restriction clamped to [`Self::MAX_INTAKE_RESTRICTION`].
    pub(super) const fn clamped_intake_restriction(&self) -> u8 {
        if self.intake_restriction > Self::MAX_INTAKE_RESTRICTION {
            Self::MAX_INTAKE_RESTRICTION
        } else {
            self.intake_restriction
        }
    }
}

/// A vehicle allowed in a [`DirectorConfig`], with an optional [`Handicap`].
///
/// Standard vehicles are handicapped via `Hcp` during lobby setup; mod vehicles
/// are handicapped per player via `Plh` as they join the track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AllowedVehicle {
    /// The allowed vehicle.
    pub vehicle: Vehicle,
    /// Performance handicap applied to this vehicle.
    pub handicap: Handicap,
}

impl AllowedVehicle {
    /// Allow `vehicle` with no handicap.
    pub const fn new(vehicle: Vehicle) -> Self {
        Self {
            vehicle,
            handicap: Handicap::NONE,
        }
    }

    /// Set both mass and intake restriction handicaps.
    pub const fn handicap(mut self, handicap: Handicap) -> Self {
        self.handicap = handicap;
        self
    }

    /// Add `mass` kg of ballast (clamped to `0..=200` when sent).
    pub const fn mass(mut self, mass: u8) -> Self {
        self.handicap.mass = mass;
        self
    }

    /// Set intake restriction percentage (clamped to `0..=50` when sent).
    pub const fn intake_restriction(mut self, intake_restriction: u8) -> Self {
        self.handicap.intake_restriction = intake_restriction;
        self
    }
}

impl From<Vehicle> for AllowedVehicle {
    fn from(vehicle: Vehicle) -> Self {
        Self::new(vehicle)
    }
}

impl fmt::Display for AllowedVehicle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.vehicle.fmt(f)
    }
}

/// How the server is set up for a race.
#[derive(Debug, Clone)]
pub struct DirectorConfig {
    /// The track. Only changed if not already loaded.
    pub track: Track,
    /// The layout, or `None` to clear it.
    pub layout: Option<Layout>,
    /// Race length.
    pub laps: RaceLaps,
    /// Optional practice session duration before qualifying or the race.
    pub practice: Option<Duration>,
    /// Qualifying duration in minutes (`0` disables qualifying). Always sent
    /// as `/qual`, as LFS keeps it across track changes.
    pub qual_mins: u8,
    /// Number of race rounds to run before ending to the lobby. `None` stays
    /// on this config indefinitely (restarting after each race when `auto_end`
    /// is set).
    pub rounds: Option<u32>,
    /// Optional post-finish grace period before restarting or ending the race
    /// automatically.
    pub auto_end_grace: Option<Duration>,
    /// Optional shortened grace period once every live entrant has finished.
    pub auto_end_settle: Option<Duration>,
    /// Wind strength (0 for none).
    pub wind: u8,
    /// The grid order. Always sent, as LFS keeps it across track changes.
    pub start: StartOrder,
    /// Whether drivers must make a pit stop (`/mustpit`). Ignored where there's
    /// no room for one: untimed, practice, or a single lap. See
    /// [`pit_stop_required`](Self::pit_stop_required). Always sent, as LFS
    /// keeps it across track changes.
    pub must_pit: bool,
    /// Vehicles allowed for everyone, with optional handicaps; empty allows
    /// them all (mods included) with no handicaps. Mods follow the list: listed
    /// mods only, or none (`/allowmods no`) if it names only standard cars.
    /// Always sent (including `Hcp`), as LFS keeps the last restrictions and
    /// car handicaps across track changes. Mod handicaps are applied via `Plh`
    /// when a player joins the track.
    pub vehicles: Vec<AllowedVehicle>,
    /// Time of day to apply during setup, or `None` to leave the server's
    /// clock alone.
    pub time: Option<TimeOfDay>,
}

impl DirectorConfig {
    /// An untimed session on `track`: no wind, no layout, every car allowed,
    /// the grid in finishing order, no pit stop required, and the time of day
    /// untouched.
    pub fn untimed(track: Track) -> Self {
        Self {
            track,
            layout: None,
            laps: RaceLaps::Untimed,
            practice: None,
            qual_mins: 0,
            rounds: None,
            auto_end_grace: None,
            auto_end_settle: None,
            wind: 0,
            start: StartOrder::default(),
            must_pit: false,
            vehicles: Vec::new(),
            time: None,
        }
    }

    /// Whether transitioning from `self` to `other` can happen in-session via
    /// `/restart` without returning to the lobby.
    ///
    /// Track, layout, and vehicle rules must match; `Layout::Objects` always
    /// returns to the lobby so `/axclear` and `Axm` can run cleanly.
    pub(super) fn can_restart_in_place(&self, other: &Self) -> bool {
        self.track == other.track
            && self.vehicles == other.vehicles
            && match (&self.layout, &other.layout) {
                (None, None) => true,
                (Some(Layout::Axload(a)), Some(Layout::Axload(b))) => a.eq_ignore_ascii_case(b),
                _ => false,
            }
    }

    /// Set the time of day, or `None` to leave the server's clock alone.
    pub fn time(mut self, time: impl Into<Option<TimeOfDay>>) -> Self {
        self.time = time.into();
        self
    }

    /// Load this layout, or clear it with `None`.
    pub fn layout(mut self, layout: impl Into<Option<Layout>>) -> Self {
        self.layout = layout.into();
        self
    }

    /// Allow only these vehicles, for everyone. Empty allows all with no
    /// handicaps. Accepts plain [`Vehicle`]s or [`AllowedVehicle`]s with
    /// handicaps.
    pub fn vehicles(
        mut self,
        vehicles: impl IntoIterator<Item = impl Into<AllowedVehicle>>,
    ) -> Self {
        self.vehicles = vehicles.into_iter().map(Into::into).collect();
        self
    }

    /// Add one allowed vehicle (optionally handicapped) to [`vehicles`](Self::vehicles).
    pub fn vehicle(mut self, vehicle: impl Into<AllowedVehicle>) -> Self {
        self.vehicles.push(vehicle.into());
        self
    }

    /// Whether `vehicle` is allowed by this config (always `true` when
    /// [`vehicles`](Self::vehicles) is empty).
    pub fn allows_vehicle(&self, vehicle: Vehicle) -> bool {
        self.vehicles.is_empty() || self.vehicles.iter().any(|entry| entry.vehicle == vehicle)
    }

    /// The handicap configured for `vehicle`, if any.
    pub(super) fn handicap_for(&self, vehicle: Vehicle) -> Option<Handicap> {
        self.vehicles
            .iter()
            .rev()
            .find(|entry| entry.vehicle == vehicle)
            .map(|entry| entry.handicap)
            .filter(|handicap| !handicap.is_none())
    }

    /// The grid order.
    pub fn start(mut self, start: StartOrder) -> Self {
        self.start = start;
        self
    }

    /// Wind strength (0 for none).
    pub fn wind(mut self, wind: u8) -> Self {
        self.wind = wind;
        self
    }

    /// Require a pit stop, or not.
    pub fn must_pit(mut self, must_pit: bool) -> Self {
        self.must_pit = must_pit;
        self
    }

    /// Whether a pit stop is actually required: only if asked for, and only in
    /// a race of two or more laps, or one timed in hours.
    pub fn pit_stop_required(&self) -> bool {
        self.must_pit
            && match self.laps {
                RaceLaps::Laps(laps) => laps > 1,
                RaceLaps::Hours(_) => true,
                // Untimed, practice, and anything newer: no race to pit in.
                _ => false,
            }
    }

    /// Race length.
    pub fn laps(mut self, laps: RaceLaps) -> Self {
        self.laps = laps;
        self
    }

    /// Optional practice duration before qualifying or the race. A zero
    /// duration disables practice.
    pub fn practice(mut self, duration: Duration) -> Self {
        self.practice = (!duration.is_zero()).then_some(duration);
        self
    }

    /// Qualifying duration in minutes (`0` disables qualifying).
    pub fn qual_mins(mut self, mins: u8) -> Self {
        self.qual_mins = mins;
        self
    }

    /// Number of race rounds to run on this config. When `auto_end` is enabled,
    /// non-final rounds `/restart` into the next race and the final round sends
    /// `/end`.
    pub fn rounds(mut self, rounds: u32) -> Self {
        self.rounds = (rounds > 0).then_some(rounds);
        self
    }

    /// Automatically end finished races after `grace` from the first finisher.
    /// If `settle` is `Some` and all live entrants finish with more than
    /// `settle` remaining, the countdown is shortened to `settle`.
    pub fn auto_end(mut self, grace: Duration, settle: Option<Duration>) -> Self {
        self.auto_end_grace = Some(grace);
        self.auto_end_settle = settle;
        self
    }
}
