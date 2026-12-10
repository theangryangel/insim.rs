//! The round, rotations and auto-restart, driven input by input.

use std::time::Instant;

use insim::{
    Packet,
    core::{track::Track, vehicle::Vehicle},
    identifiers::{PlayerId, RequestId},
    insim::{Axi, Cnl, Fin, Mst, Ncn, Npl, Pll, RaceInProgress, RaceLaps, Rst, Sta, StaFlags},
};

use super::*;
use crate::{
    kitcar::{TaskContext, effects::Effect},
    timers::Job,
};

/// A director whose combo has already loaded, to test the round alone.
fn loaded(combo: Combo) -> RaceDirector {
    let mut director = RaceDirector::new(combo.clone());
    director.current = Some(combo);
    director
}

/// Apply a packet to the world, then pass it and its events on, as the host
/// does. Returns the commands sent.
pub(super) fn feed(world: &mut World, director: &mut RaceDirector, packet: Packet) -> Vec<String> {
    let events = world.apply(&packet);
    let world = &*world;
    let cx = Context::new(world, Instant::now());
    let mut commands = Vec::new();
    let inputs = std::iter::once(Input::<RaceDirectorMsg>::Packet(packet))
        .chain(events.into_iter().map(Input::World));
    for input in inputs {
        let effects = director.update(input, &cx);
        commands.extend(effects.packets_sent().filter_map(|p| match p {
            Packet::Mst(Mst { msg, .. }) => Some(msg.clone()),
            _ => None,
        }));
    }
    commands
}

#[test]
fn sets_up_in_the_lobby_then_races_and_ends_when_everyone_leaves() {
    let track: Track = "FE1X".parse().unwrap();
    let mut world = World::new();
    let mut director = loaded(Combo::untimed(track).races(1));

    // The lobby, already on the right track.
    let commands = feed(
        &mut world,
        &mut director,
        Sta {
            track,
            raceinprog: RaceInProgress::No,
            ..Default::default()
        }
        .into(),
    );
    let _ = feed(
        &mut world,
        &mut director,
        Ncn {
            ucid: ConnectionId(1),
            uname: "driver".into(),
            ..Default::default()
        }
        .into(),
    );
    assert!(commands.iter().any(|c| c == "/axclear"), "{commands:?}");
    assert!(!commands.iter().any(|c| c.starts_with("/track")));
    assert!(matches!(director.phase(), Phase::SettingUp(_)));

    // /ready starts the session.
    let _ = feed(
        &mut world,
        &mut director,
        Rst {
            track,
            ..Default::default()
        }
        .into(),
    );
    assert!(director.in_session());

    // Everyone leaves mid-race: end it.
    let commands = feed(
        &mut world,
        &mut director,
        Cnl {
            ucid: ConnectionId(1),
            ..Default::default()
        }
        .into(),
    );
    assert_eq!(commands, ["/end"]);
    assert_eq!(director.status().races, Some((0, 1)));
    assert!(matches!(director.phase(), Phase::Waiting));
    // A rotation picks the next track; once LFS is back in the lobby (after
    // the /end), setup starts even before another player joins.
    director.current = Some(Combo::untimed("BL1".parse().unwrap()));
    director.configured = false;
    let commands = feed(
        &mut world,
        &mut director,
        Sta {
            track,
            raceinprog: RaceInProgress::No,
            ..Default::default()
        }
        .into(),
    );
    let joined = feed(
        &mut world,
        &mut director,
        Ncn {
            ucid: ConnectionId(2),
            ..Default::default()
        }
        .into(),
    );
    assert_eq!(commands, ["/clear", "/track BL1"]);
    assert!(joined.is_empty());
}

#[test]
fn changes_track_first_and_waits_for_it_to_load() {
    let mut world = World::new();
    let mut director = loaded(Combo::untimed(bl1()));
    let _ = feed(
        &mut world,
        &mut director,
        Rst {
            track: as1(),
            ..Default::default()
        }
        .into(),
    );
    // This Sta emits both LobbyEntered and TrackChanged.
    let commands = feed(
        &mut world,
        &mut director,
        Sta {
            track: fe1x(),
            ..Default::default()
        }
        .into(),
    );
    let joined_commands = feed(
        &mut world,
        &mut director,
        Ncn {
            ucid: ConnectionId(1),
            ..Default::default()
        }
        .into(),
    );
    assert_eq!(commands, ["/clear", "/track BL1"]);
    assert!(joined_commands.is_empty());
    assert!(!director.status().ready);

    let configured = feed(
        &mut world,
        &mut director,
        Sta {
            track: bl1(),
            ..Default::default()
        }
        .into(),
    );
    assert!(configured.iter().any(|c| c == "/axclear"));
    assert!(director.status().ready);
}

#[test]
fn races_whoever_starts_the_session_and_restarts_end_one_round() {
    let track: Track = "FE1X".parse().unwrap();
    let mut world = World::new();
    let mut director = loaded(Combo::untimed(track).races(3));
    let rst = || -> Packet {
        Rst {
            track,
            ..Default::default()
        }
        .into()
    };
    let _ = feed(
        &mut world,
        &mut director,
        Sta {
            track,
            raceinprog: RaceInProgress::No,
            ..Default::default()
        }
        .into(),
    );
    let _ = feed(
        &mut world,
        &mut director,
        Ncn {
            ucid: ConnectionId(1),
            uname: "driver".into(),
            ..Default::default()
        }
        .into(),
    );
    let _ = feed(&mut world, &mut director, rst());
    assert!(director.in_session());
    assert_eq!(director.status().races, Some((0, 3)));

    // An admin's /restart mid-race: that round ends and the next one races.
    let commands = feed(&mut world, &mut director, rst());
    assert_eq!(director.status().races, Some((1, 3)));
    assert!(commands.is_empty(), "{commands:?}");
    assert!(director.in_session());

    // An admin's /end: back to the lobby, which is set up again.
    let _ = feed(
        &mut world,
        &mut director,
        Sta {
            track,
            raceinprog: RaceInProgress::No,
            ..Default::default()
        }
        .into(),
    );
    assert_eq!(director.status().races, Some((2, 3)));
    assert!(director.status().ready);
}

/// What the director did, including messages from combo loads.
#[derive(Debug, Default)]
struct Seen {
    commands: Vec<String>,
    chat: Vec<String>,
    timers: usize,
    packets: Vec<Packet>,
}

/// Pass `input` in as the host would: packets hit the world first, then
/// their events. Run combo loads here. Tests drive layout completion explicitly.
async fn serve(
    world: &mut World,
    director: &mut RaceDirector,
    input: Input<RaceDirectorMsg>,
) -> Seen {
    let mut queue: std::collections::VecDeque<_> = match input {
        Input::Packet(packet) => {
            let events = world.apply(&packet);
            std::iter::once(Input::Packet(packet))
                .chain(events.into_iter().map(Input::World))
                .collect()
        },
        input => [input].into(),
    };
    let mut seen = Seen::default();
    while let Some(input) = queue.pop_front() {
        let cx = Context::new(world, Instant::now());
        let effects = director.update(input, &cx);
        for packet in effects.packets_sent() {
            seen.packets.push(packet.clone());
            match packet {
                Packet::Mst(Mst { msg, .. }) => seen.commands.push(msg.clone()),
                Packet::Mtc(mtc) => seen.chat.push(mtc.text.clone()),
                _ => {},
            }
        }
        seen.timers += effects.timers().count();
        for effect in effects.items {
            if let Effect::Job(Job::Task {
                key: Some(key),
                run,
            }) = effect
                && key.same(&Load)
            {
                queue.push_back(Input::Msg(run(TaskContext::detached()).await));
            }
        }
    }
    seen
}

fn lobby(track: Track) -> Input<RaceDirectorMsg> {
    Input::Packet(
        Sta {
            track,
            raceinprog: RaceInProgress::No,
            ..Default::default()
        }
        .into(),
    )
}

fn start(track: Track) -> Input<RaceDirectorMsg> {
    start_with(track, RaceLaps::Practice)
}

fn start_with(track: Track, racelaps: RaceLaps) -> Input<RaceDirectorMsg> {
    Input::Packet(
        Rst {
            track,
            racelaps,
            ..Default::default()
        }
        .into(),
    )
}

fn join() -> Input<RaceDirectorMsg> {
    Input::Packet(
        Ncn {
            ucid: ConnectionId(1),
            uname: "driver".into(),
            ..Default::default()
        }
        .into(),
    )
}

fn msg(msg: DirectorMsg) -> Input<RaceDirectorMsg> {
    Input::Msg(RaceDirectorMsg(msg))
}

/// Started, in a lobby on `track` with one player, and set up.
async fn ready(director: RaceDirector, track: Track) -> (World, RaceDirector) {
    let mut world = World::new();
    let mut director = director;
    let _ = serve(&mut world, &mut director, Input::Started).await;
    let _ = serve(&mut world, &mut director, lobby(track)).await;
    let _ = serve(&mut world, &mut director, join()).await;
    assert!(matches!(director.phase(), Phase::SettingUp(_)));
    (world, director)
}

pub(super) fn fe1x() -> Track {
    "FE1X".parse().unwrap()
}

pub(super) fn bl1() -> Track {
    "BL1".parse().unwrap()
}

fn cycle() -> Cycle {
    Cycle::new([Combo::untimed(fe1x()), Combo::untimed(bl1())])
}

/// FE1X then BL1, `races` each.
fn cycle_of(races: u32) -> Cycle {
    Cycle::new([
        Combo::untimed(fe1x()).races(races),
        Combo::untimed(bl1()).races(races),
    ])
}

#[tokio::test]
async fn every_races_moves_on_after_that_many_races() {
    let director = RaceDirector::new(cycle_of(2));
    let (mut world, mut director) = ready(director, fe1x()).await;

    let _ = serve(&mut world, &mut director, start(fe1x())).await;
    let first = serve(&mut world, &mut director, lobby(fe1x())).await;
    assert!(first.chat.iter().all(|c| !c.contains("Next track")));
    assert!(!first.commands.iter().any(|c| c.starts_with("/track")));

    let _ = serve(&mut world, &mut director, start(fe1x())).await;
    let second = serve(&mut world, &mut director, lobby(fe1x())).await;
    assert!(
        second.chat.iter().any(|c| c.contains("Next track: ^7BL1")),
        "{second:?}"
    );
    assert_eq!(second.commands, ["/clear", "/track BL1"]);
    assert_eq!(director.combo().unwrap().track, bl1());
}

#[tokio::test]
async fn a_warmup_runs_once_before_the_races_on_a_combo() {
    let track = fe1x();
    let laps = RaceLaps::Laps(3);
    let combo = Combo::untimed(track)
        .laps(laps)
        .races(2)
        .warmup(Duration::from_secs(180));
    let next = Combo::untimed(bl1()).laps(laps);
    let mut director = RaceDirector::new(Cycle::new([combo, next]));
    let mut world = World::new();
    let _ = serve(&mut world, &mut director, Input::Started).await;
    let setup = serve(&mut world, &mut director, lobby(track)).await;
    assert!(setup.commands.iter().any(|command| command == "/laps 0"));
    assert!(
        setup
            .chat
            .iter()
            .any(|line| line.contains("/ready^2 to warm up"))
    );
    let _ = serve(&mut world, &mut director, join()).await;
    assert_eq!(director.status().warmup_ends_at, None);

    let started = serve(&mut world, &mut director, start(track)).await;
    assert_eq!(started.timers, 1);
    let deadline = director.status().warmup_ends_at.expect("warmup deadline");
    let _ = serve(
        &mut world,
        &mut director,
        Input::Packet(
            Sta {
                track,
                flags: StaFlags::GAME,
                ..Default::default()
            }
            .into(),
        ),
    )
    .await;
    assert_eq!(director.status().warmup_ends_at, Some(deadline));

    let expired = serve(&mut world, &mut director, msg(DirectorMsg::WarmupElapsed)).await;
    assert_eq!(expired.commands, ["/laps 3", "/restart"]);
    let first_race = serve(&mut world, &mut director, start_with(track, laps)).await;
    assert_eq!(first_race.timers, 0);
    assert_eq!(director.status().warmup_ends_at, None);
    assert_eq!(director.status().races, Some((0, 2)));

    let _ = serve(&mut world, &mut director, start_with(track, laps)).await;
    assert_eq!(director.status().races, Some((1, 2)));
    let ended = serve(&mut world, &mut director, lobby(track)).await;
    assert_eq!(ended.commands, ["/clear", "/track BL1"]);
    let next_setup = serve(&mut world, &mut director, lobby(bl1())).await;
    assert!(
        next_setup
            .commands
            .iter()
            .any(|command| command == "/laps 3")
    );
}

#[tokio::test]
async fn an_interrupted_warmup_leaves_the_combo_ready_to_warm_up_again() {
    let track = fe1x();
    let combo = Combo::untimed(track)
        .laps(RaceLaps::Hours(1))
        .races(1)
        .warmup(Duration::from_secs(180));
    let (mut world, mut director) = ready(RaceDirector::new(combo), track).await;
    let _ = serve(&mut world, &mut director, start(track)).await;
    let left = serve(
        &mut world,
        &mut director,
        Input::Packet(
            Cnl {
                ucid: ConnectionId(1),
                ..Default::default()
            }
            .into(),
        ),
    )
    .await;
    assert_eq!(left.commands, ["/end"]);
    assert_eq!(director.status().warmup_ends_at, None);
    assert!(
        serve(&mut world, &mut director, msg(DirectorMsg::WarmupElapsed))
            .await
            .commands
            .is_empty()
    );
    assert_eq!(director.status().races, Some((0, 1)));

    let _ = serve(&mut world, &mut director, lobby(track)).await;
    let _ = serve(&mut world, &mut director, join()).await;
    let started = serve(&mut world, &mut director, start(track)).await;
    assert_eq!(started.timers, 1);
    let expired = serve(&mut world, &mut director, msg(DirectorMsg::WarmupElapsed)).await;
    assert_eq!(expired.commands, ["/hours 1", "/restart"]);

    // If LFS restarts in practice, retry the race configuration from the lobby.
    let wrong_session = serve(&mut world, &mut director, start(track)).await;
    assert_eq!(wrong_session.commands, ["/end"]);
    let setup = serve(&mut world, &mut director, lobby(track)).await;
    assert!(setup.commands.iter().any(|command| command == "/hours 1"));
    assert!(director.status().ready);
    assert_eq!(director.status().races, Some((0, 1)));
}

#[tokio::test]
async fn ready_during_rotation_does_not_start_the_outgoing_combos_warmup() {
    let track = fe1x();
    let combo = Combo::untimed(track).warmup(Duration::from_secs(180));
    let director = RaceDirector::new(Cycle::new([combo, Combo::untimed(bl1())]));
    let (mut world, mut director) = ready(director, track).await;
    let cx = Context::new(&world, Instant::now());
    let mut rotate = director.command(DirectorCommand::Rotate, &cx);
    let load = rotate.take_tasks().pop().expect("next combo is loading");

    let practice = serve(&mut world, &mut director, start(track)).await;
    assert_eq!(practice.commands, ["/end"]);
    assert_eq!(practice.timers, 0);
    assert_eq!(director.status().warmup_ends_at, None);
    let _ = serve(&mut world, &mut director, Input::Msg(load.await)).await;
    let setup = serve(&mut world, &mut director, lobby(track)).await;
    assert_eq!(setup.commands, ["/clear", "/track BL1"]);
}

#[tokio::test]
async fn everyone_leaving_does_not_count_as_a_race() {
    let director = RaceDirector::new(cycle_of(1));
    let (mut world, mut director) = ready(director, fe1x()).await;

    let _ = serve(&mut world, &mut director, start(fe1x())).await;
    let left = serve(
        &mut world,
        &mut director,
        Input::Packet(
            Cnl {
                ucid: ConnectionId(1),
                ..Default::default()
            }
            .into(),
        ),
    )
    .await;
    assert_eq!(left.commands, ["/end"]);
    assert_eq!(director.combo().unwrap().track, fe1x());
}

#[tokio::test]
async fn a_single_combo_never_moves_on() {
    let director = RaceDirector::new(Combo::untimed(fe1x()));
    let (mut world, mut director) = ready(director, fe1x()).await;

    for _ in 0..3 {
        let started = serve(&mut world, &mut director, start(fe1x())).await;
        assert_eq!(started.timers, 0);
        let ended = serve(&mut world, &mut director, lobby(fe1x())).await;
        assert!(ended.chat.iter().all(|c| !c.contains("Next track")));
        assert!(!ended.commands.iter().any(|c| c.starts_with("/track")));
    }
    assert_eq!(director.combo().unwrap().track, fe1x());
}

#[tokio::test]
async fn a_closure_picks_each_combo_from_the_world() {
    // The first combo depends on who is online when the director starts.
    let rotation = |current: Option<&Combo>, world: &World| {
        let track = match (current, world.connection_count()) {
            (None, 0) => fe1x(),
            _ => bl1(),
        };
        async move { Ok::<_, RotationError>(Combo::untimed(track).races(1)) }
    };
    let director = RaceDirector::new(rotation);
    let (mut world, mut director) = ready(director, fe1x()).await;
    assert_eq!(director.combo().unwrap().track, fe1x());

    let _ = serve(&mut world, &mut director, start(fe1x())).await;
    let ended = serve(&mut world, &mut director, lobby(fe1x())).await;
    assert_eq!(ended.commands, ["/clear", "/track BL1"]);
}

#[tokio::test]
async fn a_failed_rotation_stays_on_the_current_combo() {
    let mut calls = 0;
    let rotation = move |_: Option<&Combo>, _: &World| {
        calls += 1;
        let first = calls == 1;
        async move {
            if first {
                Ok(Combo::untimed(fe1x()).races(1))
            } else {
                Err(RotationError::from("layout file is missing"))
            }
        }
    };
    let director = RaceDirector::new(rotation);
    let (mut world, mut director) = ready(director, fe1x()).await;

    let _ = serve(&mut world, &mut director, start(fe1x())).await;
    let ended = serve(&mut world, &mut director, lobby(fe1x())).await;
    assert!(
        ended
            .chat
            .iter()
            .any(|c| c.contains("Couldn't load the next track - staying on ^7FE1X")),
        "{ended:?}"
    );
    assert!(!ended.commands.iter().any(|c| c.starts_with("/track")));
    assert_eq!(director.combo().unwrap().track, fe1x());
    assert!(matches!(director.phase(), Phase::SettingUp(_)));
}

#[tokio::test]
async fn the_lobby_waits_for_a_combo_still_loading() {
    let mut world = World::new();
    let mut director = RaceDirector::new(Combo::untimed(bl1()));
    // Start, but hold on to the load instead of finishing it.
    let cx = Context::new(&world, Instant::now());
    let mut started = director.update(Input::Started, &cx);
    let load = started.take_tasks().pop().expect("the first combo loads");

    let _ = serve(&mut world, &mut director, lobby(fe1x())).await;
    let waiting = serve(&mut world, &mut director, join()).await;
    assert!(waiting.commands.is_empty(), "{waiting:?}");
    assert!(
        waiting
            .chat
            .iter()
            .any(|c| c.contains("Loading the next track"))
    );

    // Once it arrives, the lobby is set up.
    let arrived = serve(&mut world, &mut director, Input::Msg(load.await)).await;
    assert_eq!(arrived.commands, ["/clear", "/track BL1"]);
}

/// A 5-lap race on FE1X with players 1 and 2 on track.
async fn two_racing(director: RaceDirector) -> (World, RaceDirector) {
    let (mut world, mut director) = ready(director, fe1x()).await;
    let _ = serve(
        &mut world,
        &mut director,
        Input::Packet(
            Ncn {
                ucid: ConnectionId(2),
                uname: "other".into(),
                ..Default::default()
            }
            .into(),
        ),
    )
    .await;
    // A lap race: untimed sessions have no finish.
    let race = Input::Packet(
        Rst {
            track: fe1x(),
            racelaps: RaceLaps::Laps(5),
            ..Default::default()
        }
        .into(),
    );
    let _ = serve(&mut world, &mut director, race).await;
    for (ucid, plid) in [(1, 1), (2, 2)] {
        let _ = serve(
            &mut world,
            &mut director,
            Input::Packet(
                Npl {
                    ucid: ConnectionId(ucid),
                    plid: PlayerId(plid),
                    nump: 1,
                    ..Default::default()
                }
                .into(),
            ),
        )
        .await;
    }
    assert_eq!(world.live_entrants().count(), 2);
    (world, director)
}

fn fin(plid: u8) -> Input<RaceDirectorMsg> {
    Input::Packet(
        Fin {
            plid: PlayerId(plid),
            ..Default::default()
        }
        .into(),
    )
}

#[tokio::test]
async fn auto_restart_restarts_once_the_field_is_home() {
    let director = RaceDirector::new(Combo::untimed(fe1x())).auto_restart(Duration::from_secs(60));
    let (mut world, mut director) = two_racing(director).await;

    let first = serve(&mut world, &mut director, fin(1)).await;
    assert_eq!(first.timers, 1, "the grace period");
    assert_eq!(first.chat, ["^3Next race in 60s"]);
    assert!(first.commands.is_empty());

    // Everyone's home: the wait is cut short, and players are told.
    let second = serve(&mut world, &mut director, fin(2)).await;
    assert_eq!(second.chat, ["^3All drivers finished - next race in 10s"]);
    assert_eq!(second.timers, 1, "the shortened grace period");
    assert!(second.commands.is_empty());
    let up = serve(&mut world, &mut director, msg(DirectorMsg::GraceUp)).await;
    assert_eq!(up.commands, ["/restart"]);

    // LFS restarts the race; its first finisher starts a new grace period.
    let restarted = Input::Packet(
        Rst {
            track: fe1x(),
            racelaps: RaceLaps::Laps(5),
            ..Default::default()
        }
        .into(),
    );
    let _ = serve(&mut world, &mut director, restarted).await;
    // Drivers rejoin the grid.
    for (ucid, plid) in [(1, 1), (2, 2)] {
        let _ = serve(
            &mut world,
            &mut director,
            Input::Packet(
                Npl {
                    ucid: ConnectionId(ucid),
                    plid: PlayerId(plid),
                    nump: 1,
                    ..Default::default()
                }
                .into(),
            ),
        )
        .await;
    }
    let next = serve(&mut world, &mut director, fin(1)).await;
    assert_eq!(next.chat, ["^3Next race in 60s"]);
}

#[tokio::test]
async fn auto_restart_stops_waiting_when_the_grace_period_ends() {
    let director = RaceDirector::new(Combo::untimed(fe1x())).auto_restart(Duration::from_secs(60));
    let (mut world, mut director) = two_racing(director).await;

    let _ = serve(&mut world, &mut director, fin(1)).await;
    let up = serve(&mut world, &mut director, msg(DirectorMsg::GraceUp)).await;
    assert_eq!(up.commands, ["/restart"]);

    // A driver finishes before LFS confirms the restart.
    let late = serve(&mut world, &mut director, fin(2)).await;
    assert!(late.chat.is_empty());
    assert_eq!(late.timers, 0);
    assert!(director.status().restart_at.is_none());
}

#[tokio::test]
async fn auto_restart_counts_drivers_who_leave_as_home() {
    let director = RaceDirector::new(Combo::untimed(fe1x())).auto_restart(Duration::from_secs(60));
    let (mut world, mut director) = two_racing(director).await;

    let _ = serve(&mut world, &mut director, fin(1)).await;
    let left = serve(
        &mut world,
        &mut director,
        Input::Packet(
            Pll {
                plid: PlayerId(2),
                ..Default::default()
            }
            .into(),
        ),
    )
    .await;
    assert_eq!(left.chat, ["^3All drivers finished - next race in 10s"]);
    assert!(left.commands.is_empty());
    let up = serve(&mut world, &mut director, msg(DirectorMsg::GraceUp)).await;
    assert_eq!(up.commands, ["/restart"]);
}

/// Player 1 alone on track, in a 5-lap race on FE1X.
async fn solo_racing(director: RaceDirector) -> (World, RaceDirector) {
    let (mut world, mut director) = ready(director, fe1x()).await;
    let race = Input::Packet(
        Rst {
            track: fe1x(),
            racelaps: RaceLaps::Laps(5),
            ..Default::default()
        }
        .into(),
    );
    let _ = serve(&mut world, &mut director, race).await;
    let joined = Input::Packet(
        Npl {
            ucid: ConnectionId(1),
            plid: PlayerId(1),
            nump: 1,
            ..Default::default()
        }
        .into(),
    );
    let _ = serve(&mut world, &mut director, joined).await;
    (world, director)
}

#[tokio::test]
async fn auto_restart_alone_waits_briefly_and_says_so() {
    let director = RaceDirector::new(Combo::untimed(fe1x())).auto_restart(Duration::from_secs(60));
    let (mut world, mut director) = solo_racing(director).await;

    // One honest announcement, not "60s" followed by an instant restart.
    let home = serve(&mut world, &mut director, fin(1)).await;
    assert_eq!(home.chat, ["^3All drivers finished - next race in 10s"]);
    assert_eq!(home.timers, 1);
    assert!(home.commands.is_empty(), "{home:?}");

    let up = serve(&mut world, &mut director, msg(DirectorMsg::GraceUp)).await;
    assert_eq!(up.commands, ["/restart"]);
}

#[tokio::test]
async fn auto_restart_keeps_a_grace_period_shorter_than_the_settle() {
    let director = RaceDirector::new(Combo::untimed(fe1x())).auto_restart(Duration::from_secs(5));
    let (mut world, mut director) = solo_racing(director).await;

    let home = serve(&mut world, &mut director, fin(1)).await;
    assert_eq!(home.chat, ["^3Next race in 5s"]);
    assert!(home.commands.is_empty());
}

#[tokio::test]
async fn auto_restart_returns_to_the_lobby_when_the_next_combo_is_due() {
    let director = RaceDirector::new(cycle_of(1)).auto_restart(Duration::from_secs(60));
    let (mut world, mut director) = two_racing(director).await;

    let _ = serve(&mut world, &mut director, fin(1)).await;
    let _ = serve(&mut world, &mut director, fin(2)).await;
    let up = serve(&mut world, &mut director, msg(DirectorMsg::GraceUp)).await;
    assert_eq!(up.commands, ["/end"]);

    // The lobby that follows sets the next combo up.
    let lobby = serve(&mut world, &mut director, lobby(fe1x())).await;
    assert_eq!(lobby.commands, ["/clear", "/track BL1"]);
}

#[tokio::test]
async fn without_auto_restart_finished_races_are_left_alone() {
    let director = RaceDirector::new(Combo::untimed(fe1x()));
    let (mut world, mut director) = two_racing(director).await;

    for plid in [1, 2] {
        let seen = serve(&mut world, &mut director, fin(plid)).await;
        assert!(seen.commands.is_empty() && seen.chat.is_empty() && seen.timers == 0);
    }
}

#[tokio::test]
async fn a_late_grace_period_does_nothing_once_the_race_is_over() {
    let director = RaceDirector::new(Combo::untimed(fe1x())).auto_restart(Duration::from_secs(60));
    let (mut world, mut director) = two_racing(director).await;

    let _ = serve(&mut world, &mut director, fin(1)).await;
    // An admin ends it first.
    let _ = serve(&mut world, &mut director, lobby(fe1x())).await;
    let up = serve(&mut world, &mut director, msg(DirectorMsg::GraceUp)).await;
    assert!(up.commands.is_empty(), "{up:?}");
}

#[tokio::test]
async fn a_rotate_command_ends_the_race_and_moves_on() {
    let (mut world, mut director) = two_racing(RaceDirector::new(cycle())).await;
    assert_eq!(director.combo().map(|c| c.track), Some(fe1x()));

    let cx = Context::new(&world, Instant::now());
    let mut effects = director.command(DirectorCommand::Rotate, &cx);
    let commands: Vec<_> = effects
        .packets_sent()
        .filter_map(|p| match p {
            Packet::Mst(Mst { msg, .. }) => Some(msg.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(commands, ["/end"]);
    assert!(director.loading_combo());

    // A second request while it loads does nothing.
    assert!(director.command(DirectorCommand::Rotate, &cx).is_empty());

    // The next combo arrives and is announced.
    let [load] = effects.take_tasks().try_into().ok().expect("one load");
    let loaded = serve(&mut world, &mut director, Input::Msg(load.await)).await;
    assert_eq!(loaded.chat, ["^3Next track: ^7BL1"]);
    assert_eq!(director.combo().map(|c| c.track), Some(bl1()));
    // The combo has loaded, but LFS hasn't finished ending the session.
    let cx = Context::new(&world, Instant::now());
    assert!(director.command(DirectorCommand::Rotate, &cx).is_empty());
}

#[tokio::test]
async fn the_status_names_the_combo_on_the_server_until_the_next_is_set_up() {
    let (mut world, mut director) = two_racing(RaceDirector::new(cycle())).await;
    let on_server = |director: &RaceDirector| director.status().combo.map(|c| c.track);
    assert_eq!(on_server(&director), Some(fe1x()));
    assert_eq!(director.status().next.map(|c| c.track), Some(bl1()));

    // Rotating loads BL1 at once, but FE1X is still on the server.
    let cx = Context::new(&world, Instant::now());
    let mut effects = director.command(DirectorCommand::Rotate, &cx);
    let [load] = effects.take_tasks().try_into().ok().expect("one load");
    let _ = serve(&mut world, &mut director, Input::Msg(load.await)).await;
    assert_eq!(director.combo().map(|c| c.track), Some(bl1()));
    assert_eq!(on_server(&director), Some(fe1x()));

    // The lobby asks for BL1; once it's loaded, BL1 is set up.
    let _ = serve(&mut world, &mut director, lobby(fe1x())).await;
    assert_eq!(on_server(&director), Some(fe1x()));
    let _ = serve(&mut world, &mut director, lobby(bl1())).await;
    assert_eq!(on_server(&director), Some(bl1()));
}

#[tokio::test]
async fn a_race_ended_to_rotate_does_not_count_on_the_next_combo() {
    let director = RaceDirector::new(cycle_of(2));
    let (mut world, mut director) = two_racing(director).await;
    let cx = Context::new(&world, Instant::now());
    let mut effects = director.command(DirectorCommand::Rotate, &cx);
    let [load] = effects.take_tasks().try_into().ok().expect("one load");
    // The next combo loads before LFS reports the race over.
    let _ = serve(&mut world, &mut director, Input::Msg(load.await)).await;
    let _ = serve(&mut world, &mut director, lobby(fe1x())).await;
    assert_eq!(director.races(), Some((0, 2)));
}

pub(super) fn as1() -> Track {
    "AS1".parse().unwrap()
}

#[tokio::test]
async fn next_races_that_combo_then_the_rotation_carries_on() {
    let director = RaceDirector::new(cycle_of(2));
    let (mut world, mut director) = two_racing(director).await;
    let cx = Context::new(&world, Instant::now());
    let aston = Combo::untimed(as1()).name("Aston Cadet");
    let effects = director.command(DirectorCommand::Next(aston), &cx);
    let commands: Vec<_> = effects
        .packets_sent()
        .filter_map(|p| match p {
            Packet::Mst(Mst { msg, .. }) => Some(msg.as_str()),
            Packet::Mtc(mtc) => Some(mtc.text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(commands, ["/end", "^3Next track: ^7Aston Cadet"]);
    assert_eq!(director.combo().map(|c| c.track), Some(as1()));
    // The cycle still has BL1 up after FE1X.
    assert_eq!(director.status().next.map(|c| c.track), Some(bl1()));

    // The race it ended doesn't count, and the lobby sets AS1 up.
    let _ = serve(&mut world, &mut director, lobby(fe1x())).await;
    assert_eq!(director.races(), Some((0, 2)));
    let _ = serve(&mut world, &mut director, lobby(as1())).await;
    assert_eq!(director.status().combo.map(|c| c.track), Some(as1()));
}

#[tokio::test]
async fn next_replaces_a_combo_still_loading() {
    let (world, mut director) = two_racing(RaceDirector::new(cycle())).await;
    let cx = Context::new(&world, Instant::now());
    let _ = director.command(DirectorCommand::Rotate, &cx);
    assert!(director.loading_combo());
    let _ = director.command(DirectorCommand::Next(Combo::untimed(as1())), &cx);
    assert!(!director.loading_combo());
    assert_eq!(director.combo().map(|c| c.track), Some(as1()));
}

#[tokio::test]
async fn each_combo_gets_its_own_number_of_races() {
    let cycle = Cycle::new([
        Combo::untimed(fe1x()).races(1),
        Combo::untimed(bl1()).races(2),
    ]);
    let (mut world, mut director) = ready(RaceDirector::new(cycle), fe1x()).await;
    assert_eq!(director.status().races, Some((0, 1)));

    // One race on FE1X, then BL1 for two.
    let _ = serve(&mut world, &mut director, start(fe1x())).await;
    let _ = serve(&mut world, &mut director, lobby(fe1x())).await;
    let _ = serve(&mut world, &mut director, lobby(bl1())).await;
    assert_eq!(director.status().combo.map(|c| c.track), Some(bl1()));
    assert_eq!(director.status().races, Some((0, 2)));

    let _ = serve(&mut world, &mut director, start(bl1())).await;
    let _ = serve(&mut world, &mut director, lobby(bl1())).await;
    assert_eq!(director.status().races, Some((1, 2)));
    assert_eq!(director.combo().map(|c| c.track), Some(bl1()));
}

fn ky1x() -> Track {
    "KY1X".parse().unwrap()
}

fn we2x() -> Track {
    "WE2X".parse().unwrap()
}

fn axi(lname: Option<&str>, numo: u16) -> Input<RaceDirectorMsg> {
    Input::Packet(
        Axi {
            reqi: RequestId(0),
            numo,
            lname: lname.map(str::to_owned),
            ..Default::default()
        }
        .into(),
    )
}

#[tokio::test]
async fn skips_layout_task_when_layout_already_matches() {
    let mini = Combo::untimed(ky1x()).layout(Layout::Axload("Mini Oval".into()));
    let mut world = World::new();
    let mut director = RaceDirector::new(mini);
    let _ = serve(&mut world, &mut director, Input::Started).await;
    let _ = serve(&mut world, &mut director, axi(Some("KY1X_Mini Oval"), 444)).await;
    let first = serve(&mut world, &mut director, lobby(ky1x())).await;

    let _ = serve(&mut world, &mut director, join()).await;
    assert!(
        !first
            .commands
            .iter()
            .any(|c| c == "/axclear" || c.starts_with("/axload")),
        "{first:?}"
    );
    assert!(first.chat.iter().any(|c| c.contains("/ready")));
    assert!(director.status().ready);
}

#[tokio::test]
async fn early_joins_are_specced_and_premature_race_starts_do_not_rotate() {
    let mini = Combo::untimed(ky1x())
        .layout(Layout::Axload("Mini Oval".into()))
        .races(1);
    let loop_v1 = Combo::untimed(ky1x())
        .layout(Layout::Axload("Lake Kyoto Loop V1.1".into()))
        .races(1);
    let we2 = Combo::untimed(we2x()).races(1);
    let mut world = World::new();
    let mut director = RaceDirector::new(Cycle::new([mini, loop_v1, we2]));
    let _ = serve(&mut world, &mut director, Input::Started).await;
    let _ = serve(&mut world, &mut director, axi(Some("KY1X_Mini Oval"), 20)).await;
    let _ = serve(&mut world, &mut director, lobby(ky1x())).await;
    let _ = serve(&mut world, &mut director, join()).await;

    // Race 1 ends -> rotates to Lake Kyoto Loop V1.1, clearing grid with /clear.
    let _ = serve(&mut world, &mut director, start(ky1x())).await;
    let setup = serve(&mut world, &mut director, lobby(ky1x())).await;
    assert!(setup.commands.iter().any(|c| c == "/clear"), "{setup:?}");
    assert!(!director.status().ready);

    // Joining the grid while layout task runs gets /spec'd.
    let npl = || {
        Input::Packet(
            Npl {
                ucid: ConnectionId(1),
                plid: PlayerId(1),
                nump: 1,
                ..Default::default()
            }
            .into(),
        )
    };
    let early_join = serve(&mut world, &mut director, npl()).await;
    assert_eq!(early_join.commands, ["/spec driver"]);

    // Starting a race mid-setup sends /end, without counting it as a finished
    // race or rotating to WE2X when LFS returns to the lobby.
    let early_start = serve(&mut world, &mut director, start(ky1x())).await;
    assert_eq!(early_start.commands, ["/end"]);
    assert!(matches!(director.phase(), Phase::EndingSession));

    let back = serve(&mut world, &mut director, lobby(ky1x())).await;
    assert!(matches!(director.phase(), Phase::SettingUp(_)));
    assert_eq!(director.combo().map(|c| c.track), Some(ky1x()));
    assert!(back.chat.iter().all(|c| !c.contains("Next track")));

    let done = serve(&mut world, &mut director, msg(DirectorMsg::SetupDone)).await;
    assert!(done.chat.iter().any(|c| c.contains("/ready")));
    assert!(director.status().ready);
    assert!(
        serve(&mut world, &mut director, npl())
            .await
            .commands
            .is_empty()
    );
}

#[tokio::test]
async fn concurrent_rotate_is_ignored_and_next_defers_until_setup_done() {
    let first = Combo::untimed(ky1x()).layout(Layout::Axload("Lake Kyoto Loop V1.1".into()));
    let mut world = World::new();
    let mut director = RaceDirector::new(Cycle::new([first, Combo::untimed(bl1())]));
    let _ = serve(&mut world, &mut director, Input::Started).await;
    let _ = serve(&mut world, &mut director, lobby(ky1x())).await;
    let _ = serve(&mut world, &mut director, join()).await;
    assert!(!director.status().ready);

    // Rotate mid-setup is ignored.
    let cx = Context::new(&world, Instant::now());
    assert!(director.command(DirectorCommand::Rotate, &cx).is_empty());
    assert_eq!(director.combo().map(|c| c.track), Some(ky1x()));

    // Next(BL1) mid-setup queues BL1 without sending /track while LFS is busy.
    let effects = director.command(DirectorCommand::Next(Combo::untimed(bl1())), &cx);
    assert!(!effects.packets_sent().any(|p| matches!(p, Packet::Mst(_))));

    // The last driver leaving the lobby does not cancel setup or drop the queued combo.
    let _ = serve(
        &mut world,
        &mut director,
        Input::Packet(
            Cnl {
                ucid: ConnectionId(1),
                ..Default::default()
            }
            .into(),
        ),
    )
    .await;

    // Once the in-flight layout task finishes, director switches to BL1.
    let switched = serve(&mut world, &mut director, msg(DirectorMsg::SetupDone)).await;
    assert_eq!(switched.commands, ["/clear", "/track BL1"]);
    let _ = serve(&mut world, &mut director, lobby(bl1())).await;
    assert!(director.status().ready);
    assert_eq!(director.status().combo.map(|c| c.track), Some(bl1()));
}

/// Startup events may have been consumed before the director was installed.
#[tokio::test]
async fn startup_reconciles_lobbies_with_or_without_players() {
    for occupied in [false, true] {
        for vehicles in [
            vec![insim::core::vehicle::Vehicle::Uf1],
            vec![insim::core::vehicle::Vehicle::Mod(0x1D_FF72)],
        ] {
            let mut world = World::new();
            let _ = world.apply(
                &Sta {
                    track: bl1(),
                    raceinprog: RaceInProgress::No,
                    ..Default::default()
                }
                .into(),
            );
            if occupied {
                let _ = world.apply(
                    &Ncn {
                        ucid: ConnectionId(1),
                        uname: "driver".into(),
                        ..Default::default()
                    }
                    .into(),
                );
            }
            let mut director = RaceDirector::new(Combo::untimed(bl1()).vehicles(vehicles.clone()));
            let seen = serve(&mut world, &mut director, Input::Started).await;
            assert!(director.status().ready);
            let plcs: Vec<_> = seen
                .packets
                .iter()
                .filter_map(|p| {
                    if let Packet::Plc(plc) = p {
                        Some(plc)
                    } else {
                        None
                    }
                })
                .collect();
            assert_eq!(plcs.len(), 1);
            assert_eq!(plcs[0].ucid, ConnectionId::ALL);
            assert_eq!(
                plcs[0].cars.contains(&vehicles[0]),
                matches!(vehicles[0], insim::core::vehicle::Vehicle::Uf1)
            );
            if matches!(vehicles[0], insim::core::vehicle::Vehicle::Mod(_)) {
                assert!(seen.commands.iter().any(|c| c == "/allowmods yes"));
                assert!(seen.commands.iter().any(|c| c == "/unapproved yes"));
                assert!(
                    seen.packets
                        .iter()
                        .any(|p| matches!(p, Packet::Mal(mal) if mal.contains(&vehicles[0])))
                );
            } else {
                assert!(seen.commands.iter().any(|c| c == "/allowmods no"));
                assert!(!seen.packets.iter().any(|p| matches!(p, Packet::Mal(_))));
            }

            let ucid = ConnectionId(2);
            let reply = Ncn {
                reqi: RequestId(42),
                ucid: ConnectionId(3),
                ..Default::default()
            };
            let replies = serve(&mut world, &mut director, Input::Packet(reply.into())).await;
            assert!(!replies.packets.iter().any(|p| matches!(p, Packet::Plc(_))));

            let ncn = Ncn {
                ucid,
                ..Default::default()
            };
            let join = serve(&mut world, &mut director, Input::Packet(ncn.into())).await;
            assert!(matches!(
                join.packets.as_slice(),
                [Packet::Plc(plc)] if plc.ucid == ucid && plc.cars == plcs[0].cars
            ));
        }
    }
}

#[tokio::test]
async fn startup_takeover_waits_for_lobby_before_applying_restrictions() {
    let mut world = World::new();
    let _ = world.apply(
        &Ncn {
            ucid: ConnectionId(1),
            uname: "driver".into(),
            ..Default::default()
        }
        .into(),
    );
    let _ = world.apply(
        &Rst {
            track: bl1(),
            ..Default::default()
        }
        .into(),
    );
    let mut director =
        RaceDirector::new(Combo::untimed(bl1()).vehicles([insim::core::vehicle::Vehicle::Uf1]));
    let startup = serve(&mut world, &mut director, Input::Started).await;
    assert_eq!(startup.commands, ["/end"]);
    assert!(
        !startup
            .packets
            .iter()
            .any(|p| matches!(p, Packet::Plc(_) | Packet::Mal(_)))
    );
    assert!(director.status().combo.is_none());
    let setup = serve(&mut world, &mut director, lobby(bl1())).await;
    assert!(setup.commands.iter().any(|c| c == "/allowmods no"));
    assert!(
        setup
            .packets
            .iter()
            .any(|p| matches!(p, Packet::Plc(plc) if plc.ucid == ConnectionId::ALL))
    );
    assert!(director.status().ready);
}

#[tokio::test]
async fn loading_next_combo_keeps_running_sessions_restrictions() {
    let (mut world, mut director) = two_racing(RaceDirector::new(Cycle::new([
        Combo::untimed(fe1x()).vehicles([Vehicle::Uf1]),
        Combo::untimed(bl1()).vehicles([Vehicle::Xfr]),
    ])))
    .await;
    let cx = Context::new(&world, Instant::now());
    let _ = director.load_next(cx.world());
    let next = serve(
        &mut world,
        &mut director,
        Input::Msg(RaceDirectorMsg(DirectorMsg::Loaded(Ok(Combo::untimed(
            bl1(),
        )
        .vehicles([Vehicle::Xfr]))))),
    )
    .await;
    assert!(world.session().is_some());
    assert!(next.commands.is_empty());
    assert!(
        !next
            .packets
            .iter()
            .any(|p| matches!(p, Packet::Plc(_) | Packet::Mal(_)))
    );
    assert_eq!(director.status().combo.unwrap().track, fe1x());

    let ucid = ConnectionId(3);
    let ncn = Ncn {
        ucid,
        ..Default::default()
    };
    let join = serve(&mut world, &mut director, Input::Packet(ncn.into())).await;
    assert!(matches!(join.packets.as_slice(), [Packet::Plc(plc)]
        if plc.ucid == ucid && plc.cars.len() == 1 && plc.cars.contains(&Vehicle::Uf1)));
}

#[tokio::test]
async fn a_rotation_configures_an_empty_lobby_on_the_same_track() {
    let first = Combo::untimed(bl1()).vehicles([Vehicle::Uf1]);
    let next = Combo::untimed(bl1()).vehicles([Vehicle::Xfr]);
    let (mut world, mut director) =
        ready(RaceDirector::new(Cycle::new([first, next])), bl1()).await;
    let _ = serve(&mut world, &mut director, start(bl1())).await;

    let cx = Context::new(&world, Instant::now());
    let mut effects = director.command(DirectorCommand::Rotate, &cx);
    let [load] = effects.take_tasks().try_into().ok().expect("one load");
    let _ = serve(&mut world, &mut director, Input::Msg(load.await)).await;
    let _ = serve(
        &mut world,
        &mut director,
        Input::Packet(
            Cnl {
                ucid: ConnectionId(1),
                ..Default::default()
            }
            .into(),
        ),
    )
    .await;
    assert_eq!(world.connection_count(), 0);

    let setup = serve(&mut world, &mut director, lobby(bl1())).await;
    assert!(setup.packets.iter().any(|p| matches!(
        p,
        Packet::Plc(plc) if plc.ucid == ConnectionId::ALL
            && plc.cars.contains(&Vehicle::Xfr)
            && !plc.cars.contains(&Vehicle::Uf1)
    )));
    assert!(director.status().ready);
}

#[tokio::test]
async fn layout_completion_waits_for_the_lobby_if_a_session_started() {
    let combo = Combo::untimed(ky1x()).layout(Layout::Axload("Mini Oval".into()));
    let mut world = World::new();
    let mut director = RaceDirector::new(combo);
    let _ = serve(&mut world, &mut director, Input::Started).await;
    let _ = serve(&mut world, &mut director, lobby(ky1x())).await;
    let _ = serve(&mut world, &mut director, start(ky1x())).await;

    let done = serve(&mut world, &mut director, msg(DirectorMsg::SetupDone)).await;
    assert!(done.packets.is_empty());
    assert!(director.status().combo.is_none());

    let _ = serve(&mut world, &mut director, lobby(ky1x())).await;
    let done = serve(&mut world, &mut director, msg(DirectorMsg::SetupDone)).await;
    assert!(done.packets.iter().any(|p| matches!(p, Packet::Plc(_))));
    assert!(director.status().ready);
}
