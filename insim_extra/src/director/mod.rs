//! Sans-IO [`Director`]: LFS track/layout setup, vehicle restrictions and
//! handicaps, practice → qualifying → race staging, post-finish auto-end grace
//! timers, in-place restarts, and mid-session takeover.
//!
//! Policy — combo rotations, database loading, race counts, chat messages —
//! belongs to the game. Call [`Director::apply`] with a [`DirectorConfig`], feed it
//! packets, [`WorldEvent`]s, and timer ticks, send the returned packets, and
//! react to its typed [`DirectorEvent`]s.

mod config;
pub mod event;
mod setup;
#[cfg(test)]
mod tests;

use std::time::{Duration, Instant};

pub use config::{AllowedVehicle, DirectorConfig, Handicap, Layout};
pub use event::{
    DirectorEvent, GraceShortened, GraceStarted, PracticeEnded, PracticeStarted, QualifyingEnded,
    QualifyingStarted, RaceEnded, RaceStarted, Ready,
};
use insim::{Packet, insim::RaceLaps};
use setup::{SetupStep, push_session_settings};

pub use crate::commands::StartOrder;
use crate::{
    commands,
    world::{
        World, WorldEvent,
        game::SessionKind,
        race::{FinishStatus, RaceEvent},
    },
};

/// Output of one [`Director`] step: packets to send in order, and typed lifecycle
/// events to deliver.
#[derive(Debug, Default)]
#[must_use = "director output does nothing unless packets are sent and events handled"]
pub struct DirectorOutput {
    /// Packets to send to LFS, in order.
    pub packets: Vec<Packet>,
    /// Lifecycle events emitted during this step, in order.
    pub events: Vec<DirectorEvent>,
}

impl DirectorOutput {
    /// Whether this step produced neither packets nor events.
    pub fn is_empty(&self) -> bool {
        self.packets.is_empty() && self.events.is_empty()
    }
}

/// Which stage will start when players `/ready` in the lobby.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NextStage {
    /// Practice session.
    Practice,
    /// Qualifying session.
    Qualifying,
    /// Race (or untimed) session.
    Race,
}

/// Internal state machine of [`Director`].
#[derive(Debug, Default)]
enum State {
    /// Idle (no config applied yet), or waiting for the lobby / next session.
    #[default]
    Idle,
    /// A track change or layout clear/load is in flight.
    SettingUp(SetupStep),
    /// The lobby is configured and ready for `/ready`.
    Ready,
    /// Practice is running until `ends_at`.
    Practice { ends_at: Instant },
    /// Practice ended and qualifying was requested; waiting for qualifying to
    /// start.
    StartingQualifying,
    /// Qualifying is running until `ends_at`.
    Qualifying { ends_at: Instant },
    /// Updated session settings + `/restart` were sent; waiting for the race
    /// to start.
    StartingRace,
    /// A managed race is running on track.
    Racing { grace_until: Option<Instant> },
    /// `/restart` or `/end` was sent; waiting for `SessionEnded`.
    AwaitingEnd,
    /// Waiting for LFS to end a session before setup, without emitting
    /// [`RaceEnded`].
    EndingForSetup,
}

impl State {
    fn in_session(&self) -> bool {
        matches!(
            self,
            Self::Practice { .. }
                | Self::StartingQualifying
                | Self::Qualifying { .. }
                | Self::StartingRace
                | Self::Racing { .. }
                | Self::AwaitingEnd
        )
    }

    fn is_transitioning(&self) -> bool {
        matches!(self, Self::StartingQualifying | Self::StartingRace)
    }
}

/// Public phase of a [`Director`], exposed on [`DirectorStatus::phase`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DirectorPhase {
    /// Idle (no config applied yet), or waiting for the lobby / next session.
    #[default]
    Idle,
    /// Ending a session for setup, or a track change / layout clear/load is in
    /// flight.
    SettingUp,
    /// The lobby is configured for [`DirectorStatus::config`] and ready for
    /// `/ready`.
    Ready {
        /// Which stage starts when players `/ready`.
        next: NextStage,
    },
    /// Practice is running until `ends_at`.
    Practice {
        /// When practice ends and advances to qualifying or the race.
        ends_at: Instant,
    },
    /// Practice ended; waiting for qualifying to start.
    StartingQualifying,
    /// Qualifying is running until `ends_at`.
    Qualifying {
        /// Expected end time of qualifying.
        ends_at: Instant,
    },
    /// Practice or qualifying ended; waiting for the race to start.
    StartingRace,
    /// A race session is running.
    Racing {
        /// When the post-finish auto-end grace timer fires, if started.
        grace_until: Option<Instant>,
    },
}

/// Read-only snapshot of a [`Director`], exposed to services via
/// [`Context::director`](crate::kitcar::Context::director).
#[derive(Debug, Clone, Copy, Default)]
pub struct DirectorStatus<'a> {
    /// Current lobby phase.
    pub phase: DirectorPhase,
    /// The config currently set up on the server. `None` until the first
    /// config finishes setup.
    pub config: Option<&'a DirectorConfig>,
    /// Completed and total rounds on the active config, if
    /// [`DirectorConfig::rounds`] is set: `(0, 3)` during the first of three.
    pub rounds: Option<(u32, u32)>,
}

/// Steers a [`Director`], such as from a kitcar service via
/// [`Effects::director`](crate::kitcar::Effects::director).
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum DirectorCommand {
    /// Apply `config` to the server. If a managed session is running and track,
    /// layout, and vehicles are unchanged, applies the new session settings in
    /// place via `/restart` or `/qualify`; otherwise ends the session and
    /// reconciles in the lobby.
    Apply(Box<DirectorConfig>),
    /// End the current stage early and move to the next one:
    /// `Practice` → `Qualifying`/`Race`, `Qualifying` → `Race`, `Racing` → `/end`.
    Advance,
    /// Restart the active session (`/restart`).
    Restart,
    /// End the active session and return to the lobby (`/end`).
    End,
}

impl DirectorCommand {
    /// Apply `config` to the server.
    pub fn apply(config: DirectorConfig) -> Self {
        Self::Apply(Box::new(config))
    }
}

/// Sans-IO LFS lobby and race-weekend controller.
///
/// Starts idle and does nothing until [`apply`](Self::apply) is called with a
/// [`DirectorConfig`]. Once a config is applied, it reconciles the lobby (or takes
/// over an occupied mid-session), runs optional practice and qualifying stages
/// before the race, optionally ends finished races after a grace/settle window,
/// and emits typed [`DirectorEvent`]s.
#[derive(Debug, Default)]
pub struct Director {
    /// Desired config from the most recent [`apply`](Self::apply).
    desired: Option<DirectorConfig>,
    /// Config last set up on the server.
    set_up: Option<DirectorConfig>,
    /// A newer `desired` arrived while an LFS track/layout load was in flight.
    pending_reconcile: bool,
    state: State,
    configured: bool,
    rounds_done: u32,
    practice_pending: Option<Duration>,
    qualifying_pending: Option<u8>,
}

impl Director {
    /// Create an idle lobby controller. It takes no action until
    /// [`apply`](Self::apply) is called.
    pub fn new() -> Self {
        Self::default()
    }

    fn rounds(&self) -> Option<(u32, u32)> {
        let total = self.set_up.as_ref()?.rounds?;
        Some((self.rounds_done, total))
    }

    fn is_last_round(&self) -> bool {
        self.rounds().is_some_and(|(done, total)| done + 1 >= total)
    }

    fn finish_race_command(&self) -> insim::insim::Mst {
        if self.is_last_round() {
            commands::end()
        } else {
            commands::restart()
        }
    }

    pub(super) fn next_stage(&self) -> NextStage {
        if self.practice_pending.is_some() {
            NextStage::Practice
        } else if self.qualifying_pending.is_some() {
            NextStage::Qualifying
        } else {
            NextStage::Race
        }
    }

    /// Read-only status snapshot.
    pub fn status(&self) -> DirectorStatus<'_> {
        let phase = if self.pending_reconcile || (self.desired.is_some() && !self.configured) {
            DirectorPhase::SettingUp
        } else {
            match self.state {
                State::Idle | State::AwaitingEnd => DirectorPhase::Idle,
                State::SettingUp(_) | State::EndingForSetup => DirectorPhase::SettingUp,
                State::Ready => DirectorPhase::Ready {
                    next: self.next_stage(),
                },
                State::Practice { ends_at } => DirectorPhase::Practice { ends_at },
                State::StartingQualifying => DirectorPhase::StartingQualifying,
                State::Qualifying { ends_at } => DirectorPhase::Qualifying { ends_at },
                State::StartingRace => DirectorPhase::StartingRace,
                State::Racing { grace_until } => DirectorPhase::Racing { grace_until },
            }
        };
        DirectorStatus {
            phase,
            config: self.set_up.as_ref(),
            rounds: self.rounds(),
        }
    }

    /// The earliest instant at which [`tick`](Self::tick) needs to be called
    /// (for practice/grace timers or layout setup timeouts and `Axi` probes).
    pub fn next_deadline(&self) -> Option<Instant> {
        match &self.state {
            State::SettingUp(step) => step.next_deadline(),
            State::Practice { ends_at } => Some(*ends_at),
            State::Racing {
                grace_until: Some(at),
            } => Some(*at),
            _ => None,
        }
    }

    /// Apply a [`DirectorCommand`].
    pub fn command(
        &mut self,
        command: DirectorCommand,
        world: &World,
        now: Instant,
    ) -> DirectorOutput {
        match command {
            DirectorCommand::Apply(config) => self.apply(*config, world, now),
            DirectorCommand::Advance => self.advance(),
            DirectorCommand::Restart => self.restart(),
            DirectorCommand::End => self.end(),
        }
    }

    /// Configure the server for `config`.
    ///
    /// If a managed session is running and `track`, `layout`, and `vehicles`
    /// are unchanged (`Layout::Objects` always returns to the lobby so
    /// `/axclear` can run) and no practice stage is requested, the new session
    /// settings are applied in place with `/restart` (or `/qualify` if
    /// `config.qual_mins > 0`) without returning to the lobby.
    ///
    /// Otherwise, any running session is ended without emitting [`RaceEnded`],
    /// and the server is reconciled in the lobby. If an LFS track or layout
    /// load is already in flight, the new config is queued until LFS settles.
    pub fn apply(&mut self, config: DirectorConfig, world: &World, now: Instant) -> DirectorOutput {
        let mut out = DirectorOutput::default();
        tracing::info!(track = %config.track, "applying director config");

        let practice = config.practice.filter(|d| !d.is_zero());
        let qualifying = (config.qual_mins > 0).then_some(config.qual_mins);

        if self.configured
            && practice.is_none()
            && matches!(
                self.state,
                State::Practice { .. } | State::Qualifying { .. } | State::Racing { .. }
            )
            && self
                .set_up
                .as_ref()
                .is_some_and(|current| current.can_restart_in_place(&config))
        {
            tracing::info!(track = %config.track, "restarting session in place with updated settings");
            match self.state {
                State::Practice { .. } => {
                    out.events.push(DirectorEvent::PracticeEnded(PracticeEnded))
                },
                State::Qualifying { .. } => {
                    out.events
                        .push(DirectorEvent::QualifyingEnded(QualifyingEnded));
                },
                _ => {},
            }
            push_session_settings(&config, config.laps, config.qual_mins, &mut out);
            let start_cmd = if config.qual_mins > 0 {
                self.state = State::StartingQualifying;
                commands::qualify()
            } else {
                self.state = State::StartingRace;
                commands::restart()
            };
            out.packets.push(start_cmd.into());
            self.practice_pending = None;
            self.qualifying_pending = qualifying;
            self.desired = Some(config.clone());
            self.set_up = Some(config);
            return out;
        }

        self.practice_pending = practice;
        self.qualifying_pending = qualifying;
        self.rounds_done = 0;
        self.desired = Some(config);
        self.configured = false;

        if matches!(self.state, State::SettingUp(_)) {
            tracing::info!("deferring config reconcile until current track/layout load settles");
            self.pending_reconcile = true;
            return out;
        }

        self.pending_reconcile = false;
        self.end_session_for_setup(&mut out);
        if !self.reconcile_lobby(world, now, &mut out) {
            self.take_over(world, &mut out);
        }
        out
    }

    /// End the current stage early and move to the next one:
    /// - `Practice` → Qualifying (if configured) or Race
    /// - `Qualifying` → Race
    /// - `Racing` → `/end`
    pub fn advance(&mut self) -> DirectorOutput {
        let mut out = DirectorOutput::default();
        match self.state {
            State::Practice { .. } => self.finish_practice(&mut out),
            State::Qualifying { .. } => {
                if let Some(config) = self.set_up.clone() {
                    self.qualifying_pending = None;
                    self.state = State::StartingRace;
                    out.events
                        .push(DirectorEvent::QualifyingEnded(QualifyingEnded));
                    push_session_settings(&config, config.laps, 0, &mut out);
                    out.packets.push(commands::restart().into());
                }
            },
            State::Racing { .. } => {
                self.state = State::AwaitingEnd;
                out.packets.push(self.finish_race_command().into());
            },
            _ => {},
        }
        out
    }

    /// Restart the active session (`/restart`). No-op if not in a managed
    /// session.
    pub fn restart(&mut self) -> DirectorOutput {
        let mut out = DirectorOutput::default();
        match self.state {
            State::Practice { .. } => self.finish_practice(&mut out),
            State::Racing { .. } => {
                tracing::info!("restarting session");
                self.state = State::AwaitingEnd;
                out.packets.push(commands::restart().into());
            },
            _ => {},
        }
        out
    }

    /// End the active session and return to the lobby (`/end`). No-op if not in
    /// a managed session.
    pub fn end(&mut self) -> DirectorOutput {
        let mut out = DirectorOutput::default();
        match self.state {
            State::Practice { .. } => {
                tracing::info!("ending practice");
                self.state = State::Idle;
                out.events.push(DirectorEvent::PracticeEnded(PracticeEnded));
                out.packets.push(commands::end().into());
            },
            State::Qualifying { .. } => {
                tracing::info!("ending qualifying");
                self.state = State::Idle;
                out.events
                    .push(DirectorEvent::QualifyingEnded(QualifyingEnded));
                out.packets.push(commands::end().into());
            },
            State::Racing { .. } => {
                tracing::info!("ending session");
                self.state = State::AwaitingEnd;
                out.packets.push(commands::end().into());
            },
            _ => {},
        }
        out
    }

    /// Feed a raw InSim packet (after [`World::apply`]).
    pub fn on_packet(&mut self, packet: &Packet, world: &World, now: Instant) -> DirectorOutput {
        let mut out = DirectorOutput::default();
        if self.desired.is_none() {
            return out;
        }
        self.on_setup_packet(packet, world, now, &mut out);
        out
    }

    /// Feed a [`WorldEvent`] (after [`World::apply`]).
    pub fn on_world(&mut self, event: &WorldEvent, world: &World, now: Instant) -> DirectorOutput {
        let mut out = DirectorOutput::default();
        if self.desired.is_none() {
            return out;
        }

        let mut handled = false;
        match event {
            WorldEvent::SessionStarted(started)
                if matches!(
                    self.state,
                    State::Idle
                        | State::Ready
                        | State::SettingUp(_)
                        | State::StartingQualifying
                        | State::StartingRace
                ) && self.configured
                    && world.connection_count() > 0 =>
            {
                self.start_session(started.kind, now, &mut out);
                handled = true;
            },
            WorldEvent::SessionEnded(_) if self.state.is_transitioning() => {
                // Wait for the next stage's SessionStarted or a return to the lobby.
                handled = true;
            },
            WorldEvent::SessionEnded(_) if matches!(self.state, State::Practice { .. }) => {
                self.state = State::Idle;
                out.events.push(DirectorEvent::PracticeEnded(PracticeEnded));
                handled = true;
            },
            WorldEvent::SessionEnded(_) if matches!(self.state, State::Qualifying { .. }) => {
                self.state = State::StartingRace;
                out.events
                    .push(DirectorEvent::QualifyingEnded(QualifyingEnded));
                handled = true;
            },
            WorldEvent::SessionEnded(_) if self.state.in_session() => {
                tracing::info!("race ended");
                self.rounds_done += 1;
                let total = self.set_up.as_ref().and_then(|c| c.rounds);
                self.state = State::Idle;
                out.events.push(DirectorEvent::RaceEnded(RaceEnded {
                    round: self.rounds_done,
                    total,
                }));
                handled = true;
            },
            WorldEvent::SessionEnded(_) if matches!(self.state, State::EndingForSetup) => {
                self.state = State::Idle;
            },
            WorldEvent::Race(RaceEvent::Finished { .. }) => {
                self.watch_finish(world, now, &mut out);
                handled = true;
            },
            WorldEvent::Disconnected(_)
                if self.state.in_session() && world.connection_count() == 0 =>
            {
                tracing::info!("everyone left, waiting for players");
                match self.state {
                    State::Practice { .. } => {
                        out.events.push(DirectorEvent::PracticeEnded(PracticeEnded));
                    },
                    State::Qualifying { .. } => {
                        out.events
                            .push(DirectorEvent::QualifyingEnded(QualifyingEnded));
                    },
                    State::StartingQualifying | State::StartingRace => {
                        self.configured = false;
                    },
                    _ => {},
                }
                self.state = State::Idle;
                out.packets.push(commands::end().into());
                handled = true;
            },
            WorldEvent::LobbyEntered(_) | WorldEvent::TrackChanged(_) => {
                if world.lobby_track().is_some() && self.state.is_transitioning() {
                    // Qualifying ended into lobby (e.g. vote-to-end) vs
                    // failed in-place restart.
                    if self.qualifying_pending.is_none() {
                        self.configured = false;
                    }
                }
                if self.reconcile_lobby(world, now, &mut out) {
                    handled = true;
                }
            },
            _ => {},
        }

        if !handled {
            self.take_over(world, &mut out);
        }

        self.restrict_new_connection(event, &mut out);
        self.spec_join_during_setup(event, world, &mut out);
        self.handicap_mod_join(event, &mut out);
        out
    }

    /// Advance timers (practice expiry, grace expiry, layout setup timeouts and
    /// periodic `Axi` probes).
    pub fn tick(&mut self, world: &World, now: Instant) -> DirectorOutput {
        let mut out = DirectorOutput::default();
        if self.desired.is_none() {
            return out;
        }
        match self.state {
            State::Practice { ends_at } if now >= ends_at => {
                self.finish_practice(&mut out);
            },
            State::Racing {
                grace_until: Some(at),
            } if now >= at => {
                self.state = State::AwaitingEnd;
                out.packets.push(self.finish_race_command().into());
            },
            State::SettingUp(_) => self.on_setup_tick(world, now, &mut out),
            _ => {},
        }
        out
    }

    fn start_session(&mut self, kind: SessionKind, now: Instant, out: &mut DirectorOutput) {
        if matches!(self.state, State::StartingRace)
            && matches!(kind, SessionKind::Practice)
            && self
                .set_up
                .as_ref()
                .is_some_and(|config| config.laps != RaceLaps::Practice)
        {
            // LFS restarted in practice. Reapply the race settings in the lobby.
            self.configured = false;
            self.end_session_for_setup(out);
            return;
        }

        if let Some(duration) = self.practice_pending
            && matches!(kind, SessionKind::Practice)
        {
            let ends_at = now + duration;
            self.state = State::Practice { ends_at };
            out.events
                .push(DirectorEvent::PracticeStarted(PracticeStarted {
                    duration,
                    ends_at,
                }));
            return;
        }

        if let SessionKind::Qualifying { duration, .. } = kind {
            self.practice_pending = None;
            let ends_at = now + duration;
            self.state = State::Qualifying { ends_at };
            out.events
                .push(DirectorEvent::QualifyingStarted(QualifyingStarted {
                    duration,
                    ends_at,
                }));
            return;
        }

        tracing::info!("race session started");
        self.practice_pending = None;
        self.qualifying_pending = None;
        self.state = State::Racing { grace_until: None };
        out.events.push(DirectorEvent::RaceStarted(RaceStarted));
    }

    fn finish_practice(&mut self, out: &mut DirectorOutput) {
        let Some(config) = self.set_up.clone() else {
            return;
        };
        self.practice_pending = None;
        out.events.push(DirectorEvent::PracticeEnded(PracticeEnded));
        if let Some(mins) = self.qualifying_pending {
            self.state = State::StartingQualifying;
            push_session_settings(&config, config.laps, mins, out);
            out.packets.push(commands::qualify().into());
        } else {
            self.state = State::StartingRace;
            push_session_settings(&config, config.laps, 0, out);
            out.packets.push(commands::restart().into());
        }
    }

    fn watch_finish(&mut self, world: &World, now: Instant, out: &mut DirectorOutput) {
        let Some(config) = &self.set_up else {
            return;
        };
        let Some(grace) = config.auto_end_grace else {
            return;
        };
        let settle = config.auto_end_settle;
        let State::Racing { grace_until } = &mut self.state else {
            return;
        };
        let first = grace_until.is_none();
        let end_at = grace_until.unwrap_or_else(|| now + grace);
        let all_home = world
            .live_entrants()
            .all(|entrant| matches!(entrant.status, FinishStatus::Finished { .. }));

        if let Some(settle) = settle
            && all_home
        {
            let settled = now + settle;
            if settled < end_at {
                *grace_until = Some(settled);
                out.events
                    .push(DirectorEvent::GraceShortened(GraceShortened {
                        until: settled,
                    }));
                return;
            }
        }

        if first {
            *grace_until = Some(end_at);
            out.events
                .push(DirectorEvent::GraceStarted(GraceStarted { until: end_at }));
        }
    }

    /// Leave an active session before sending `/end` so the interrupted
    /// session does not emit [`RaceEnded`].
    fn end_session_for_setup(&mut self, out: &mut DirectorOutput) {
        if !self.state.in_session() {
            return;
        }
        match self.state {
            State::Practice { .. } => out.events.push(DirectorEvent::PracticeEnded(PracticeEnded)),
            State::Qualifying { .. } => {
                out.events
                    .push(DirectorEvent::QualifyingEnded(QualifyingEnded));
            },
            _ => {},
        }
        self.state = State::EndingForSetup;
        out.packets.push(commands::end().into());
    }

    /// Configure a known lobby, even if there are no players.
    fn reconcile_lobby(&mut self, world: &World, now: Instant, out: &mut DirectorOutput) -> bool {
        let Some(track) = world.lobby_track() else {
            return false;
        };
        if matches!(self.state, State::Ready) && self.configured {
            return true;
        }
        if !matches!(self.state, State::SettingUp(_)) {
            if self.configured && !self.pending_reconcile {
                self.state = State::Ready;
                let next = self.next_stage();
                out.events.push(DirectorEvent::Ready(Ready { next }));
                return true;
            }
            self.state = State::Idle;
        }
        self.set_up(world, track, now, out);
        true
    }

    /// End an occupied session that started before the controller was
    /// configured.
    fn take_over(&mut self, world: &World, out: &mut DirectorOutput) {
        if self.configured
            || self.state.in_session()
            || matches!(self.state, State::EndingForSetup)
            || world.session().is_none()
            || world.connection_count() == 0
        {
            return;
        }
        tracing::info!("taking over mid-session, ending it to set up");
        self.state = State::EndingForSetup;
        out.packets.push(commands::end().into());
    }
}
