//! Setting up the lobby for a [`Combo`]: track, race settings, time of day,
//! cars and layout.

use std::time::Duration;

use insim::{
    Packet,
    core::{object::ObjectInfo, track::Track, vehicle::Vehicle},
    identifiers::ConnectionId,
    insim::{
        Axi, Axm, Hcp, Mal, Mso, MsoUserType, Mst, PlayerHandicap, PlayerHandicapFlags, Plc,
        PlcAllowedCarsSet, Plh, PmoAction, PmoFlags, RaceLaps, Tiny, TinyType,
    },
    net::Policy,
};

use super::{
    Combo, ComboVehicle, DirectorMsg, Layout, Phase, RaceDirector, RaceDirectorMsg, SetupStep,
};
use crate::{
    commands::time::TimeOfDay,
    kitcar::{Effects, Input, TaskContext},
    world::{World, WorldEvent},
};

/// How long to wait for LFS to finish loading a track (`Track loaded (<TRACK>)`)
/// after `/track` before sending `/axclear` anyway.
const TRACK_LOAD_TIMEOUT: Duration = Duration::from_secs(30);

/// How long to wait for `/axclear` (or the `Tiny::Axi` probe) before
/// proceeding anyway. `/axclear` is normally fast (<1s).
const LAYOUT_CLEAR_TIMEOUT: Duration = Duration::from_secs(10);

/// How long to wait for `/axload` to confirm via `Track loaded (<TRACK>)`
/// before finishing setup anyway. Large layouts can take 30s+ to load.
const LAYOUT_LOAD_TIMEOUT: Duration = Duration::from_secs(180);

/// How often to re-probe with `Tiny::Axi` while waiting for `/axclear` to settle.
const LAYOUT_PROBE_INTERVAL: Duration = Duration::from_secs(2);

/// Maximum number of retries if LFS reports `"Host is loading track"`.
const MAX_LAYOUT_RETRIES: u8 = 2;

/// Key for the spawned layout-setup task, so it can be cancelled on interrupt.
#[derive(Debug, PartialEq)]
struct SetupTask;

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

/// Maximum non-NUL byte length of `Axi::lname` on the wire (`char LName[32]`).
const AXI_LNAME_MAX_LEN: usize = 31;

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

/// Wait for LFS's `"Track loaded ("` system message so subsequent `/axclear`
/// and `/axload` commands are not rejected with `"Host is loading track"`.
async fn wait_for_track_loaded(sender: &TaskContext, timeout: Duration) {
    let Ok(mut tap) = sender
        .tap(|p| is_system_mso(p, "Track loaded ("), Policy::Once)
        .await
    else {
        return;
    };
    if tokio::time::timeout(timeout, tap.recv()).await.is_err() {
        tracing::warn!("timed out waiting for Track loaded, proceeding");
    }
}

/// Send `/axclear` and wait for `Tiny::Axc` or an empty `Axi` reply (retrying
/// after `"Track loaded ("` if LFS replies `"Host is loading track"`).
async fn clear_layout(sender: &TaskContext, track: Track) {
    for attempt in 0..=MAX_LAYOUT_RETRIES {
        let Ok(mut tap) = sender
            .tap(
                |p| {
                    matches!(
                        p,
                        Packet::Tiny(Tiny {
                            subt: TinyType::Axc,
                            ..
                        })
                    ) || is_system_mso(p, "Host is loading track")
                },
                Policy::Queue,
            )
            .await
        else {
            return;
        };
        if sender.send(Mst::new("/axclear")).await.is_err() {
            return;
        }

        let deadline = tokio::time::Instant::now() + LAYOUT_CLEAR_TIMEOUT;
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                tracing::warn!(%track, "timed out waiting for layout clear, proceeding");
                return;
            }
            tokio::select! {
                packet = tap.recv() => match packet {
                    Some(Packet::Tiny(Tiny { subt: TinyType::Axc, .. })) => {
                        tracing::debug!(%track, "layout cleared (Tiny::Axc)");
                        return;
                    },
                    Some(p) if is_system_mso(&p, "Host is loading track") => {
                        tracing::info!(%track, attempt, "host is still loading track while clearing, waiting");
                        break;
                    },
                    None => return,
                    _ => {},
                },
                reply = tokio::time::timeout(remaining, sender.request::<Axi>(TinyType::Axi)) => {
                    match reply {
                        Ok(Ok(axi)) if is_empty_layout(axi.lname.as_deref()) && axi.numo == 0 && axi.numcp == 0 => {
                            tracing::debug!(%track, "layout confirmed empty (Axi)");
                            return;
                        },
                        Ok(Ok(axi)) => {
                            tracing::debug!(%track, lname = ?axi.lname, numo = axi.numo, "layout not cleared yet");
                            let wait = LAYOUT_PROBE_INTERVAL.min(
                                deadline.saturating_duration_since(tokio::time::Instant::now())
                            );
                            tokio::select! {
                                packet = tap.recv() => match packet {
                                    Some(Packet::Tiny(Tiny { subt: TinyType::Axc, .. })) => return,
                                    Some(p) if is_system_mso(&p, "Host is loading track") => break,
                                    None => return,
                                    _ => {},
                                },
                                () = tokio::time::sleep(wait) => {},
                            }
                        },
                        Ok(Err(_)) => return,
                        Err(_) => {
                            tracing::warn!(%track, "timed out waiting for layout clear, proceeding");
                            return;
                        },
                    }
                },
            }
        }
        drop(tap);
        wait_for_track_loaded(sender, TRACK_LOAD_TIMEOUT).await;
    }
}

/// Send `/axload <name>` and wait for LFS's `"Track loaded (<TRACK>)"` system
/// message (not `Axi`, which updates with partial `numo` while still loading).
async fn load_layout(sender: &TaskContext, track: Track, name: &str) {
    let loaded_marker = format!("Track loaded ({})", track.code());
    for attempt in 0..=MAX_LAYOUT_RETRIES {
        tracing::info!(%track, layout = %name, "loading layout");
        let marker = loaded_marker.clone();
        let Ok(mut tap) = sender
            .tap(
                move |p| is_system_mso(p, &marker) || is_system_mso(p, "Host is loading track"),
                Policy::Queue,
            )
            .await
        else {
            return;
        };
        if sender
            .send(Mst::new(format!("/axload {name}")))
            .await
            .is_err()
        {
            return;
        }

        match tokio::time::timeout(LAYOUT_LOAD_TIMEOUT, tap.recv()).await {
            Ok(Some(p)) if is_system_mso(&p, "Host is loading track") => {
                tracing::info!(%track, layout = %name, attempt, "host is loading track during /axload, waiting");
                drop(tap);
                wait_for_track_loaded(sender, TRACK_LOAD_TIMEOUT).await;
                clear_layout(sender, track).await;
            },
            Ok(Some(_)) => return,
            Ok(None) => return,
            Err(_) => {
                tracing::warn!(%track, layout = %name, "timed out waiting for layout load, continuing");
                return;
            },
        }
    }
}

async fn send_objects(sender: &TaskContext, track: Track, objects: &[ObjectInfo]) {
    tracing::info!(%track, objects = objects.len(), "sending layout objects");
    let chunks = objects.chunks(60);
    let last = chunks.len().saturating_sub(1);
    for (index, chunk) in chunks.enumerate() {
        let packet = Axm {
            ucid: ConnectionId::LOCAL,
            flags: if index == last {
                PmoFlags::FILE_END
            } else {
                PmoFlags::empty()
            },
            action: PmoAction::AddObjects(chunk.to_vec()),
            ..Default::default()
        };
        if sender.send(packet).await.is_err() {
            return;
        }
    }
}

/// Sequence track-load settling, `/axclear`, and `/axload` / `Axm` off the
/// dispatch loop using `TaskContext::tap` and `TaskContext::request`.
async fn run_layout_setup(
    sender: TaskContext,
    combo: Combo,
    just_changed_track: bool,
) -> RaceDirectorMsg {
    if just_changed_track {
        wait_for_track_loaded(&sender, TRACK_LOAD_TIMEOUT).await;
        if let Some(Layout::Axload(name)) = &combo.layout
            && let Ok(Ok(axi)) =
                tokio::time::timeout(Duration::from_secs(2), sender.request::<Axi>(TinyType::Axi))
                    .await
            && layout_matches(combo.track, axi.lname.as_deref(), name)
        {
            tracing::info!(
                track = %combo.track,
                layout = %name,
                "desired layout already autoloaded, skipping reload"
            );
            return RaceDirectorMsg(DirectorMsg::SetupDone);
        }
    }

    clear_layout(&sender, combo.track).await;

    match &combo.layout {
        None => {},
        Some(Layout::Axload(name)) => load_layout(&sender, combo.track, name).await,
        Some(Layout::Objects(objects)) => send_objects(&sender, combo.track, objects).await,
    }

    RaceDirectorMsg(DirectorMsg::SetupDone)
}

impl RaceDirector {
    /// Cancel any in-flight track/layout setup task.
    pub(super) fn cancel_layout_setup(&mut self) -> Effects<RaceDirectorMsg> {
        if let Phase::SettingUp(step) = &mut self.phase
            && matches!(std::mem::take(step), SetupStep::LoadingLayout { .. })
        {
            Effects::new().cancel(SetupTask)
        } else {
            Effects::none()
        }
    }

    /// Handle completion of the spawned layout-setup task.
    pub(super) fn on_setup_done(&mut self, world: &World) -> Effects<RaceDirectorMsg> {
        let Phase::SettingUp(SetupStep::LoadingLayout { pending_next }) = &mut self.phase else {
            return Effects::none();
        };
        let next = pending_next.take();
        self.phase = Phase::SettingUp(SetupStep::Idle);
        if let Some(next) = next {
            self.select_combo(*next);
            return self.reconcile_lobby(world).unwrap_or_default();
        }
        if world.lobby_track().is_none() {
            return Effects::none();
        }
        match self.current.clone() {
            Some(combo) => self.finish_setup(combo),
            None => Effects::none(),
        }
    }

    /// Mark lobby setup complete, apply car restrictions/handicaps in sync
    /// with `status().combo`, and prompt players for `/ready`.
    fn finish_setup(&mut self, combo: Combo) -> Effects<RaceDirectorMsg> {
        tracing::info!(
            track = %combo.track,
            layout = ?combo.layout,
            "lobby set up, waiting for /ready"
        );
        let effects = Effects::new()
            .packets(restrict_everyone(&combo.vehicles))
            .message(self.ready_message(), ConnectionId::ALL);
        self.configured = true;
        self.set_up = Some(combo);
        effects
    }

    /// Advance lobby setup once the combo and any pending track change are ready.
    pub(super) fn set_up(&mut self, world: &World, track: Track) -> Effects<RaceDirectorMsg> {
        if self.loading_combo
            || self.configured
            || matches!(self.phase, Phase::SettingUp(SetupStep::ChangingTrack { from }) if from == track)
        {
            return Effects::none();
        }
        let Some(combo) = &self.current else {
            return Effects::none();
        };
        if track == combo.track
            && matches!(
                self.phase,
                Phase::SettingUp(SetupStep::LoadingLayout { .. })
            )
        {
            return Effects::none();
        }
        let time = (!combo.time.is_empty()).then(|| combo.time[self.rng.usize(..combo.time.len())]);
        if track != combo.track {
            let target = combo.track;
            tracing::info!(
                track = %target,
                layout = ?combo.layout,
                "changing track"
            );
            let cancel = self.cancel_layout_setup();
            self.phase = Phase::SettingUp(SetupStep::ChangingTrack { from: track });
            return cancel
                .packet(Mst::new("/clear"))
                .packet(Mst::new(format!("/track {target}")));
        }

        let just_changed_track = matches!(
            self.phase,
            Phase::SettingUp(SetupStep::ChangingTrack { .. })
        );
        self.phase = Phase::SettingUp(SetupStep::Idle);
        tracing::info!(
            track = %combo.track,
            layout = ?combo.layout,
            "configuring lobby"
        );
        if let Some(time) = time {
            tracing::info!(track = %combo.track, ?time, "time of day");
        }
        let laps = if self.warmup.is_some() {
            RaceLaps::Practice
        } else {
            combo.laps
        };
        let effects = Effects::new()
            .packet(Mst::new("/clear"))
            .packet(Mst::new(laps.to_command()))
            .packet(Mst::new(format!("/wind {}", combo.wind)))
            .packet(Mst::new(combo.start.to_command()))
            .packet(Mst::new(if combo.pit_stop_required() {
                "/mustpit yes"
            } else {
                "/mustpit no"
            }))
            .packets(time.iter().flat_map(TimeOfDay::to_commands).map(Mst::new));

        match &combo.layout {
            None if !(just_changed_track && combo.track.is_open())
                && is_empty_layout(world.layout()) =>
            {
                effects
                    .packet(Mst::new("/axclear"))
                    .and(self.finish_setup(combo.clone()))
            },
            Some(Layout::Axload(name))
                if !just_changed_track && layout_matches(combo.track, world.layout(), name) =>
            {
                tracing::info!(
                    track = %combo.track,
                    layout = %name,
                    "layout already loaded, skipping reload"
                );
                effects.and(self.finish_setup(combo.clone()))
            },
            _ => {
                let effects = if combo.layout.is_some() {
                    effects.message(
                        "^3Setting up - loading layout, please wait...",
                        ConnectionId::ALL,
                    )
                } else {
                    effects
                };
                self.phase = Phase::SettingUp(SetupStep::LoadingLayout { pending_next: None });
                let combo = combo.clone();
                effects.keyed_task(SetupTask, move |cx| {
                    run_layout_setup(cx, combo, just_changed_track)
                })
            },
        }
    }

    /// `Plc` broadcasts only reach connections already on the server.
    pub(super) fn restrict_new_connection(
        &self,
        input: &Input<RaceDirectorMsg>,
    ) -> Effects<RaceDirectorMsg> {
        if let (Some(WorldEvent::Connected(joined)), Some(combo)) = (input.world(), &self.set_up)
            && !joined.existing
            && !joined.info.ucid.local()
        {
            return Effects::new().packet(car_restrictions(&combo.vehicles, joined.info.ucid));
        }
        Effects::none()
    }

    /// Spectate any player who joins the grid while lobby setup is still in
    /// progress, so they cannot type `/ready` before the track/layout is ready.
    pub(super) fn spec_join_during_setup(
        &self,
        input: &Input<RaceDirectorMsg>,
        world: &World,
    ) -> Effects<RaceDirectorMsg> {
        if !matches!(self.phase, Phase::SettingUp(_))
            || self.configured
            || world.lobby_track().is_none()
        {
            return Effects::none();
        }
        let Some(WorldEvent::PlayerJoined(joined)) = input.world() else {
            return Effects::none();
        };
        let Some(conn) = world.connection(joined.info.ucid) else {
            return Effects::none();
        };
        Effects::new()
            .packet(conn.spec())
            .message("^3Setting up - please wait...", joined.info.ucid)
    }

    /// Apply a mod vehicle's configured handicap via `Plh` when a player joins
    /// the track. Standard cars are handled server-wide by `Hcp` during setup,
    /// which LFS does not support for mods.
    pub(super) fn handicap_mod_join<M: Send + 'static>(&self, input: &Input<M>) -> Effects<M> {
        let Some(WorldEvent::PlayerJoined(joined)) = input.world() else {
            return Effects::none();
        };
        if !matches!(joined.info.vehicle, Vehicle::Mod(_)) {
            return Effects::none();
        }
        let Some(handicap) = self
            .set_up
            .as_ref()
            .and_then(|combo| combo.handicap_for(joined.info.vehicle))
        else {
            return Effects::none();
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
            return Effects::none();
        }
        Effects::new().packet(Plh {
            hcaps: vec![PlayerHandicap {
                plid: joined.info.plid,
                flags,
                h_mass,
                h_tres,
            }],
            ..Default::default()
        })
    }
}

fn car_restrictions(vehicles: &[ComboVehicle], ucid: ConnectionId) -> Plc {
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
/// everything with no handicaps if empty. Standard cars go in a `Plc` to every
/// connection and their handicaps in `Hcp`; mods go in a server-wide `Mal` (mod
/// handicaps are applied per player via `Plh` on join). An empty `Mal` allows
/// any mod, so a list of only standard cars turns mods off with `/allowmods no`
/// instead. Every `Mal` goes with `/unapproved yes`: the list is the authority,
/// whether or not LFS has approved the mods on it.
fn restrict_everyone(vehicles: &[ComboVehicle]) -> Vec<insim::Packet> {
    let plc = car_restrictions(vehicles, ConnectionId::ALL);
    if vehicles.is_empty() {
        return vec![
            Mst::new("/allowmods yes").into(),
            Mst::new("/unapproved yes").into(),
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
        vec![Mst::new("/allowmods no").into(), plc.into(), hcp.into()]
    } else {
        vec![
            Mst::new("/allowmods yes").into(),
            Mst::new("/unapproved yes").into(),
            plc.into(),
            mods.into(),
            hcp.into(),
        ]
    }
}

#[cfg(test)]
mod tests {
    use insim::{
        Packet,
        insim::{RaceInProgress, RaceLaps, Sta},
    };

    use super::*;
    use crate::kitcar::director::{
        StartOrder,
        tests::{bl1, fe1x, feed},
    };

    /// The commands sent setting up a lobby already on `combo`'s track.
    fn set_up_commands(combo: Combo) -> Vec<String> {
        set_up_commands_with(RaceDirector::new(combo.clone()), combo)
    }

    /// Like [`set_up_commands`], with `director` already configured.
    fn set_up_commands_with(mut director: RaceDirector, combo: Combo) -> Vec<String> {
        let track = combo.track;
        let mut world = World::new();
        director.current = Some(combo);
        let lobby = Sta {
            track,
            raceinprog: RaceInProgress::No,
            ..Default::default()
        };
        feed(&mut world, &mut director, lobby.into())
    }

    #[test]
    fn sets_the_time_of_day_with_the_lobby() {
        use crate::commands::time::TimeOfDay;

        let commands = set_up_commands(Combo::untimed(fe1x()).time(TimeOfDay::fixed(17, 30)));
        let wind = commands.iter().position(|c| c.starts_with("/wind"));
        let set = commands.iter().position(|c| c == "/time set 17:30");
        let mul = commands.iter().position(|c| c == "/time mul 0");
        assert!(wind < set && set < mul && wind.is_some(), "{commands:?}");

        // Without one, the server's clock is left alone.
        let untouched = set_up_commands(Combo::untimed(fe1x()));
        assert!(
            !untouched.iter().any(|c| c.starts_with("/time")),
            "{untouched:?}"
        );
    }

    #[test]
    fn picks_one_of_several_times_each_time_a_combo_comes_up() {
        use crate::commands::time::TimeOfDay;

        let night = "/time set 00:00";
        let noon = "/time set 12:00";
        let mut seen = std::collections::HashSet::new();
        for seed in 0..20 {
            let combo =
                Combo::untimed(fe1x()).times([TimeOfDay::fixed(0, 0), TimeOfDay::fixed(12, 0)]);
            let commands = set_up_commands_with(RaceDirector::new(combo.clone()).seed(seed), combo);
            let picked: Vec<_> = commands
                .iter()
                .filter(|c| c.starts_with("/time set"))
                .collect();
            assert_eq!(picked.len(), 1, "exactly one time: {commands:?}");
            assert!(picked[0] == night || picked[0] == noon, "{picked:?}");
            let _ = seen.insert(picked[0].clone());
        }
        assert_eq!(seen.len(), 2, "both come up over 20 seeds");
    }

    /// The car restrictions sent setting up a lobby already on `combo`'s track:
    /// `/allowmods` and `/unapproved`, the `Plc`s, the `Mal`s and the `Hcp`s.
    fn restrictions(combo: Combo) -> (Vec<String>, Vec<Plc>, Vec<Mal>, Vec<Hcp>) {
        let mut world = World::new();
        let lobby = Sta {
            track: combo.track,
            raceinprog: RaceInProgress::No,
            ..Default::default()
        };
        let _ = world.apply(&lobby.into());
        let mut director = RaceDirector::new(combo.clone());
        director.current = Some(combo);
        let effects = director.reconcile_lobby(&world).expect("confirmed lobby");
        assert!(director.configured, "already on the track");
        let mut seen = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for packet in effects.packets_sent() {
            match packet {
                Packet::Mst(Mst { msg, .. })
                    if msg.starts_with("/allowmods") || msg.starts_with("/unapproved") =>
                {
                    seen.0.push(msg.clone());
                },
                Packet::Plc(plc) => seen.1.push(plc.clone()),
                Packet::Mal(mal) => seen.2.push(mal.clone()),
                Packet::Hcp(hcp) => seen.3.push(hcp.clone()),
                _ => {},
            }
        }
        seen
    }

    #[test]
    fn every_combo_states_its_cars() {
        // By default, everything: whatever the last track restricted is lifted.
        let (allowmods, plcs, mals, hcps) = restrictions(Combo::untimed(fe1x()));
        assert_eq!(allowmods, ["/allowmods yes", "/unapproved yes"]);
        let [open] = plcs.try_into().expect("one Plc");
        assert_eq!(open.ucid, ConnectionId::ALL);
        assert_eq!(open.cars, PlcAllowedCarsSet::all());
        let [any] = mals.try_into().expect("one Mal");
        assert!(any.is_empty(), "an empty Mal allows any mod");
        let [cleared] = hcps.try_into().expect("one Hcp");
        assert!(
            cleared.info.iter().all(|c| c.h_mass == 0 && c.h_tres == 0),
            "default combo clears car handicaps"
        );

        // Standard cars only: those, and no mods at all.
        let rallycross = Combo::untimed(bl1()).vehicles([Vehicle::Uf1, Vehicle::Xfr]);
        let (allowmods, plcs, mals, hcps) = restrictions(rallycross);
        // No mod list, so nothing to say about unapproved mods.
        assert_eq!(allowmods, ["/allowmods no"]);
        let [narrow] = plcs.try_into().expect("one Plc");
        assert!(narrow.cars.contains(&Vehicle::Uf1) && narrow.cars.contains(&Vehicle::Xfr));
        assert!(!narrow.cars.contains(&Vehicle::Fxo));
        assert!(mals.is_empty(), "{mals:?}");
        assert_eq!(hcps.len(), 1);

        // A mod in the list: mods on, just that one.
        let modded = Combo::untimed(bl1()).vehicles([Vehicle::Uf1, Vehicle::Mod(0x1D_FF72)]);
        let (allowmods, plcs, mals, hcps) = restrictions(modded);
        assert_eq!(allowmods, ["/allowmods yes", "/unapproved yes"]);
        let [cars] = plcs.try_into().expect("one Plc");
        assert!(cars.cars.contains(&Vehicle::Uf1) && !cars.cars.contains(&Vehicle::Xfr));
        let [mods] = mals.try_into().expect("one Mal");
        assert!(mods.contains(&Vehicle::Mod(0x1D_FF72)));
        assert_eq!(mods.iter().count(), 1);
        assert_eq!(hcps.len(), 1);
    }

    #[test]
    fn standard_vehicle_handicaps_are_sent_in_hcp() {
        let combo = Combo::untimed(bl1())
            .vehicle(Vehicle::Uf1)
            .vehicle(
                ComboVehicle::new(Vehicle::Xfr)
                    .mass(50)
                    .intake_restriction(20),
            )
            .vehicle(
                ComboVehicle::new(Vehicle::Fzr)
                    .mass(250)
                    .intake_restriction(80),
            );

        let (_, _, _, hcps) = restrictions(combo);
        let [hcp] = hcps.try_into().expect("one Hcp");

        let uf1 = hcp.get(Vehicle::Uf1).unwrap();
        assert_eq!((uf1.h_mass, uf1.h_tres), (0, 0));

        let xfr = hcp.get(Vehicle::Xfr).unwrap();
        assert_eq!((xfr.h_mass, xfr.h_tres), (50, 20));

        // Out-of-range values are clamped to LFS limits.
        let fzr = hcp.get(Vehicle::Fzr).unwrap();
        assert_eq!((fzr.h_mass, fzr.h_tres), (200, 50));
    }

    #[test]
    fn mod_vehicle_handicaps_are_sent_in_plh_on_join() {
        use std::time::Instant;

        use insim::{identifiers::PlayerId, insim::Npl};

        use crate::kitcar::{Context, director::Handicap};

        let mod_both = Vehicle::Mod(0x1D_FF72);
        let mod_mass = Vehicle::Mod(0x2A_1100);
        let mod_plain = Vehicle::Mod(0x3B_2200);
        let combo = Combo::untimed(bl1())
            .vehicle(ComboVehicle::new(Vehicle::Xfr).mass(40))
            .vehicle(ComboVehicle::new(mod_both).handicap(Handicap::new(250, 60)))
            .vehicle(ComboVehicle::new(mod_mass).mass(75))
            .vehicle(mod_plain);

        let mut world = World::new();
        let mut director = RaceDirector::new(combo.clone());
        director.current = Some(combo.clone());
        let lobby = Sta {
            track: bl1(),
            raceinprog: RaceInProgress::No,
            ..Default::default()
        };
        let _ = world.apply(&lobby.into());
        let _ = director.reconcile_lobby(&world);
        assert!(director.set_up.is_some());

        let mut join = |plid: u8, vehicle: Vehicle| -> Vec<Plh> {
            let npl = Packet::Npl(Npl {
                plid: PlayerId(plid),
                ucid: ConnectionId(1),
                cname: vehicle,
                nump: 1,
                ..Default::default()
            });
            let events = world.apply(&npl);
            let cx = Context::new(&world, Instant::now());
            let mut plhs = Vec::new();
            for event in events {
                let effects = director.update(Input::World(event), &cx);
                for packet in effects.packets_sent() {
                    if let Packet::Plh(plh) = packet {
                        plhs.push(plh.clone());
                    }
                }
            }
            plhs
        };

        // Mod with both mass and intake restriction (clamped).
        let [plh] = join(1, mod_both).try_into().expect("one Plh");
        assert_eq!(plh.hcaps.len(), 1);
        assert_eq!(plh.hcaps[0].plid, PlayerId(1));
        assert_eq!(
            plh.hcaps[0].flags,
            PlayerHandicapFlags::MASS | PlayerHandicapFlags::TRES
        );
        assert_eq!(plh.hcaps[0].h_mass, 200);
        assert_eq!(plh.hcaps[0].h_tres, 50);

        // Mod with mass only: only MASS flag set.
        let [plh] = join(2, mod_mass).try_into().expect("one Plh");
        assert_eq!(plh.hcaps[0].plid, PlayerId(2));
        assert_eq!(plh.hcaps[0].flags, PlayerHandicapFlags::MASS);
        assert_eq!(plh.hcaps[0].h_mass, 75);
        assert_eq!(plh.hcaps[0].h_tres, 0);

        // Unhandicapped mod and standard car: no Plh.
        assert!(join(3, mod_plain).is_empty());
        assert!(join(4, Vehicle::Xfr).is_empty());
    }

    #[test]
    fn a_pit_stop_is_only_required_where_there_is_room_for_one() {
        let asking = |laps| {
            Combo::untimed(fe1x())
                .laps(laps)
                .must_pit(true)
                .pit_stop_required()
        };
        assert!(!asking(RaceLaps::Untimed));
        assert!(!asking(RaceLaps::Practice));
        assert!(!asking(RaceLaps::Laps(1)));
        assert!(asking(RaceLaps::Laps(2)));
        assert!(asking(RaceLaps::Hours(1)));
        // Never when not asked for.
        assert!(
            !Combo::untimed(fe1x())
                .laps(RaceLaps::Laps(5))
                .pit_stop_required()
        );

        // An untimed combo that asks still sends "no".
        let untimed = set_up_commands(Combo::untimed(fe1x()).must_pit(true));
        assert!(untimed.iter().any(|c| c == "/mustpit no"), "{untimed:?}");
    }

    #[test]
    fn every_combo_restates_its_race_settings() {
        // Defaults are sent too, so nothing carries over from the last track.
        let plain = set_up_commands(Combo::untimed(fe1x()));
        for want in ["/start finish", "/mustpit no"] {
            assert!(plain.iter().any(|c| c == want), "{want}: {plain:?}");
        }
        let set = set_up_commands(
            Combo::untimed(fe1x())
                .laps(RaceLaps::Laps(5))
                .start(StartOrder::Reverse)
                .must_pit(true),
        );
        for want in ["/start reverse", "/mustpit yes"] {
            assert!(set.iter().any(|c| c == want), "{want}: {set:?}");
        }
    }

    #[test]
    fn layout_matches_bare_and_track_prefixed_names() {
        let ky1x: Track = "KY1X".parse().unwrap();
        let target = "Lake Kyoto Loop V1.1";

        assert!(layout_matches(ky1x, Some(target), target));
        assert!(layout_matches(
            ky1x,
            Some("KY1X_Lake Kyoto Loop V1.1"),
            target
        ));
        assert!(layout_matches(
            ky1x,
            Some("ky1x_lake kyoto loop v1.1"),
            target
        ));
        assert!(layout_matches(
            ky1x,
            Some(target),
            "KY1X_Lake Kyoto Loop V1.1"
        ));

        // 31-byte wire truncation (including `<TRACK>_` prefix).
        let long = "Very Long Layout Name Indeed V2";
        assert!(layout_matches(
            ky1x,
            Some("KY1X_Very Long Layout Name Inde"),
            long
        ));
        assert!(!layout_matches(ky1x, Some("Mini"), "Mini Oval"));

        assert!(!layout_matches(ky1x, None, target));
        assert!(!layout_matches(ky1x, Some(""), target));
        assert!(!layout_matches(ky1x, Some("KY1X_Mini Oval"), target));
        assert!(!layout_matches(
            ky1x,
            Some("WE2X_Lake Kyoto Loop V1.1"),
            target
        ));
    }
}
