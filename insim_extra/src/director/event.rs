//! Typed lifecycle events emitted by [`Director`](super::Director).
//!
//! [`DirectorEvent`] wraps one payload struct per variant so callers (such as
//! kitcar's [`Router::on`](crate::kitcar::services::router::Router::on)) can
//! subscribe to individual events by type.

use std::time::{Duration, Instant};

use super::NextStage;

/// The lobby is configured for the active [`DirectorConfig`](super::DirectorConfig)
/// and ready for `/ready`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ready {
    /// Which stage starts when players `/ready`.
    pub next: NextStage,
}

/// A practice session started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PracticeStarted {
    /// Configured practice duration.
    pub duration: Duration,
    /// When practice ends and transitions to qualifying or the race.
    pub ends_at: Instant,
}

/// The practice session ended (timer elapsed, skipped, ended early, or
/// everyone left).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PracticeEnded;

/// A qualifying session started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QualifyingStarted {
    /// Qualifying duration reported by LFS.
    pub duration: Duration,
    /// Expected end time of qualifying.
    pub ends_at: Instant,
}

/// The qualifying session ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QualifyingEnded;

/// A race (or untimed) session started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RaceStarted;

/// A managed race ended (finished, `/end`, or `/restart`). Not emitted when
/// interrupted by a new [`Director::apply`](super::Director::apply) or when everyone
/// leaves the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RaceEnded {
    /// 1-based count of completed rounds on the active config.
    pub round: u32,
    /// Configured [`DirectorConfig::rounds`](super::DirectorConfig::rounds), if set.
    pub total: Option<u32>,
}

impl RaceEnded {
    /// Whether this was the final configured round (`total` is `Some` and
    /// `round >= total`).
    pub fn is_final(self) -> bool {
        self.total.is_some_and(|total| self.round >= total)
    }
}

/// First finisher triggered the post-finish auto-end grace countdown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GraceStarted {
    /// When the race will end.
    pub until: Instant,
}

/// Every live entrant finished and the remaining grace period was shortened to
/// the settle window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GraceShortened {
    /// New deadline when the race will end.
    pub until: Instant,
}

/// A lifecycle event emitted by [`Director`](super::Director).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum DirectorEvent {
    /// The lobby is configured and ready for `/ready`.
    Ready(Ready),
    /// Practice session started.
    PracticeStarted(PracticeStarted),
    /// Practice session ended.
    PracticeEnded(PracticeEnded),
    /// Qualifying session started.
    QualifyingStarted(QualifyingStarted),
    /// Qualifying session ended.
    QualifyingEnded(QualifyingEnded),
    /// Race session started.
    RaceStarted(RaceStarted),
    /// Managed race ended.
    RaceEnded(RaceEnded),
    /// Post-finish grace countdown started.
    GraceStarted(GraceStarted),
    /// Post-finish grace countdown shortened to the settle window.
    GraceShortened(GraceShortened),
}
