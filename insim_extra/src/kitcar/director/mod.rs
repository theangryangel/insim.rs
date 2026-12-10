//! [`RaceDirector`]: runs the races most mini-games share. It waits for
//! players, sets up the lobby, runs any [`Combo::warmup`], races, and moves
//! through a [`Rotation`] of combos (track, layout, cars).
//!
//! It isn't a [`Service`](crate::kitcar::Service): like the [`World`], the
//! [`Host`](crate::kitcar::Host) owns it, so there is never more than one
//! fighting over `/restart`. The host runs it before every service, and
//! services read it with [`Context::director`] to show players what's coming.
//! Games still follow the session in [`World`], which reports races starting
//! and ending whoever caused them: the director, an admin's `/end` or
//! `/restart`, or everyone leaving.
//!
//! ```ignore
//! // A new combo every 3 races, in order.
//! let director = RaceDirector::new(Cycle::new([fe1x.races(3), bl1.races(3)]));
//! host.start_director(director).await?;
//! let _game = host.start(MyGame::new()).await?;
//! ```
//!
//! Pass one [`Combo`] to keep it forever, or a [`Cycle`] to loop through
//! several, in order or reshuffled each pass. For votes or layouts from disk,
//! pass a closure; see [`Rotation`].

mod combo;
mod rotation;
mod setup;
#[cfg(test)]
mod tests;

use std::{
    fmt,
    time::{Duration, Instant},
};

pub use combo::{Combo, ComboVehicle, Extensions, Handicap, Layout, StartOrder};
use insim::{
    core::track::Track,
    identifiers::ConnectionId,
    insim::{Mst, RaceLaps},
};
pub use rotation::{Cycle, Rotation, RotationError};

use crate::{
    kitcar::{Context, Effects, Input},
    world::{
        World, WorldEvent,
        game::SessionKind,
        race::{FinishStatus, RaceEvent},
    },
};

/// Where the director's round is. Internal: services read what only the
/// director knows from [`RaceDirectorStatus`], and the rest (racing or in the
/// lobby) from the [`World`].
#[derive(Debug)]
enum Phase {
    /// Waiting for players, or for the lobby.
    Waiting,
    /// Setting up the lobby. Players type `/ready` to start.
    SettingUp(SetupStep),
    /// An active warmup or race.
    InSession(SessionProgress),
    /// Waiting for LFS to end a session before setup, without counting it as a completed race.
    EndingSession,
}

#[derive(Debug, Default)]
enum SetupStep {
    #[default]
    Idle,
    /// The track LFS was on when we sent `/track`.
    ChangingTrack { from: Track },
    /// The host is running the director's layout task.
    LoadingLayout { pending_next: Option<Box<Combo>> },
}

#[derive(Debug, Clone, Copy)]
enum SessionProgress {
    WarmupUntil(Instant),
    /// The director requested a restart from warmup into the first race.
    StartingRace,
    Running,
    GraceUntil(Instant),
    /// The director sent `/restart` or `/end` and is waiting for confirmation.
    AwaitingSessionEnd,
}

/// What a [`RaceDirector`] is doing, as services see it through
/// [`Context::director`](crate::kitcar::Context::director). Plain data, so a
/// test can build one with `..Default::default()` and hand it to
/// [`Context::with_director`](crate::kitcar::Context::with_director).
#[derive(Debug, Clone, Copy, Default)]
pub struct RaceDirectorStatus<'a> {
    /// The lobby is set up for [`combo`](Self::combo): players can type
    /// `/ready`. False while a track changes or the next combo loads, which
    /// the [`World`] alone can't tell from a lobby that's ready.
    pub ready: bool,
    /// The combo set up on the server now, so it matches the track being
    /// raced even while the next one loads. `None` until the first is.
    pub combo: Option<&'a Combo>,
    /// What the rotation says comes after, if it can say. See
    /// [`Rotation::peek`].
    pub next: Option<&'a Combo>,
    /// With [`Combo::races`] set on the combo being raced, the races ended on
    /// it and how many it gets: `(1, 3)` while the second of three runs.
    pub races: Option<(u32, u32)>,
    /// When the finished race restarts (or returns to the lobby), while the
    /// auto-restart grace period runs.
    pub restart_at: Option<Instant>,
    /// When the current warmup ends and the director starts the first race.
    pub warmup_ends_at: Option<Instant>,
    /// Whether the rotation is producing the next combo.
    pub loading: bool,
}

/// Steers the [`RaceDirector`] from a service, with
/// [`Effects::director`](crate::kitcar::Effects::director).
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum DirectorCommand {
    /// Move on to the next combo now, ending the running race. Ignored while
    /// the next combo is already loading.
    Rotate,
    /// Race this combo next, now, ending the running race: a vote's winner, or
    /// an admin's pick. Replaces a combo still loading. The rotation carries
    /// on afterwards as if this had never come up.
    Next(Combo),
}

/// The [`RaceDirector`]'s own messages: its timers, and combos as they load.
#[derive(Debug, Clone)]
pub(crate) struct RaceDirectorMsg(DirectorMsg);

#[derive(Debug, Clone)]
enum DirectorMsg {
    /// The rotation produced the next combo, or failed to.
    Loaded(Result<Combo, String>),
    /// The grace period after the first finisher is over.
    GraceUp,
    /// The warmup before the first race is over.
    WarmupElapsed,
    /// The spawned layout-setup task finished (or timed out).
    SetupDone,
}

/// The grace period after the first finisher.
#[derive(Debug, PartialEq)]
struct Grace;

#[derive(Debug, PartialEq)]
struct Warmup;

/// The rotation's next combo, while it loads.
#[derive(Debug, PartialEq)]
struct Load;

/// Once everyone is home, the longest the next race waits, so the results
/// stay up for a moment and LFS has time to confirm them.
const SETTLE: Duration = Duration::from_secs(10);

const READY: &str = "^2Setup complete - type ^3/ready^2 to start!";
const READY_FOR_WARMUP: &str = "^2Setup complete - type ^3/ready^2 to warm up!";
const LOADING: &str = "^3Loading the next track, please wait...";

/// Runs the races most mini-games share. Waits for players, sets up the lobby
/// with the current [`Combo`], races, and moves on through its [`Rotation`].
///
/// Multiplayer only, like the rest of kitcar. It counts players with
/// [`World::connection_count`], which leaves out the server's own connection.
pub struct RaceDirector {
    rotation: Box<dyn Rotation>,
    /// `None` until the first combo loads.
    current: Option<Combo>,
    /// The combo last set up on the server, which may be older than `current`
    /// between a rotation and its lobby.
    set_up: Option<Combo>,
    /// The rotation is producing a combo.
    loading_combo: bool,
    phase: Phase,
    configured: bool,
    /// Races ended on the current combo, for [`Combo::races`].
    races: u32,
    /// Warmup still to run or complete on the current combo.
    warmup: Option<Duration>,
    /// The grace period after the first finisher, if auto-restarting.
    auto_restart: Option<Duration>,
    /// Picks each combo's time of day.
    rng: fastrand::Rng,
}

impl fmt::Debug for RaceDirector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RaceDirector")
            .field("current", &self.current)
            .field("loading_combo", &self.loading_combo)
            .field("phase", &self.phase)
            .field("configured", &self.configured)
            .field("races", &self.races)
            .finish_non_exhaustive()
    }
}

impl RaceDirector {
    /// Direct races with combos from `rotation`: a [`Combo`], a [`Cycle`] or a
    /// closure. Stays on each combo for its [`Combo::races`], or for good
    /// without.
    pub fn new(rotation: impl Rotation) -> Self {
        Self {
            rotation: Box::new(rotation),
            current: None,
            set_up: None,
            loading_combo: false,
            phase: Phase::Waiting,
            configured: false,
            races: 0,
            warmup: None,
            auto_restart: None,
            rng: fastrand::Rng::new(),
        }
    }

    /// Seed the random picks (a combo's time of day), for repeatable runs.
    pub fn seed(mut self, seed: u64) -> Self {
        self.rng = fastrand::Rng::with_seed(seed);
        self
    }

    /// Restart finished races for the players, who would otherwise wait on the
    /// results screen for an admin. The first finisher starts a `grace`
    /// period. Once everyone is home it's cut to 10 seconds, and players are
    /// told. When it runs out the race restarts, or returns to the lobby if
    /// the next combo is due.
    pub fn auto_restart(mut self, grace: Duration) -> Self {
        self.auto_restart = Some(grace);
        self
    }

    /// What services see of the director through
    /// [`Context::director`](crate::kitcar::Context::director).
    pub fn status(&self) -> RaceDirectorStatus<'_> {
        RaceDirectorStatus {
            ready: matches!(self.phase, Phase::SettingUp(_))
                && self.configured
                && !self.loading_combo,
            combo: self.set_up.as_ref(),
            next: self.rotation.peek(),
            races: self.races(),
            restart_at: match self.phase {
                Phase::InSession(SessionProgress::GraceUntil(at)) => Some(at),
                _ => None,
            },
            warmup_ends_at: match self.phase {
                Phase::InSession(SessionProgress::WarmupUntil(at)) => Some(at),
                _ => None,
            },
            loading: self.loading_combo,
        }
    }

    /// Where the round is.
    #[cfg(test)]
    fn phase(&self) -> &Phase {
        &self.phase
    }

    /// The latest combo loaded, set up or not.
    #[cfg(test)]
    pub(crate) fn combo(&self) -> Option<&Combo> {
        self.current.as_ref()
    }

    /// Whether the director is managing this session.
    #[cfg(test)]
    pub(crate) fn in_session(&self) -> bool {
        matches!(self.phase, Phase::InSession(_))
    }

    /// With [`Combo::races`] set on the combo being raced, the races ended on
    /// it and how many it gets: `(1, 3)` while the second of three runs.
    fn races(&self) -> Option<(u32, u32)> {
        let of = self.set_up.as_ref()?.races?;
        Some((self.races, of))
    }

    /// Whether the next combo is loading.
    #[cfg(test)]
    fn loading_combo(&self) -> bool {
        self.loading_combo
    }

    /// Whether a rotation or track/layout setup is already in progress.
    fn rotating(&self) -> bool {
        self.loading_combo
            || matches!(
                self.phase,
                Phase::EndingSession
                    | Phase::SettingUp(
                        SetupStep::ChangingTrack { .. } | SetupStep::LoadingLayout { .. }
                    )
            )
    }

    /// Ask the rotation for the next combo. It arrives as a message.
    fn load_next(&mut self, world: &World) -> Effects<RaceDirectorMsg> {
        tracing::info!("loading the next combo");
        self.loading_combo = true;
        let next = self.rotation.next(self.current.as_ref(), world);
        Effects::new().keyed_task(Load, move |_| async move {
            RaceDirectorMsg(DirectorMsg::Loaded(
                next.await.map_err(|err| err.to_string()),
            ))
        })
    }

    /// Use the new combo, and set up the lobby now if we're in one. On failure,
    /// stay on the current combo.
    fn loaded(&mut self, result: Result<Combo, String>, world: &World) -> Effects<RaceDirectorMsg> {
        let first = self.current.is_none();
        self.loading_combo = false;
        self.races = 0;
        let effects = Effects::new();
        let effects = match result {
            Ok(combo) => {
                tracing::info!(track = %combo.track, name = ?combo.name, "combo loaded");
                let announce = format!("^3Next track: ^7{}", combo.display_name());
                self.select_combo(combo);
                let effects = effects.and(self.cancel_layout_setup());
                if first {
                    effects
                } else {
                    effects.message(announce, ConnectionId::ALL)
                }
            },
            Err(err) => {
                tracing::warn!(error = %err, "rotation failed to produce a combo");
                match &self.current {
                    Some(combo) => effects.message(
                        format!(
                            "^1Couldn't load the next track - staying on ^7{}",
                            combo.display_name()
                        ),
                        ConnectionId::ALL,
                    ),
                    None => effects,
                }
            },
        };
        // Startup events may predate installation, so check the current World.
        effects.and(
            self.reconcile_lobby(world)
                .or_else(|| if first { self.take_over(world) } else { None })
                .unwrap_or_default(),
        )
    }

    fn select_combo(&mut self, combo: Combo) {
        self.warmup = combo.warmup_duration();
        self.current = Some(combo);
        self.configured = false;
    }

    fn ready_message(&self) -> &'static str {
        if self.warmup.is_some() {
            READY_FOR_WARMUP
        } else {
            READY
        }
    }

    fn start_session(&mut self, kind: SessionKind, cx: &Context<'_>) -> Effects<RaceDirectorMsg> {
        if matches!(self.phase, Phase::InSession(SessionProgress::StartingRace))
            && matches!(kind, SessionKind::Practice)
            && self
                .set_up
                .as_ref()
                .is_some_and(|combo| combo.laps != RaceLaps::Practice)
        {
            // LFS restarted in practice. Reapply the race settings in the lobby.
            self.configured = false;
            return self.end_session_for_setup();
        }

        let effects = self.cancel_layout_setup();
        if let Some(duration) = self.warmup
            && matches!(kind, SessionKind::Practice)
        {
            if self.loading_combo {
                self.phase = Phase::EndingSession;
                return effects.packet(Mst::new("/end"));
            }
            let until = cx.now() + duration;
            let seconds = duration.as_secs() + u64::from(duration.subsec_nanos() > 0);
            self.phase = Phase::InSession(SessionProgress::WarmupUntil(until));
            return effects
                .schedule(Warmup, until, RaceDirectorMsg(DirectorMsg::WarmupElapsed))
                .message(
                    format!("^3Warmup started - race in {seconds}s"),
                    ConnectionId::ALL,
                );
        }

        tracing::info!(track = ?cx.world().track(), "session started");
        self.warmup = None;
        self.phase = Phase::InSession(SessionProgress::Running);
        effects
    }

    fn finish_warmup(&mut self) -> Effects<RaceDirectorMsg> {
        let Some(combo) = &self.set_up else {
            return Effects::none();
        };
        self.warmup = None;
        self.phase = Phase::InSession(SessionProgress::StartingRace);
        let effects = Effects::new().packet(Mst::new(combo.laps.to_command()));
        let effects = if combo.pit_stop_required() {
            effects.packet(Mst::new("/mustpit yes"))
        } else {
            effects
        };
        effects.packet(Mst::new("/restart"))
    }

    /// Count the session and load the next combo if the rotation is due.
    fn count_session_end(&mut self, world: &World) -> Effects<RaceDirectorMsg> {
        // Asked before counting it: was the race that ended the last?
        let last = self.last_race();
        self.races += 1;
        if last && !self.loading_combo {
            self.load_next(world)
        } else {
            Effects::none()
        }
    }

    /// Whether the race running (or next, in the lobby) is the combo's last.
    fn last_race(&self) -> bool {
        self.races().is_some_and(|(done, of)| done + 1 >= of)
    }

    /// With auto-restart on, start the grace period at the first finisher.
    /// Once everyone still on track is home, cut what's left of it to
    /// [`SETTLE`] and say so, rather than restarting under the results.
    fn watch_finish(
        &mut self,
        input: &Input<RaceDirectorMsg>,
        cx: &Context<'_>,
    ) -> Effects<RaceDirectorMsg> {
        let Some(grace) = self.auto_restart else {
            return Effects::none();
        };
        let Phase::InSession(progress) = &mut self.phase else {
            return Effects::none();
        };
        let finished = matches!(
            input.world(),
            Some(WorldEvent::Race(RaceEvent::Finished { .. }))
        );
        let (restart_at, first) = match *progress {
            SessionProgress::Running if finished => {
                tracing::info!(?grace, "first finisher, grace period started");
                (cx.now() + grace, true)
            },
            SessionProgress::GraceUntil(at) => (at, false),
            _ => return Effects::none(),
        };
        let home = cx
            .world()
            .live_entrants()
            .all(|entrant| matches!(entrant.status, FinishStatus::Finished { .. }));
        let settled = cx.now() + SETTLE;
        if home && settled < restart_at {
            tracing::info!(?SETTLE, "everyone is home, cutting the grace period");
            *progress = SessionProgress::GraceUntil(settled);
            return Effects::new()
                .schedule(Grace, settled, RaceDirectorMsg(DirectorMsg::GraceUp))
                .message(
                    format!(
                        "^3All drivers finished - next race in {}s",
                        SETTLE.as_secs()
                    ),
                    ConnectionId::ALL,
                );
        }
        if first {
            *progress = SessionProgress::GraceUntil(restart_at);
            Effects::new()
                .schedule(Grace, restart_at, RaceDirectorMsg(DirectorMsg::GraceUp))
                .message(
                    format!("^3Next race in {}s", grace.as_secs()),
                    ConnectionId::ALL,
                )
        } else {
            Effects::none()
        }
    }

    /// Restart, or return to the lobby if the next combo is due.
    fn move_on(&mut self) -> Effects<RaceDirectorMsg> {
        self.phase = Phase::InSession(SessionProgress::AwaitingSessionEnd);
        let next = if self.last_race() || self.loading_combo || !self.configured {
            tracing::info!("ending the race for the next combo");
            Mst::new("/end")
        } else {
            tracing::info!("restarting the race");
            Mst::new("/restart")
        };
        Effects::new().cancel(Grace).packet(next)
    }

    /// Act on a service's [`DirectorCommand`]. The host calls this.
    pub(crate) fn command(
        &mut self,
        command: DirectorCommand,
        cx: &Context<'_>,
    ) -> Effects<RaceDirectorMsg> {
        match command {
            DirectorCommand::Rotate => {
                if self.rotating() {
                    tracing::info!("rotation requested, but a rotation is already in progress");
                    return Effects::none();
                }
                tracing::info!("rotation requested");
                self.rotate_now(cx.world())
            },
            DirectorCommand::Next(combo) => {
                tracing::info!(track = %combo.track, "next combo requested");
                // Any combo still loading would land after this one.
                let effects = Effects::new().cancel(Load);
                if let Phase::SettingUp(
                    step @ (SetupStep::ChangingTrack { .. } | SetupStep::LoadingLayout { .. }),
                ) = &mut self.phase
                {
                    // LFS is mid-track/layout load; queue the new combo so it
                    // runs as soon as the current load finishes instead of
                    // racing with "Host is loading track".
                    tracing::info!(
                        track = %combo.track,
                        "deferring next combo until current track/layout load settles"
                    );
                    let announce = format!("^3Next track: ^7{}", combo.display_name());
                    self.loading_combo = false;
                    self.races = 0;
                    if let SetupStep::LoadingLayout { pending_next } = step {
                        *pending_next = Some(Box::new(combo));
                        self.configured = false;
                    } else {
                        self.select_combo(combo);
                    }
                    return effects.message(announce, ConnectionId::ALL);
                }
                effects
                    .and(self.end_session_for_setup())
                    .and(self.loaded(Ok(combo), cx.world()))
            },
        }
    }

    /// Load the next combo, ending the race if one is running. The lobby that
    /// follows waits for it.
    fn rotate_now(&mut self, world: &World) -> Effects<RaceDirectorMsg> {
        self.end_session_for_setup().and(self.load_next(world))
    }

    /// Leave [`Phase::InSession`] before sending /end so the interrupted
    /// session does not count toward [`Combo::races`].
    fn end_session_for_setup(&mut self) -> Effects<RaceDirectorMsg> {
        if !matches!(self.phase, Phase::InSession(_)) {
            return Effects::none();
        }
        self.phase = Phase::EndingSession;
        Effects::new().cancel(Warmup).packet(Mst::new("/end"))
    }

    /// Configure a known lobby, even if there are no players.
    fn reconcile_lobby(&mut self, world: &World) -> Option<Effects<RaceDirectorMsg>> {
        let track = world.lobby_track()?;
        if !matches!(self.phase, Phase::SettingUp(_)) {
            self.phase = Phase::SettingUp(SetupStep::Idle);
        }
        Some(self.set_up(world, track))
    }

    /// End an occupied session that started before the director was ready.
    fn take_over(&mut self, world: &World) -> Option<Effects<RaceDirectorMsg>> {
        if self.configured
            || matches!(self.phase, Phase::InSession(_) | Phase::EndingSession)
            || world.session().is_none()
            || world.connection_count() == 0
        {
            return None;
        }
        tracing::info!("taking over mid-session, ending it to set up");
        let cancel = self.cancel_layout_setup();
        self.phase = Phase::EndingSession;
        Some(cancel.packet(Mst::new("/end")))
    }

    /// Advance the round after the world has handled a packet.
    fn on_world(&mut self, event: &WorldEvent, cx: &Context<'_>) -> Effects<RaceDirectorMsg> {
        let world = cx.world();
        match event {
            // Any source counts: our setup, an admin's `/restart`, another
            // service. A mid-race `/restart` arrives as `SessionEnded` then
            // `SessionStarted`, so one round ends and the next starts.
            WorldEvent::SessionStarted(started)
                if matches!(
                    self.phase,
                    Phase::Waiting
                        | Phase::SettingUp(_)
                        | Phase::InSession(SessionProgress::StartingRace)
                ) && self.configured
                    && world.connection_count() > 0 =>
            {
                return self.start_session(started.kind, cx);
            },
            WorldEvent::SessionEnded(_)
                if matches!(
                    self.phase,
                    Phase::InSession(SessionProgress::WarmupUntil(_))
                ) =>
            {
                self.phase = Phase::Waiting;
                return Effects::new().cancel(Warmup);
            },
            WorldEvent::SessionEnded(_)
                if matches!(self.phase, Phase::InSession(SessionProgress::StartingRace)) =>
            {
                // Wait for the race's SessionStarted or a return to the lobby.
                return Effects::none();
            },
            WorldEvent::SessionEnded(_) if matches!(self.phase, Phase::InSession(_)) => {
                tracing::info!("session ended");
                self.phase = Phase::Waiting;
                return self.count_session_end(world);
            },
            WorldEvent::SessionEnded(_) if matches!(self.phase, Phase::EndingSession) => {
                self.phase = Phase::Waiting;
            },
            WorldEvent::Disconnected(_)
                if matches!(self.phase, Phase::InSession(_)) && world.connection_count() == 0 =>
            {
                tracing::info!("everyone left, waiting for players");
                if matches!(self.phase, Phase::InSession(SessionProgress::StartingRace)) {
                    self.configured = false;
                }
                self.phase = Phase::Waiting;
                return Effects::new().cancel(Warmup).packet(Mst::new("/end"));
            },
            WorldEvent::LobbyEntered(_) | WorldEvent::TrackChanged(_) => {
                if world.lobby_track().is_some()
                    && matches!(self.phase, Phase::InSession(SessionProgress::StartingRace))
                {
                    self.configured = false;
                }
                if let Some(effects) = self.reconcile_lobby(world) {
                    return effects;
                }
            },
            WorldEvent::LobbyReady(_) => {
                let message = if self.loading_combo || self.current.is_none() {
                    LOADING
                } else if self.configured {
                    self.ready_message()
                } else {
                    return Effects::none();
                };
                return Effects::new().message(message, ConnectionId::ALL);
            },
            _ => {},
        }

        self.take_over(world).unwrap_or_default()
    }
}

impl RaceDirector {
    /// Advance by one input. The host calls this before any service sees it.
    pub(crate) fn update(
        &mut self,
        input: Input<RaceDirectorMsg>,
        cx: &Context<'_>,
    ) -> Effects<RaceDirectorMsg> {
        let world = cx.world();
        match input {
            Input::Started => {
                let effects = self.load_next(world);
                effects.and(
                    self.reconcile_lobby(world)
                        .or_else(|| self.take_over(world))
                        .unwrap_or_default(),
                )
            },
            Input::Msg(RaceDirectorMsg(DirectorMsg::Loaded(result))) => self.loaded(result, world),
            Input::Msg(RaceDirectorMsg(DirectorMsg::GraceUp)) => {
                if matches!(self.phase, Phase::InSession(SessionProgress::GraceUntil(_))) {
                    self.move_on()
                } else {
                    Effects::none()
                }
            },
            Input::Msg(RaceDirectorMsg(DirectorMsg::WarmupElapsed)) => {
                if matches!(
                    self.phase,
                    Phase::InSession(SessionProgress::WarmupUntil(_))
                ) {
                    self.finish_warmup()
                } else {
                    Effects::none()
                }
            },
            Input::Msg(RaceDirectorMsg(DirectorMsg::SetupDone)) => self.on_setup_done(world),
            input => {
                // A raw Rst must wait for SessionStarted before triggering takeover.
                let effects = match input.world() {
                    Some(event) => self.on_world(event, cx),
                    None => Effects::none(),
                };
                effects
                    .and(self.restrict_new_connection(&input))
                    .and(self.spec_join_during_setup(&input, world))
                    .and(self.watch_finish(&input, cx))
                    .and(self.handicap_mod_join(&input))
            },
        }
    }
}
