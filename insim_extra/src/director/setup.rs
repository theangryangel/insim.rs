//! Sans-IO lobby setup state machine: track changes, race settings, time of
//! day, vehicle restrictions/handicaps, and layout clearing/loading.

use std::time::{Duration, Instant};

use insim::{
    Packet,
    core::{object::ObjectInfo, track::Track, vehicle::Vehicle},
    identifiers::{ConnectionId, RequestId},
    insim::{
        Axm, Hcp, Mal, Mso, MsoUserType, Mst, PlayerHandicap, PlayerHandicapFlags, Plc,
        PlcAllowedCarsSet, Plh, PmoAction, PmoFlags, SmallType, Tiny, TinyType,
    },
};

use super::{
    AllowedVehicle, Director, DirectorConfig, DirectorEvent, DirectorOutput, Layout, Ready, State,
};
use crate::{
    commands::{self, time::TimeOfDay},
    world::{World, WorldEvent},
};

/// How long to wait for LFS to finish loading a track (`Track loaded (<TRACK>)`)
/// after `/track` before sending `/axclear` anyway.
pub(super) const TRACK_LOAD_TIMEOUT: Duration = Duration::from_secs(30);

/// How long to wait for `Tiny::Axi` after `/track` to check whether LFS
/// autoloaded the desired layout.
pub(super) const AUTOLOAD_PROBE_TIMEOUT: Duration = Duration::from_secs(2);

/// How long to wait for `/axclear` (or an empty `Axi` reply) before proceeding
/// anyway. `/axclear` is normally fast (<1s).
pub(super) const LAYOUT_CLEAR_TIMEOUT: Duration = Duration::from_secs(10);

/// How long to wait for `/axload` to confirm via `Track loaded (<TRACK>)`
/// before finishing setup anyway. Large layouts can take 30s+ to load.
pub(super) const LAYOUT_LOAD_TIMEOUT: Duration = Duration::from_secs(180);

/// How often to re-probe with `Tiny::Axi` while waiting for `/axclear` to settle.
pub(super) const LAYOUT_PROBE_INTERVAL: Duration = Duration::from_secs(2);

/// Maximum number of retries if LFS reports `"Host is loading track"`.
pub(super) const MAX_LAYOUT_RETRIES: u8 = 2;

/// Non-zero `ReqI` used for `Tiny::Axi` layout probes.
const AXI_REQI: RequestId = RequestId(1);

/// Maximum non-NUL byte length of `Axi::lname` on the wire (`char LName[32]`).
const AXI_LNAME_MAX_LEN: usize = 31;

#[derive(Debug)]
pub(super) enum SetupStep {
    /// Sent `/track` from `from`; waiting for the lobby track to change.
    ChangingTrack { from: Track },
    /// Waiting for LFS's `"Track loaded ("` system message before `then`.
    WaitingTrackLoaded {
        then: AfterTrackLoaded,
        deadline: Instant,
    },
    /// Probing `Axi` after `/track` to see if LFS autoloaded the desired layout.
    ProbingAutoload { deadline: Instant },
    /// Sent `/axclear`; waiting for `Tiny::Axc` or an empty `Axi`.
    ClearingLayout {
        attempts_left: u8,
        load_attempts_left: u8,
        deadline: Instant,
        next_probe: Instant,
    },
    /// Sent `/axload`; waiting for `"Track loaded (<TRACK>)"`.
    LoadingLayout {
        track: Track,
        attempts_left: u8,
        deadline: Instant,
    },
}

#[derive(Debug, Clone, Copy)]
pub(super) enum AfterTrackLoaded {
    StartLayout,
    RetryClear {
        attempts_left: u8,
        load_attempts_left: u8,
    },
    ClearThenRetryLoad {
        attempts_left: u8,
    },
}

impl SetupStep {
    pub(super) fn next_deadline(&self) -> Option<Instant> {
        match *self {
            Self::ChangingTrack { .. } => None,
            Self::WaitingTrackLoaded { deadline, .. }
            | Self::ProbingAutoload { deadline }
            | Self::LoadingLayout { deadline, .. } => Some(deadline),
            Self::ClearingLayout {
                deadline,
                next_probe,
                ..
            } => Some(deadline.min(next_probe)),
        }
    }
}

fn is_empty_layout(name: Option<&str>) -> bool {
    name.is_none_or(str::is_empty)
}

/// Strip a leading `<TRACK>_` prefix (case-insensitive) that LFS includes in
/// `Axi::lname` (e.g. `"KY1X_Lake Kyoto Loop V1.1"` -> `"Lake Kyoto Loop V1.1"`).
fn strip_track_prefix(name: &str, track: Track) -> &str {
    let code = track.code();
    if name.len() > code.len()
        && name.as_bytes()[code.len()] == b'_'
        && name[..code.len()].eq_ignore_ascii_case(code)
    {
        &name[code.len() + 1..]
    } else {
        name
    }
}

pub(super) fn layout_matches(track: Track, actual: Option<&str>, expected: &str) -> bool {
    let Some(actual) = actual.filter(|s| !s.is_empty()) else {
        return false;
    };
    let actual_bare = strip_track_prefix(actual, track);
    let expected_bare = strip_track_prefix(expected, track);
    if actual_bare.eq_ignore_ascii_case(expected_bare) {
        return true;
    }
    // LFS truncates `Axi::lname` to 31 bytes (including any `<TRACK>_` prefix).
    actual.len() >= AXI_LNAME_MAX_LEN
        && expected_bare.len() > actual_bare.len()
        && expected_bare
            .get(..actual_bare.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(actual_bare))
}

fn is_system_mso(packet: &Packet, needle: &str) -> bool {
    matches!(
        packet,
        Packet::Mso(Mso {
            usertype: MsoUserType::System,
            msg,
            ..
        }) if msg.contains(needle)
    )
}

fn axi_probe() -> Packet {
    Tiny {
        reqi: AXI_REQI,
        subt: TinyType::Axi,
    }
    .into()
}

fn object_packets(objects: &[ObjectInfo]) -> Vec<Packet> {
    let chunks = objects.chunks(60);
    let last = chunks.len().saturating_sub(1);
    chunks
        .enumerate()
        .map(|(index, chunk)| {
            Axm {
                ucid: ConnectionId::LOCAL,
                flags: if index == last {
                    PmoFlags::FILE_END
                } else {
                    PmoFlags::empty()
                },
                action: PmoAction::AddObjects(chunk.to_vec()),
                ..Default::default()
            }
            .into()
        })
        .collect()
}

impl Director {
    /// Mark lobby setup complete, apply car restrictions/handicaps in sync
    /// with `status().config`, and emit [`DirectorEvent::Ready`].
    pub(super) fn finish_setup(&mut self, config: DirectorConfig, out: &mut DirectorOutput) {
        tracing::info!(
            track = %config.track,
            layout = ?config.layout,
            "lobby set up, waiting for /ready"
        );
        out.packets.extend(restrict_everyone(&config.vehicles));
        self.configured = true;
        self.set_up = Some(config);
        self.state = State::Ready;
        let next = self.next_stage();
        out.events.push(DirectorEvent::Ready(Ready { next }));
    }

    /// Advance lobby setup once a config and any pending track change are ready.
    pub(super) fn set_up(
        &mut self,
        world: &World,
        track: Track,
        now: Instant,
        out: &mut DirectorOutput,
    ) {
        if self.configured
            || matches!(self.state, State::SettingUp(SetupStep::ChangingTrack { from }) if from == track)
        {
            return;
        }
        let Some(config) = self.desired.clone() else {
            return;
        };
        if track == config.track
            && matches!(
                self.state,
                State::SettingUp(
                    SetupStep::WaitingTrackLoaded { .. }
                        | SetupStep::ProbingAutoload { .. }
                        | SetupStep::ClearingLayout { .. }
                        | SetupStep::LoadingLayout { .. }
                )
            )
        {
            return;
        }
        if track != config.track {
            let target = config.track;
            tracing::info!(
                track = %target,
                layout = ?config.layout,
                "changing track"
            );
            self.pending_reconcile = false;
            self.state = State::SettingUp(SetupStep::ChangingTrack { from: track });
            out.packets.push(commands::clear().into());
            out.packets.push(commands::track(target).into());
            return;
        }

        let just_changed_track = matches!(
            self.state,
            State::SettingUp(SetupStep::ChangingTrack { .. })
        );
        self.pending_reconcile = false;
        self.state = State::Idle;
        tracing::info!(
            track = %config.track,
            layout = ?config.layout,
            "configuring lobby"
        );
        if let Some(time) = config.time {
            tracing::info!(track = %config.track, ?time, "time of day");
        }
        out.packets.push(commands::clear().into());
        let initial_laps = if self.practice_pending.is_some() {
            insim::insim::RaceLaps::Practice
        } else {
            config.laps
        };
        let initial_qual = if self.practice_pending.is_some() {
            0
        } else {
            config.qual_mins
        };
        push_session_settings(&config, initial_laps, initial_qual, out);

        match &config.layout {
            None if !(just_changed_track && config.track.is_open())
                && is_empty_layout(world.layout()) =>
            {
                out.packets.push(commands::axclear().into());
                self.finish_setup(config, out);
            },
            Some(Layout::Axload(name))
                if !just_changed_track && layout_matches(config.track, world.layout(), name) =>
            {
                tracing::info!(
                    track = %config.track,
                    layout = %name,
                    "layout already loaded, skipping reload"
                );
                self.finish_setup(config, out);
            },
            _ => {
                if just_changed_track {
                    self.state = State::SettingUp(SetupStep::WaitingTrackLoaded {
                        then: AfterTrackLoaded::StartLayout,
                        deadline: now + TRACK_LOAD_TIMEOUT,
                    });
                } else {
                    self.begin_clear_layout(MAX_LAYOUT_RETRIES, MAX_LAYOUT_RETRIES, now, out);
                }
            },
        }
    }

    /// Handle incoming packets that advance the in-flight layout setup state
    /// machine (`Mso`, `Tiny::Axc`, `Axi`).
    pub(super) fn on_setup_packet(
        &mut self,
        packet: &Packet,
        world: &World,
        now: Instant,
        out: &mut DirectorOutput,
    ) {
        let State::SettingUp(step) = &self.state else {
            return;
        };
        match *step {
            SetupStep::ChangingTrack { .. } => {},
            SetupStep::WaitingTrackLoaded { then, .. } => {
                if is_system_mso(packet, "Track loaded (") {
                    self.advance_after_track_loaded(then, world, now, out);
                }
            },
            SetupStep::ProbingAutoload { .. } => {
                if let Packet::Axi(axi) = packet {
                    if self.pending_reconcile {
                        self.reconcile_pending(world, now, out);
                        return;
                    }
                    if let Some(config) = self.desired.clone()
                        && let Some(Layout::Axload(name)) = &config.layout
                        && layout_matches(config.track, axi.lname.as_deref(), name)
                    {
                        tracing::info!(
                            track = %config.track,
                            layout = %name,
                            "desired layout already autoloaded, skipping reload"
                        );
                        self.finish_setup(config, out);
                    } else {
                        self.begin_clear_layout(MAX_LAYOUT_RETRIES, MAX_LAYOUT_RETRIES, now, out);
                    }
                }
            },
            SetupStep::ClearingLayout {
                attempts_left,
                load_attempts_left,
                ..
            } => {
                if matches!(
                    packet,
                    Packet::Tiny(Tiny {
                        subt: TinyType::Axc,
                        ..
                    })
                ) {
                    tracing::debug!("layout cleared (Tiny::Axc)");
                    self.begin_load_layout(load_attempts_left, world, now, out);
                } else if is_system_mso(packet, "Host is loading track") {
                    if attempts_left > 0 {
                        tracing::info!(
                            attempts_left,
                            "host is still loading track while clearing, waiting"
                        );
                        self.state = State::SettingUp(SetupStep::WaitingTrackLoaded {
                            then: AfterTrackLoaded::RetryClear {
                                attempts_left: attempts_left - 1,
                                load_attempts_left,
                            },
                            deadline: now + TRACK_LOAD_TIMEOUT,
                        });
                    } else {
                        self.begin_load_layout(load_attempts_left, world, now, out);
                    }
                } else if let Packet::Axi(axi) = packet
                    && is_empty_layout(axi.lname.as_deref())
                    && axi.numo == 0
                    && axi.numcp == 0
                {
                    tracing::debug!("layout confirmed empty (Axi)");
                    self.begin_load_layout(load_attempts_left, world, now, out);
                }
            },
            SetupStep::LoadingLayout {
                track,
                attempts_left,
                ..
            } => {
                let loaded_marker = format!("Track loaded ({})", track.code());
                if is_system_mso(packet, &loaded_marker) {
                    self.complete_layout_load(world, now, out);
                } else if is_system_mso(packet, "Host is loading track") {
                    if attempts_left > 0 {
                        tracing::info!(
                            %track,
                            attempts_left,
                            "host is loading track during /axload, waiting"
                        );
                        self.state = State::SettingUp(SetupStep::WaitingTrackLoaded {
                            then: AfterTrackLoaded::ClearThenRetryLoad {
                                attempts_left: attempts_left - 1,
                            },
                            deadline: now + TRACK_LOAD_TIMEOUT,
                        });
                    } else {
                        self.complete_layout_load(world, now, out);
                    }
                }
            },
        }
    }

    /// Advance layout setup timeouts and periodic `Axi` probes.
    pub(super) fn on_setup_tick(&mut self, world: &World, now: Instant, out: &mut DirectorOutput) {
        let State::SettingUp(step) = &mut self.state else {
            return;
        };
        match *step {
            SetupStep::ChangingTrack { .. } => {},
            SetupStep::WaitingTrackLoaded { then, deadline } if now >= deadline => {
                tracing::warn!("timed out waiting for Track loaded, proceeding");
                self.advance_after_track_loaded(then, world, now, out);
            },
            SetupStep::ProbingAutoload { deadline } if now >= deadline => {
                if self.pending_reconcile {
                    self.reconcile_pending(world, now, out);
                } else {
                    self.begin_clear_layout(MAX_LAYOUT_RETRIES, MAX_LAYOUT_RETRIES, now, out);
                }
            },
            SetupStep::ClearingLayout {
                load_attempts_left,
                deadline,
                next_probe,
                ..
            } => {
                if now >= deadline {
                    tracing::warn!("timed out waiting for layout clear, proceeding");
                    self.begin_load_layout(load_attempts_left, world, now, out);
                } else if now >= next_probe {
                    out.packets.push(axi_probe());
                    if let State::SettingUp(SetupStep::ClearingLayout { next_probe, .. }) =
                        &mut self.state
                    {
                        *next_probe = (now + LAYOUT_PROBE_INTERVAL).min(deadline);
                    }
                }
            },
            SetupStep::LoadingLayout { deadline, .. } if now >= deadline => {
                tracing::warn!("timed out waiting for layout load, continuing");
                self.complete_layout_load(world, now, out);
            },
            _ => {},
        }
    }

    fn advance_after_track_loaded(
        &mut self,
        then: AfterTrackLoaded,
        world: &World,
        now: Instant,
        out: &mut DirectorOutput,
    ) {
        if self.pending_reconcile {
            self.reconcile_pending(world, now, out);
            return;
        }
        match then {
            AfterTrackLoaded::StartLayout => {
                if self
                    .desired
                    .as_ref()
                    .is_some_and(|c| matches!(c.layout, Some(Layout::Axload(_))))
                {
                    out.packets.push(axi_probe());
                    self.state = State::SettingUp(SetupStep::ProbingAutoload {
                        deadline: now + AUTOLOAD_PROBE_TIMEOUT,
                    });
                } else {
                    self.begin_clear_layout(MAX_LAYOUT_RETRIES, MAX_LAYOUT_RETRIES, now, out);
                }
            },
            AfterTrackLoaded::RetryClear {
                attempts_left,
                load_attempts_left,
            } => {
                self.begin_clear_layout(attempts_left, load_attempts_left, now, out);
            },
            AfterTrackLoaded::ClearThenRetryLoad { attempts_left } => {
                self.begin_clear_layout(MAX_LAYOUT_RETRIES, attempts_left, now, out);
            },
        }
    }

    fn begin_clear_layout(
        &mut self,
        attempts_left: u8,
        load_attempts_left: u8,
        now: Instant,
        out: &mut DirectorOutput,
    ) {
        let deadline = now + LAYOUT_CLEAR_TIMEOUT;
        self.state = State::SettingUp(SetupStep::ClearingLayout {
            attempts_left,
            load_attempts_left,
            deadline,
            next_probe: (now + LAYOUT_PROBE_INTERVAL).min(deadline),
        });
        out.packets.push(commands::axclear().into());
        out.packets.push(axi_probe());
    }

    fn begin_load_layout(
        &mut self,
        attempts_left: u8,
        world: &World,
        now: Instant,
        out: &mut DirectorOutput,
    ) {
        if self.pending_reconcile {
            self.reconcile_pending(world, now, out);
            return;
        }
        let Some(config) = self.desired.clone() else {
            self.state = State::Idle;
            return;
        };
        match &config.layout {
            None => self.finish_setup(config, out),
            Some(Layout::Objects(objects)) => {
                tracing::info!(
                    track = %config.track,
                    objects = objects.len(),
                    "sending layout objects"
                );
                out.packets.extend(object_packets(objects));
                self.finish_setup(config, out);
            },
            Some(Layout::Axload(name)) => {
                tracing::info!(track = %config.track, layout = %name, "loading layout");
                out.packets.push(commands::axload(name).into());
                self.state = State::SettingUp(SetupStep::LoadingLayout {
                    track: config.track,
                    attempts_left,
                    deadline: now + LAYOUT_LOAD_TIMEOUT,
                });
            },
        }
    }

    fn complete_layout_load(&mut self, world: &World, now: Instant, out: &mut DirectorOutput) {
        if self.pending_reconcile {
            self.reconcile_pending(world, now, out);
            return;
        }
        self.state = State::Idle;
        if world.lobby_track().is_none() {
            return;
        }
        if let Some(config) = self.desired.clone() {
            self.finish_setup(config, out);
        }
    }

    fn reconcile_pending(&mut self, world: &World, now: Instant, out: &mut DirectorOutput) {
        self.pending_reconcile = false;
        self.state = State::Idle;
        if let Some(track) = world.lobby_track() {
            self.set_up(world, track, now, out);
        }
    }

    /// `Plc` broadcasts only reach connections already on the server.
    pub(super) fn restrict_new_connection(&self, event: &WorldEvent, out: &mut DirectorOutput) {
        if let (WorldEvent::Connected(joined), Some(config)) = (event, &self.set_up)
            && !joined.existing
            && !joined.info.ucid.local()
        {
            out.packets
                .push(car_restrictions(&config.vehicles, joined.info.ucid).into());
        }
    }

    /// Spectate any player who joins the grid while lobby setup is still in
    /// progress, so they cannot type `/ready` before the track/layout is ready.
    pub(super) fn spec_join_during_setup(
        &self,
        event: &WorldEvent,
        world: &World,
        out: &mut DirectorOutput,
    ) {
        if !matches!(self.state, State::SettingUp(_)) || world.lobby_track().is_none() {
            return;
        }
        let WorldEvent::PlayerJoined(joined) = event else {
            return;
        };
        let Some(conn) = world.connection(joined.info.ucid) else {
            return;
        };
        out.packets.push(conn.spec().into());
    }

    /// Apply a mod vehicle's configured handicap via `Plh` when a player joins
    /// the track. Standard cars are handled server-wide by `Hcp` during setup,
    /// which LFS does not support for mods.
    pub(super) fn handicap_mod_join(&self, event: &WorldEvent, out: &mut DirectorOutput) {
        let WorldEvent::PlayerJoined(joined) = event else {
            return;
        };
        if !matches!(joined.info.vehicle, Vehicle::Mod(_)) {
            return;
        }
        let Some(handicap) = self
            .set_up
            .as_ref()
            .and_then(|config| config.handicap_for(joined.info.vehicle))
        else {
            return;
        };
        let h_mass = handicap.clamped_mass();
        let h_tres = handicap.clamped_intake_restriction();
        let mut flags = PlayerHandicapFlags::empty();
        if h_mass > 0 {
            flags |= PlayerHandicapFlags::MASS;
        }
        if h_tres > 0 {
            flags |= PlayerHandicapFlags::TRES;
        }
        if flags.is_empty() {
            return;
        }
        out.packets.push(
            Plh {
                hcaps: vec![PlayerHandicap {
                    plid: joined.info.plid,
                    flags,
                    h_mass,
                    h_tres,
                }],
                ..Default::default()
            }
            .into(),
        );
    }
}

/// Emit session settings that apply both in the lobby and in-session before
/// `/restart`.
pub(super) fn push_session_settings(
    config: &DirectorConfig,
    laps: insim::insim::RaceLaps,
    qual_mins: u8,
    out: &mut DirectorOutput,
) {
    out.packets.push(Mst::new(laps.to_command()).into());
    out.packets.push(commands::qual(qual_mins).into());
    out.packets.push(commands::wind(config.wind).into());
    out.packets.push(config.start.to_mst().into());
    out.packets
        .push(commands::must_pit(config.pit_stop_required()).into());
    if let Some(time) = config.time {
        out.packets.extend(
            TimeOfDay::to_commands(&time)
                .into_iter()
                .map(|cmd| Mst::new(cmd).into()),
        );
    }
}

fn car_restrictions(vehicles: &[AllowedVehicle], ucid: ConnectionId) -> Plc {
    let cars = if vehicles.is_empty() {
        PlcAllowedCarsSet::all()
    } else {
        let mut cars = PlcAllowedCarsSet::default();
        for entry in vehicles {
            let _ = cars.insert(entry.vehicle);
        }
        cars
    };
    Plc {
        ucid,
        cars,
        ..Default::default()
    }
}

/// Restrict everyone to `vehicles` (and apply standard-car handicaps), or allow
/// everything with no handicaps if empty. Standard cars go in a host-wide
/// `SmallType::Alc` (so `/cars` matches and isn't left narrower by `setup.cfg`)
/// plus a `Plc` to every connection, and their handicaps in `Hcp`; mods go in a
/// server-wide `Mal` (mod handicaps are applied per player via `Plh` on join).
/// An empty `Mal` allows any mod, so a list of only standard cars turns mods
/// off with `/allowmods no` instead. Every `Mal` goes with `/unapproved yes`:
/// the list is the authority, whether or not LFS has approved the mods on it.
fn restrict_everyone(vehicles: &[AllowedVehicle]) -> Vec<Packet> {
    let plc = car_restrictions(vehicles, ConnectionId::ALL);
    // XXX: In LFS, `IS_PLC` only selects a subset of the host's `/cars`
    // (`SMALL_ALC`) mask (while `IS_MAL` ignores `/cars`). If `setup.cfg` or
    // an earlier `/cars=...` command restricted `/cars`, `Plc` alone cannot
    // re-enable standard cars, leaving players with only mods in the garage.
    // Sending `SmallType::Alc` alongside `Plc` overrides any narrower `/cars`
    // mask and keeps `/cars` accurate in the LFS server list.
    let alc: Packet = SmallType::Alc(plc.cars.clone()).into();
    if vehicles.is_empty() {
        return vec![
            commands::allow_mods(true).into(),
            commands::unapproved_mods(true).into(),
            alc,
            plc.into(),
            Mal::default().into(),
            Hcp::default().into(),
        ];
    }
    let mut mods = Mal::default();
    let mut hcp = Hcp::default();
    for entry in vehicles {
        match entry.vehicle {
            Vehicle::Mod(_) => {
                let _ = mods.insert(entry.vehicle);
            },
            _ => {
                let _ = hcp.set(
                    entry.vehicle,
                    entry.handicap.clamped_mass(),
                    entry.handicap.clamped_intake_restriction(),
                );
            },
        }
    }
    if mods.is_empty() {
        vec![
            commands::allow_mods(false).into(),
            alc,
            plc.into(),
            hcp.into(),
        ]
    } else {
        vec![
            commands::allow_mods(true).into(),
            commands::unapproved_mods(true).into(),
            alc,
            plc.into(),
            mods.into(),
            hcp.into(),
        ]
    }
}
