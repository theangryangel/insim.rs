//! [`Combo`]: how the server is set up for a race.

use std::{
    any::{Any, TypeId},
    collections::HashMap,
    fmt,
    sync::Arc,
    time::Duration,
};

use insim::{
    core::{object::ObjectInfo, track::Track, vehicle::Vehicle},
    insim::RaceLaps,
};

use crate::commands::time::TimeOfDay;

/// A type-keyed map of arbitrary metadata attached to a [`Combo`], modelled on
/// `http::Extensions` and backed by `Arc` so [`Combo`] stays `Clone` and
/// generic-free.
///
/// Independent services can each attach and read their own types without
/// colliding.
#[derive(Clone, Default)]
pub struct Extensions {
    map: HashMap<TypeId, Arc<dyn Any + Send + Sync>>,
}

impl Extensions {
    /// An empty extensions map.
    pub fn new() -> Self {
        Self::default()
    }

    /// Insert a value, returning the previous value of the same type if one
    /// was present.
    pub fn insert<T: Send + Sync + 'static>(&mut self, val: T) -> Option<Arc<T>> {
        self.map
            .insert(TypeId::of::<T>(), Arc::new(val))
            .and_then(|prev| prev.downcast::<T>().ok())
    }

    /// Get a reference to a value previously inserted into this map.
    pub fn get<T: Send + Sync + 'static>(&self) -> Option<&T> {
        self.map
            .get(&TypeId::of::<T>())
            .and_then(|boxed| boxed.downcast_ref::<T>())
    }

    /// Remove a value of type `T`, returning it if it was present.
    pub fn remove<T: Send + Sync + 'static>(&mut self) -> Option<Arc<T>> {
        self.map
            .remove(&TypeId::of::<T>())
            .and_then(|prev| prev.downcast::<T>().ok())
    }

    /// Whether a value of type `T` is present.
    pub fn contains<T: Send + Sync + 'static>(&self) -> bool {
        self.map.contains_key(&TypeId::of::<T>())
    }

    /// Remove all values.
    pub fn clear(&mut self) {
        self.map.clear();
    }

    /// Whether no values are stored.
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// Number of stored values.
    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// Merge all entries from `other`, overwriting any matching types.
    pub fn extend(&mut self, other: Self) {
        self.map.extend(other.map);
    }
}

impl fmt::Debug for Extensions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Extensions")
            .field("len", &self.map.len())
            .finish()
    }
}

/// The layout a [`Combo`] loads.
#[derive(Debug, Clone)]
pub enum Layout {
    /// A layout saved on the server, loaded with `/axload`.
    Axload(String),
    /// Objects sent over InSim, such as from a `.lyt` file.
    Objects(Vec<ObjectInfo>),
}

/// How the grid is ordered at the start of a race (`/start`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum StartOrder {
    /// The order drivers joined in.
    Fixed,
    /// The last race's finishing order.
    #[default]
    Finish,
    /// The last race's finishing order, reversed.
    Reverse,
    /// Shuffled.
    Random,
}

impl StartOrder {
    /// The host command that sets it, such as `/start finish`.
    pub fn to_command(self) -> String {
        let order = match self {
            Self::Fixed => "fixed",
            Self::Finish => "finish",
            Self::Reverse => "reverse",
            Self::Random => "random",
        };
        format!("/start {order}")
    }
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

/// A vehicle allowed in a [`Combo`], with an optional [`Handicap`].
///
/// Standard vehicles are handicapped via `Hcp` during lobby setup; mod vehicles
/// are handicapped per player via `Plh` as they join the track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ComboVehicle {
    /// The allowed vehicle.
    pub vehicle: Vehicle,
    /// Performance handicap applied to this vehicle.
    pub handicap: Handicap,
}

impl ComboVehicle {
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

impl From<Vehicle> for ComboVehicle {
    fn from(vehicle: Vehicle) -> Self {
        Self::new(vehicle)
    }
}

impl fmt::Display for ComboVehicle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.vehicle.fmt(f)
    }
}

#[derive(Debug)]
struct WarmupDuration(Duration);

/// How the server is set up before each race.
#[derive(Debug, Clone)]
pub struct Combo {
    /// The track. Only changed if not already loaded.
    pub track: Track,
    /// The layout, or `None` to clear it.
    pub layout: Option<Layout>,
    /// Race length.
    pub laps: RaceLaps,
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
    /// when a player joins the track. To narrow allowed cars per player, answer
    /// LFS's join requests (`IsiFlags::REQ_JOIN`) in a service.
    pub vehicles: Vec<ComboVehicle>,
    /// The time of day: one of these, picked at random each time this combo
    /// comes up. Empty leaves the server's clock alone; it keeps its settings
    /// across track changes. Repeat one to make it likelier.
    pub time: Vec<TimeOfDay>,
    /// What players are shown, such as "Blackwood GP", in place of the track
    /// code. See [`display_name`](Self::display_name).
    pub name: Option<String>,
    /// Races on this combo before the next comes up. A race counts when its
    /// session ends (finished, `/end` or `/restart`), not when everyone
    /// leaves. `None` stays until a
    /// [`DirectorCommand`](super::DirectorCommand) moves on, or for good with
    /// a single combo.
    pub races: Option<u32>,
    /// Arbitrary typed metadata for downstream services. See
    /// [`with_extension`](Self::with_extension) and
    /// [`extension`](Self::extension).
    pub extensions: Extensions,
}

impl Combo {
    /// An untimed session on `track`: no wind, no layout, every car allowed,
    /// the grid in finishing order, no pit stop required, and the time of day
    /// untouched.
    pub fn untimed(track: Track) -> Self {
        Self {
            track,
            layout: None,
            laps: RaceLaps::Untimed,
            wind: 0,
            start: StartOrder::default(),
            must_pit: false,
            vehicles: Vec::new(),
            time: Vec::new(),
            name: None,
            races: None,
            extensions: Extensions::new(),
        }
    }
    /// Move on after this many races. For a combo timed rather than counted,
    /// race in hours ([`RaceLaps::Hours`]), once.
    pub fn races(mut self, races: u32) -> Self {
        self.races = Some(races);
        self
    }
    /// Run a practice session of this duration before the first race each time
    /// the combo comes up. A zero duration disables the warmup.
    pub fn warmup(self, duration: Duration) -> Self {
        self.with_extension(WarmupDuration(duration))
    }

    pub(super) fn warmup_duration(&self) -> Option<Duration> {
        self.extension::<WarmupDuration>()
            .map(|warmup| warmup.0)
            .filter(|duration| !duration.is_zero())
    }
    /// Show players this name in place of the track code.
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }
    /// The name players see: [`name`](Self::name), or the track code without
    /// one.
    pub fn display_name(&self) -> String {
        self.name.clone().unwrap_or_else(|| self.track.to_string())
    }
    /// Always this time of day.
    pub fn time(self, time: TimeOfDay) -> Self {
        self.times([time])
    }
    /// One of these times of day, at random each time this combo comes up.
    pub fn times(mut self, times: impl IntoIterator<Item = TimeOfDay>) -> Self {
        self.time = times.into_iter().collect();
        self
    }
    /// Load this layout, or clear it with `None`.
    pub fn layout(mut self, layout: impl Into<Option<Layout>>) -> Self {
        self.layout = layout.into();
        self
    }
    /// Allow only these vehicles, for everyone. Empty allows all with no
    /// handicaps. Accepts plain [`Vehicle`]s or [`ComboVehicle`]s with
    /// handicaps.
    pub fn vehicles(mut self, vehicles: impl IntoIterator<Item = impl Into<ComboVehicle>>) -> Self {
        self.vehicles = vehicles.into_iter().map(Into::into).collect();
        self
    }
    /// Add one allowed vehicle (optionally handicapped) to [`vehicles`](Self::vehicles).
    pub fn vehicle(mut self, vehicle: impl Into<ComboVehicle>) -> Self {
        self.vehicles.push(vehicle.into());
        self
    }
    /// Whether `vehicle` is allowed by this combo (always `true` when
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
    /// Attach a typed extension value to this combo, replacing any previous
    /// value of the same type.
    pub fn with_extension<T: Send + Sync + 'static>(mut self, val: T) -> Self {
        let _ = self.extensions.insert(val);
        self
    }
    /// Read a typed extension value attached to this combo, if present.
    pub fn extension<T: Send + Sync + 'static>(&self) -> Option<&T> {
        self.extensions.get::<T>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq, Eq)]
    struct Tag(&'static str);

    #[derive(Debug, PartialEq, Eq)]
    struct Weight(u32);

    #[test]
    fn extensions_store_multiple_types_and_survive_clone() {
        let track: Track = "BL1".parse().unwrap();
        let combo = Combo::untimed(track)
            .with_extension(Tag("drift"))
            .with_extension(Weight(42));

        assert_eq!(combo.extension::<Tag>(), Some(&Tag("drift")));
        assert_eq!(combo.extension::<Weight>(), Some(&Weight(42)));
        assert_eq!(combo.extension::<String>(), None);

        // Replacing a type overwrites only that type.
        let replaced = combo.clone().with_extension(Tag("rally"));
        assert_eq!(replaced.extension::<Tag>(), Some(&Tag("rally")));
        assert_eq!(replaced.extension::<Weight>(), Some(&Weight(42)));
        // Original clone is unaffected.
        assert_eq!(combo.extension::<Tag>(), Some(&Tag("drift")));
    }

    #[test]
    fn extensions_map_operations() {
        let mut ext = Extensions::new();
        assert!(ext.is_empty());
        assert_eq!(ext.insert(Tag("a")), None);
        assert!(ext.contains::<Tag>());
        assert_eq!(ext.len(), 1);
        assert_eq!(ext.insert(Tag("b")).as_deref(), Some(&Tag("a")));
        assert_eq!(ext.get::<Tag>(), Some(&Tag("b")));
        assert_eq!(ext.remove::<Tag>().as_deref(), Some(&Tag("b")));
        assert!(ext.is_empty());
    }
}
