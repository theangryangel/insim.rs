use std::time::{Duration, Instant};

use insim::{
    Packet,
    core::{
        object::{ObjectCoordinate, ObjectInfo, Raw},
        track::Track,
        vehicle::Vehicle,
    },
    identifiers::{ConnectionId, PlayerId},
    insim::{
        Axi, Axm, Fin, Mso, MsoUserType, Mst, Ncn, Npl, Plc, PlcAllowedCarsSet, PmoFlags,
        RaceInProgress, RaceLaps, Rst, Small, SmallType, Sta, Tiny, TinyType,
    },
};

use super::{
    AllowedVehicle, Director, DirectorConfig, DirectorEvent, DirectorOutput, DirectorPhase,
    GraceShortened, GraceStarted, Handicap, Layout, NextStage, PracticeEnded, PracticeStarted,
    QualifyingEnded, QualifyingStarted, RaceEnded, RaceStarted, Ready, StartOrder,
    setup::{
        AUTOLOAD_PROBE_TIMEOUT, LAYOUT_CLEAR_TIMEOUT, LAYOUT_LOAD_TIMEOUT, LAYOUT_PROBE_INTERVAL,
        TRACK_LOAD_TIMEOUT,
    },
};
use crate::{commands::time::TimeOfDay, world::World};

fn fe1x() -> Track {
    "FE1X".parse().unwrap()
}

fn bl1() -> Track {
    "BL1".parse().unwrap()
}

fn ky1x() -> Track {
    "KY1X".parse().unwrap()
}

fn commands(out: &DirectorOutput) -> Vec<String> {
    out.packets
        .iter()
        .filter_map(|p| match p {
            Packet::Mst(Mst { msg, .. }) => Some(msg.clone()),
            _ => None,
        })
        .collect()
}

fn system_mso(msg: impl Into<String>) -> Packet {
    Mso {
        usertype: MsoUserType::System,
        msg: msg.into(),
        ..Default::default()
    }
    .into()
}

fn lobby(track: Track) -> Packet {
    Sta {
        track,
        raceinprog: RaceInProgress::No,
        ..Default::default()
    }
    .into()
}

fn connect(ucid: u8, uname: &str) -> Packet {
    Ncn {
        ucid: ConnectionId(ucid),
        uname: uname.into(),
        ..Default::default()
    }
    .into()
}

fn feed(
    world: &mut World,
    director: &mut Director,
    packet: Packet,
    now: Instant,
) -> DirectorOutput {
    let applied = world.apply(&packet);
    let mut out = director.on_packet(&packet, world, now);
    for event in &applied.events {
        let step = director.on_world(event, world, now);
        out.packets.extend(step.packets);
        out.events.extend(step.events);
    }
    out
}

#[test]
fn idle_director_does_nothing_until_apply() {
    let mut world = World::new();
    let mut director = Director::new();
    let now = Instant::now();

    assert_eq!(director.status().phase, DirectorPhase::Idle);
    assert!(director.status().config.is_none());
    assert!(director.next_deadline().is_none());

    let out = feed(&mut world, &mut director, lobby(fe1x()), now);
    assert!(out.is_empty());
    assert!(
        director
            .tick(&world, now + Duration::from_secs(60))
            .is_empty()
    );
}

#[test]
fn configures_lobby_on_same_track_and_emits_ready() {
    let mut world = World::new();
    let mut director = Director::new();
    let now = Instant::now();
    let _ = world.apply(&lobby(bl1()));

    let config = DirectorConfig::untimed(bl1())
        .laps(RaceLaps::Laps(5))
        .wind(1)
        .start(StartOrder::Reverse)
        .must_pit(true)
        .time(TimeOfDay::fixed(17, 30));

    let out = director.apply(config, &world, now);
    let cmds = commands(&out);
    assert!(cmds.contains(&"/clear".to_owned()), "{cmds:?}");
    assert!(cmds.contains(&"/laps 5".to_owned()), "{cmds:?}");
    assert!(cmds.contains(&"/wind 1".to_owned()), "{cmds:?}");
    assert!(cmds.contains(&"/start reverse".to_owned()), "{cmds:?}");
    assert!(cmds.contains(&"/mustpit yes".to_owned()), "{cmds:?}");
    assert!(cmds.contains(&"/time set 17:30".to_owned()), "{cmds:?}");
    assert!(cmds.contains(&"/time mul 0".to_owned()), "{cmds:?}");
    assert!(cmds.contains(&"/axclear".to_owned()), "{cmds:?}");
    assert_eq!(
        out.events,
        [DirectorEvent::Ready(Ready {
            next: NextStage::Race
        })]
    );
    assert_eq!(
        director.status().phase,
        DirectorPhase::Ready {
            next: NextStage::Race
        }
    );
    assert_eq!(director.status().config.map(|c| c.track), Some(bl1()));
}

#[test]
fn track_change_and_axload_state_machine() {
    let mut world = World::new();
    let mut director = Director::new();
    let t0 = Instant::now();
    let _ = world.apply(&lobby(bl1()));

    let config = DirectorConfig::untimed(ky1x()).layout(Layout::Axload("Lake Kyoto".into()));
    let out = director.apply(config, &world, t0);
    assert_eq!(commands(&out), ["/clear", "/track KY1X"]);
    assert!(out.events.is_empty());
    assert_eq!(director.status().phase, DirectorPhase::SettingUp);

    // Track changes -> lobby settings sent, waiting for "Track loaded (".
    let out = feed(&mut world, &mut director, lobby(ky1x()), t0);
    let cmds = commands(&out);
    assert!(cmds.contains(&"/laps no".to_owned()), "{cmds:?}");
    assert!(!cmds.contains(&"/axclear".to_owned()), "{cmds:?}");
    assert_eq!(director.next_deadline(), Some(t0 + TRACK_LOAD_TIMEOUT));

    // "Track loaded (KY1X)" -> probes Axi for autoloaded layout.
    let t1 = t0 + Duration::from_secs(2);
    let out = feed(
        &mut world,
        &mut director,
        system_mso("Track loaded (KY1X)"),
        t1,
    );
    assert!(out.packets.iter().any(|p| matches!(
        p,
        Packet::Tiny(Tiny {
            subt: TinyType::Axi,
            ..
        })
    )));
    assert_eq!(director.next_deadline(), Some(t1 + AUTOLOAD_PROBE_TIMEOUT));

    // Axi reports a different layout -> sends /axclear + Axi probe.
    let axi = Axi {
        lname: Some("Other".into()),
        numo: 10,
        ..Default::default()
    };
    let out = feed(&mut world, &mut director, axi.into(), t1);
    assert_eq!(commands(&out), ["/axclear"]);

    // Tiny::Axc confirms clear -> sends /axload Lake Kyoto.
    let t2 = t1 + Duration::from_secs(1);
    let out = feed(
        &mut world,
        &mut director,
        Tiny {
            subt: TinyType::Axc,
            ..Default::default()
        }
        .into(),
        t2,
    );
    assert_eq!(commands(&out), ["/axload Lake Kyoto"]);
    assert_eq!(director.next_deadline(), Some(t2 + LAYOUT_LOAD_TIMEOUT));

    // "Track loaded (KY1X)" confirms layout load -> emits Ready.
    let t3 = t2 + Duration::from_secs(5);
    let out = feed(
        &mut world,
        &mut director,
        system_mso("Track loaded (KY1X)"),
        t3,
    );
    assert_eq!(
        out.events,
        [DirectorEvent::Ready(Ready {
            next: NextStage::Race
        })]
    );
    assert_eq!(
        director.status().phase,
        DirectorPhase::Ready {
            next: NextStage::Race
        }
    );
    assert!(director.next_deadline().is_none());
}

#[test]
fn autoloaded_layout_after_track_change_skips_reload() {
    let mut world = World::new();
    let mut director = Director::new();
    let now = Instant::now();
    let _ = world.apply(&lobby(bl1()));

    let config = DirectorConfig::untimed(ky1x()).layout(Layout::Axload("Lake Kyoto".into()));
    let _ = director.apply(config, &world, now);
    let _ = feed(&mut world, &mut director, lobby(ky1x()), now);
    let _ = feed(
        &mut world,
        &mut director,
        system_mso("Track loaded (KY1X)"),
        now,
    );

    let axi = Axi {
        lname: Some("KY1X_Lake Kyoto".into()),
        numo: 42,
        ..Default::default()
    };
    let out = feed(&mut world, &mut director, axi.into(), now);
    assert!(
        !commands(&out)
            .iter()
            .any(|c| c.starts_with("/axclear") || c.starts_with("/axload"))
    );
    assert_eq!(
        out.events,
        [DirectorEvent::Ready(Ready {
            next: NextStage::Race
        })]
    );
    assert_eq!(
        director.status().phase,
        DirectorPhase::Ready {
            next: NextStage::Race
        }
    );
}

#[test]
fn retries_clear_and_load_when_host_is_loading_track() {
    let mut world = World::new();
    let mut director = Director::new();
    let t0 = Instant::now();
    let _ = world.apply(&lobby(ky1x()));

    let config = DirectorConfig::untimed(ky1x()).layout(Layout::Axload("Circuit".into()));
    let out = director.apply(config, &world, t0);
    assert!(commands(&out).contains(&"/axclear".to_owned()));

    // Host busy during clear -> waits for Track loaded, then retries /axclear.
    let out = feed(
        &mut world,
        &mut director,
        system_mso("Host is loading track"),
        t0,
    );
    assert!(out.is_empty());
    let out = feed(
        &mut world,
        &mut director,
        system_mso("Track loaded (KY1X)"),
        t0,
    );
    assert_eq!(commands(&out), ["/axclear"]);

    // Clear succeeds via empty Axi -> sends /axload.
    let out = feed(&mut world, &mut director, Axi::default().into(), t0);
    assert_eq!(commands(&out), ["/axload Circuit"]);

    // Host busy during /axload -> waits for Track loaded, clears, then retries /axload.
    let out = feed(
        &mut world,
        &mut director,
        system_mso("Host is loading track"),
        t0,
    );
    assert!(out.is_empty());
    let out = feed(
        &mut world,
        &mut director,
        system_mso("Track loaded (KY1X)"),
        t0,
    );
    assert_eq!(commands(&out), ["/axclear"]);
    let out = feed(
        &mut world,
        &mut director,
        Tiny {
            subt: TinyType::Axc,
            ..Default::default()
        }
        .into(),
        t0,
    );
    assert_eq!(commands(&out), ["/axload Circuit"]);

    // Layout finally loads.
    let out = feed(
        &mut world,
        &mut director,
        system_mso("Track loaded (KY1X)"),
        t0,
    );
    assert_eq!(
        out.events,
        [DirectorEvent::Ready(Ready {
            next: NextStage::Race
        })]
    );
}

#[test]
fn clear_layout_reprobes_axi_and_times_out_cleanly() {
    let mut world = World::new();
    let mut director = Director::new();
    let t0 = Instant::now();
    let _ = world.apply(&lobby(ky1x()));

    let raw = Raw {
        index: 0,
        xyz: ObjectCoordinate::default(),
        flags: 0,
        heading: 0,
    };
    let config =
        DirectorConfig::untimed(ky1x()).layout(Layout::Objects(vec![ObjectInfo::Unknown(raw)]));
    let _ = director.apply(config, &world, t0);
    assert_eq!(director.next_deadline(), Some(t0 + LAYOUT_PROBE_INTERVAL));

    // Probe interval tick emits another Tiny::Axi.
    let t1 = t0 + LAYOUT_PROBE_INTERVAL;
    let out = director.tick(&world, t1);
    assert!(out.packets.iter().any(|p| matches!(
        p,
        Packet::Tiny(Tiny {
            subt: TinyType::Axi,
            ..
        })
    )));

    // Clear timeout proceeds to send Axm objects with FILE_END and emits Ready.
    let t2 = t0 + LAYOUT_CLEAR_TIMEOUT;
    let out = director.tick(&world, t2);
    assert!(out.packets.iter().any(|p| matches!(
        p,
        Packet::Axm(Axm { flags, .. }) if flags.contains(PmoFlags::FILE_END)
    )));
    assert_eq!(
        out.events,
        [DirectorEvent::Ready(Ready {
            next: NextStage::Race
        })]
    );
}

#[test]
fn apply_during_layout_load_defers_until_current_load_settles() {
    let mut world = World::new();
    let mut director = Director::new();
    let now = Instant::now();
    let _ = world.apply(&lobby(ky1x()));

    let first = DirectorConfig::untimed(ky1x()).layout(Layout::Axload("First".into()));
    let _ = director.apply(first, &world, now);
    let _ = feed(
        &mut world,
        &mut director,
        Tiny {
            subt: TinyType::Axc,
            ..Default::default()
        }
        .into(),
        now,
    );

    // Now mid-/axload on KY1X; apply a new config on BL1.
    let second = DirectorConfig::untimed(bl1());
    let out = director.apply(second, &world, now);
    assert!(
        out.is_empty(),
        "should wait for in-flight /axload to settle"
    );
    assert_eq!(director.status().phase, DirectorPhase::SettingUp);

    // Old /axload settles -> director immediately switches track to BL1.
    let out = feed(
        &mut world,
        &mut director,
        system_mso("Track loaded (KY1X)"),
        now,
    );
    assert_eq!(commands(&out), ["/clear", "/track BL1"]);
    assert!(out.events.is_empty());
}

#[test]
fn apply_restarts_in_place_when_track_layout_and_vehicles_match() {
    let mut world = World::new();
    let mut director = Director::new();
    let now = Instant::now();
    let _ = world.apply(&lobby(bl1()));
    let _ = world.apply(&connect(1, "alice"));

    // Start in practice on BL1.
    let practice = DirectorConfig::untimed(bl1()).laps(RaceLaps::Practice);
    let out = director.apply(practice, &world, now);
    assert!(commands(&out).contains(&"/laps 0".to_owned()));
    assert_eq!(
        out.events,
        [DirectorEvent::Ready(Ready {
            next: NextStage::Race
        })]
    );

    let rst_practice = Rst {
        racelaps: RaceLaps::Practice,
        track: bl1(),
        ..Default::default()
    };
    let out = feed(&mut world, &mut director, rst_practice.into(), now);
    assert_eq!(out.events, [DirectorEvent::RaceStarted(RaceStarted)]);

    // Apply a 3-lap race with must_pit on the same track/layout/vehicles -> restarts in place.
    let race = DirectorConfig::untimed(bl1())
        .laps(RaceLaps::Laps(3))
        .must_pit(true);
    let out = director.apply(race, &world, now);
    assert_eq!(
        commands(&out),
        [
            "/laps 3",
            "/qual 0",
            "/wind 0",
            "/start finish",
            "/mustpit yes",
            "/restart"
        ]
    );
    assert!(out.events.is_empty());

    // Race starts -> RaceStarted.
    let rst_race = Rst {
        racelaps: RaceLaps::Laps(3),
        track: bl1(),
        ..Default::default()
    };
    let out = feed(&mut world, &mut director, rst_race.into(), now);
    assert_eq!(out.events, [DirectorEvent::RaceStarted(RaceStarted)]);

    // Race ends (back to lobby, e.g. vote-to-end) -> RaceEnded then Ready.
    let out = feed(&mut world, &mut director, lobby(bl1()), now);
    assert_eq!(
        out.events,
        [
            DirectorEvent::RaceEnded(RaceEnded {
                round: 1,
                total: None,
            }),
            DirectorEvent::Ready(Ready {
                next: NextStage::Race
            }),
        ]
    );
    assert_eq!(
        director.status().phase,
        DirectorPhase::Ready {
            next: NextStage::Race
        }
    );
}

#[test]
fn apply_returns_to_lobby_when_vehicles_or_objects_layout_change() {
    let mut world = World::new();
    let mut director = Director::new();
    let now = Instant::now();
    let _ = world.apply(&lobby(bl1()));
    let _ = world.apply(&connect(1, "alice"));

    let _ = director.apply(DirectorConfig::untimed(bl1()), &world, now);
    let _ = feed(
        &mut world,
        &mut director,
        Rst {
            racelaps: RaceLaps::Untimed,
            track: bl1(),
            ..Default::default()
        }
        .into(),
        now,
    );

    // Changing allowed vehicles requires returning to the lobby (/end).
    let out = director.apply(
        DirectorConfig::untimed(bl1()).vehicles([Vehicle::Uf1]),
        &world,
        now,
    );
    assert_eq!(commands(&out), ["/end"]);
    assert!(out.events.is_empty());
    assert_eq!(director.status().phase, DirectorPhase::SettingUp);
}

#[test]
fn takeover_and_apply_interrupt_do_not_emit_race_ended() {
    let mut world = World::new();
    let mut director = Director::new();
    let now = Instant::now();
    let _ = world.apply(&connect(1, "alice"));
    let _ = world.apply(
        &Rst {
            racelaps: RaceLaps::Laps(3),
            track: fe1x(),
            ..Default::default()
        }
        .into(),
    );

    // Applying a config while an unmanaged session is running ends it.
    let out = director.apply(DirectorConfig::untimed(fe1x()), &world, now);
    assert_eq!(commands(&out), ["/end"]);
    assert!(out.events.is_empty());
    assert_eq!(director.status().phase, DirectorPhase::SettingUp);

    // SessionEnded from the takeover does not emit RaceEnded, and phase stays
    // SettingUp until LobbyEntered reconciles the lobby.
    let out = director.on_world(
        &crate::world::WorldEvent::SessionEnded(crate::world::event::SessionEnded),
        &world,
        now,
    );
    assert!(out.events.is_empty());
    assert_eq!(director.status().phase, DirectorPhase::SettingUp);

    // LobbyEntered configures the server.
    let out = feed(&mut world, &mut director, lobby(fe1x()), now);
    assert_eq!(
        out.events,
        [DirectorEvent::Ready(Ready {
            next: NextStage::Race
        })]
    );
}

#[test]
fn restart_and_end_commands_drive_active_race() {
    let mut world = World::new();
    let mut director = Director::new();
    let now = Instant::now();
    let _ = world.apply(&lobby(bl1()));
    let _ = world.apply(&connect(1, "alice"));
    let _ = director.apply(DirectorConfig::untimed(bl1()), &world, now);
    let _ = feed(
        &mut world,
        &mut director,
        Rst {
            racelaps: RaceLaps::Untimed,
            track: bl1(),
            ..Default::default()
        }
        .into(),
        now,
    );

    let out = director.restart();
    assert_eq!(commands(&out), ["/restart"]);

    // Next Rst emits SessionEnded (RaceEnded) then SessionStarted (RaceStarted).
    let out = feed(
        &mut world,
        &mut director,
        Rst {
            racelaps: RaceLaps::Untimed,
            track: bl1(),
            ..Default::default()
        }
        .into(),
        now,
    );
    assert_eq!(
        out.events,
        [
            DirectorEvent::RaceEnded(RaceEnded {
                round: 1,
                total: None,
            }),
            DirectorEvent::RaceStarted(RaceStarted),
        ]
    );

    let out = director.end();
    assert_eq!(commands(&out), ["/end"]);
}

#[test]
fn restrictions_and_mod_handicaps_are_applied() {
    let mod_car = Vehicle::Mod(0x1D_FF72);
    let config = DirectorConfig::untimed(bl1())
        .vehicle(
            AllowedVehicle::new(Vehicle::Xfr)
                .mass(50)
                .intake_restriction(20),
        )
        .vehicle(AllowedVehicle::new(mod_car).handicap(Handicap::new(250, 60)));

    let mut world = World::new();
    let mut director = Director::new();
    let now = Instant::now();
    let _ = world.apply(&lobby(bl1()));

    let out = director.apply(config, &world, now);
    let alc_pos = out.packets.iter().position(|p| {
        matches!(
            p,
            Packet::Small(Small {
                subt: SmallType::Alc(_),
                ..
            })
        )
    });
    let plc_pos = out.packets.iter().position(|p| matches!(p, Packet::Plc(_)));
    assert!(alc_pos < plc_pos, "SmallType::Alc should precede Plc");

    let alc = out.packets.iter().find_map(|p| match p {
        Packet::Small(Small {
            subt: SmallType::Alc(cars),
            ..
        }) => Some(cars),
        _ => None,
    });
    let plc = out.packets.iter().find_map(|p| match p {
        Packet::Plc(plc) => Some(plc),
        _ => None,
    });
    let mal = out.packets.iter().find_map(|p| match p {
        Packet::Mal(mal) => Some(mal),
        _ => None,
    });
    let hcp = out.packets.iter().find_map(|p| match p {
        Packet::Hcp(hcp) => Some(hcp),
        _ => None,
    });

    assert_eq!(alc.unwrap(), &plc.unwrap().cars);
    assert!(plc.unwrap().cars.contains(&Vehicle::Xfr));
    assert!(!plc.unwrap().cars.contains(&Vehicle::Uf1));
    assert!(mal.unwrap().contains(&mod_car));
    let xfr = hcp.unwrap().get(Vehicle::Xfr).unwrap();
    assert_eq!((xfr.h_mass, xfr.h_tres), (50, 20));

    // New connection gets its own Plc.
    let out = feed(&mut world, &mut director, connect(2, "bob"), now);
    assert!(out.packets.iter().any(|p| matches!(
        p,
        Packet::Plc(Plc {
            ucid: ConnectionId(2),
            ..
        })
    )));

    // Mod join gets clamped Plh.
    let out = feed(
        &mut world,
        &mut director,
        Npl {
            plid: PlayerId(1),
            ucid: ConnectionId(2),
            cname: mod_car,
            nump: 1,
            ..Default::default()
        }
        .into(),
        now,
    );
    let plh = out
        .packets
        .iter()
        .find_map(|p| match p {
            Packet::Plh(plh) => Some(plh),
            _ => None,
        })
        .expect("mod handicap sent via Plh");
    assert_eq!(plh.hcaps[0].h_mass, 200);
    assert_eq!(plh.hcaps[0].h_tres, 50);

    // Standard-only vehicle list disables mods and sets both Alc and Plc.
    let out = director.apply(
        DirectorConfig::untimed(bl1()).vehicles([Vehicle::Uf1]),
        &world,
        now,
    );
    assert!(commands(&out).contains(&"/allowmods no".to_owned()));
    let alc = out
        .packets
        .iter()
        .find_map(|p| match p {
            Packet::Small(Small {
                subt: SmallType::Alc(cars),
                ..
            }) => Some(cars),
            _ => None,
        })
        .expect("SmallType::Alc sent for standard-only vehicle list");
    let plc = out
        .packets
        .iter()
        .find_map(|p| match p {
            Packet::Plc(plc) => Some(plc),
            _ => None,
        })
        .unwrap();
    assert_eq!(alc, &plc.cars);
    assert!(alc.contains(&Vehicle::Uf1));
    assert!(!alc.contains(&Vehicle::Xfr));

    // Default empty vehicle list allows all cars in both Alc and Plc and clears handicaps.
    let out = director.apply(DirectorConfig::untimed(bl1()), &world, now);
    let alc = out
        .packets
        .iter()
        .find_map(|p| match p {
            Packet::Small(Small {
                subt: SmallType::Alc(cars),
                ..
            }) => Some(cars),
            _ => None,
        })
        .expect("SmallType::Alc sent for empty vehicle list");
    let plc = out
        .packets
        .iter()
        .find_map(|p| match p {
            Packet::Plc(plc) => Some(plc),
            _ => None,
        })
        .unwrap();
    assert_eq!(*alc, PlcAllowedCarsSet::all());
    assert_eq!(plc.cars, PlcAllowedCarsSet::all());
}

#[test]
fn practice_to_qualifying_to_race_with_grace_and_advance() {
    let mut world = World::new();
    let mut lobby_ctrl = Director::new();
    let t0 = Instant::now();
    let _ = world.apply(&lobby(bl1()));
    let _ = world.apply(&connect(1, "alice"));

    let config = DirectorConfig::untimed(bl1())
        .laps(RaceLaps::Laps(3))
        .practice(Duration::from_secs(30))
        .qual_mins(5)
        .rounds(2)
        .auto_end(Duration::from_secs(60), Some(Duration::from_secs(10)));

    let out = lobby_ctrl.apply(config, &world, t0);
    assert!(commands(&out).contains(&"/laps 0".to_owned()));
    assert!(commands(&out).contains(&"/qual 0".to_owned()));
    assert_eq!(
        out.events,
        [DirectorEvent::Ready(Ready {
            next: NextStage::Practice
        })]
    );

    // Practice starts -> PracticeStarted.
    let out = feed(
        &mut world,
        &mut lobby_ctrl,
        Rst {
            track: bl1(),
            racelaps: RaceLaps::Practice,
            ..Default::default()
        }
        .into(),
        t0,
    );
    assert_eq!(
        out.events,
        [DirectorEvent::PracticeStarted(PracticeStarted {
            duration: Duration::from_secs(30),
            ends_at: t0 + Duration::from_secs(30),
        })]
    );
    assert_eq!(
        lobby_ctrl.next_deadline(),
        Some(t0 + Duration::from_secs(30))
    );

    // Practice timer elapses -> PracticeEnded + /qual 5 + /qualify.
    let t1 = t0 + Duration::from_secs(30);
    let out = lobby_ctrl.tick(&world, t1);
    assert_eq!(out.events, [DirectorEvent::PracticeEnded(PracticeEnded)]);
    assert!(commands(&out).contains(&"/qual 5".to_owned()));
    assert!(commands(&out).contains(&"/qualify".to_owned()));

    // Qualifying starts -> QualifyingStarted.
    let out = feed(
        &mut world,
        &mut lobby_ctrl,
        Rst {
            track: bl1(),
            racelaps: RaceLaps::Laps(3),
            qualmins: 5,
            ..Default::default()
        }
        .into(),
        t1,
    );
    assert_eq!(
        out.events,
        [DirectorEvent::QualifyingStarted(QualifyingStarted {
            duration: Duration::from_secs(300),
            ends_at: t1 + Duration::from_secs(300),
        })]
    );

    // Advance skips qualifying -> QualifyingEnded + /qual 0 + /restart.
    let out = lobby_ctrl.advance();
    assert_eq!(
        out.events,
        [DirectorEvent::QualifyingEnded(QualifyingEnded)]
    );
    assert!(commands(&out).contains(&"/qual 0".to_owned()));
    assert!(commands(&out).contains(&"/restart".to_owned()));

    // Race starts -> RaceStarted.
    let out = feed(
        &mut world,
        &mut lobby_ctrl,
        Rst {
            track: bl1(),
            racelaps: RaceLaps::Laps(3),
            qualmins: 0,
            ..Default::default()
        }
        .into(),
        t1,
    );
    assert_eq!(out.events, [DirectorEvent::RaceStarted(RaceStarted)]);

    // Only driver joins and finishes -> GraceShortened to 10s settle.
    let _ = feed(
        &mut world,
        &mut lobby_ctrl,
        Npl {
            ucid: ConnectionId(1),
            plid: PlayerId(1),
            nump: 1,
            ..Default::default()
        }
        .into(),
        t1,
    );
    let out = feed(
        &mut world,
        &mut lobby_ctrl,
        Fin {
            plid: PlayerId(1),
            ..Default::default()
        }
        .into(),
        t1,
    );
    assert_eq!(
        out.events,
        [DirectorEvent::GraceShortened(GraceShortened {
            until: t1 + Duration::from_secs(10),
        })]
    );
    assert_eq!(
        lobby_ctrl.next_deadline(),
        Some(t1 + Duration::from_secs(10))
    );

    // Grace expires on round 1 of 2 -> sends /restart into round 2.
    let t2 = t1 + Duration::from_secs(10);
    let out = lobby_ctrl.tick(&world, t2);
    assert_eq!(commands(&out), ["/restart"]);

    // Round 2 starts via Rst -> RaceEnded (1/2) then RaceStarted.
    let out = feed(
        &mut world,
        &mut lobby_ctrl,
        Rst {
            track: bl1(),
            racelaps: RaceLaps::Laps(3),
            qualmins: 0,
            ..Default::default()
        }
        .into(),
        t2,
    );
    assert_eq!(
        out.events,
        [
            DirectorEvent::RaceEnded(RaceEnded {
                round: 1,
                total: Some(2),
            }),
            DirectorEvent::RaceStarted(RaceStarted),
        ]
    );
    assert_eq!(lobby_ctrl.status().rounds, Some((1, 2)));

    // Advance on final round (2 of 2) -> sends /end.
    let out = lobby_ctrl.advance();
    assert_eq!(commands(&out), ["/end"]);

    // Returning to lobby emits final RaceEnded (2/2).
    let out = feed(&mut world, &mut lobby_ctrl, lobby(bl1()), t2);
    assert!(matches!(
        out.events.as_slice(),
        [DirectorEvent::RaceEnded(end), DirectorEvent::Ready(_)] if end.is_final()
    ));
}

#[test]
fn external_restart_during_grace_advances_round_and_cancels_timer() {
    let mut world = World::new();
    let mut director = Director::new();
    let t0 = Instant::now();
    let _ = world.apply(&lobby(bl1()));
    let _ = world.apply(&connect(1, "alice"));
    let _ = world.apply(&connect(2, "bob"));

    let grace = Duration::from_secs(60);
    let settle = Duration::from_secs(10);
    let config = DirectorConfig::untimed(bl1())
        .laps(RaceLaps::Laps(3))
        .rounds(2)
        .auto_end(grace, Some(settle));

    let out = director.apply(config, &world, t0);
    assert_eq!(
        out.events,
        [DirectorEvent::Ready(Ready {
            next: NextStage::Race
        })]
    );

    // Start round 1 of 2.
    let race_rst = || {
        Rst {
            track: bl1(),
            racelaps: RaceLaps::Laps(3),
            qualmins: 0,
            ..Default::default()
        }
        .into()
    };
    let out = feed(&mut world, &mut director, race_rst(), t0);
    assert_eq!(out.events, [DirectorEvent::RaceStarted(RaceStarted)]);
    assert_eq!(
        director.status().phase,
        DirectorPhase::Racing { grace_until: None }
    );
    assert_eq!(director.status().rounds, Some((0, 2)));

    // Two drivers join; first finisher triggers the post-finish grace period.
    let _ = feed(
        &mut world,
        &mut director,
        Npl {
            ucid: ConnectionId(1),
            plid: PlayerId(1),
            nump: 1,
            ..Default::default()
        }
        .into(),
        t0,
    );
    let _ = feed(
        &mut world,
        &mut director,
        Npl {
            ucid: ConnectionId(2),
            plid: PlayerId(2),
            nump: 2,
            ..Default::default()
        }
        .into(),
        t0,
    );
    let out = feed(
        &mut world,
        &mut director,
        Fin {
            plid: PlayerId(1),
            ..Default::default()
        }
        .into(),
        t0,
    );
    let original_deadline = t0 + grace;
    assert_eq!(
        out.events,
        [DirectorEvent::GraceStarted(GraceStarted {
            until: original_deadline,
        })]
    );
    assert_eq!(
        director.status().phase,
        DirectorPhase::Racing {
            grace_until: Some(original_deadline),
        }
    );
    assert_eq!(director.status().rounds, Some((0, 2)));
    assert_eq!(director.next_deadline(), Some(original_deadline));

    // Before deadline elapses, players vote to /restart early -> external IS_RST arrives.
    let t1 = t0 + Duration::from_secs(15);
    let out = feed(&mut world, &mut director, race_rst(), t1);
    assert!(out.packets.is_empty());
    assert_eq!(
        out.events,
        [
            DirectorEvent::RaceEnded(RaceEnded {
                round: 1,
                total: Some(2),
            }),
            DirectorEvent::RaceStarted(RaceStarted),
        ]
    );
    assert_eq!(director.status().rounds, Some((1, 2)));
    assert_eq!(
        director.status().phase,
        DirectorPhase::Racing { grace_until: None }
    );
    assert!(director.next_deadline().is_none());

    // Advancing time past the original deadline must not fire a stale /restart or /end.
    let out = director.tick(&world, original_deadline + Duration::from_secs(1));
    assert!(out.is_empty());
    assert_eq!(
        director.status().phase,
        DirectorPhase::Racing { grace_until: None }
    );
    assert_eq!(director.status().rounds, Some((1, 2)));

    // Round 2 players join and finish -> triggers final-round /end into the lobby.
    let t2 = original_deadline + Duration::from_secs(30);
    let _ = feed(
        &mut world,
        &mut director,
        Npl {
            ucid: ConnectionId(1),
            plid: PlayerId(1),
            nump: 1,
            ..Default::default()
        }
        .into(),
        t2,
    );
    let out = feed(
        &mut world,
        &mut director,
        Fin {
            plid: PlayerId(1),
            ..Default::default()
        }
        .into(),
        t2,
    );
    let round2_deadline = t2 + settle;
    assert_eq!(
        out.events,
        [DirectorEvent::GraceShortened(GraceShortened {
            until: round2_deadline,
        })]
    );
    assert_eq!(
        director.status().phase,
        DirectorPhase::Racing {
            grace_until: Some(round2_deadline),
        }
    );

    let out = director.tick(&world, round2_deadline);
    assert_eq!(commands(&out), ["/end"]);

    let out = feed(&mut world, &mut director, lobby(bl1()), round2_deadline);
    assert_eq!(
        out.events,
        [
            DirectorEvent::RaceEnded(RaceEnded {
                round: 2,
                total: Some(2),
            }),
            DirectorEvent::Ready(Ready {
                next: NextStage::Race
            }),
        ]
    );
    assert_eq!(
        director.status().phase,
        DirectorPhase::Ready {
            next: NextStage::Race
        }
    );
}
