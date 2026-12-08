//! Services reading and steering the director.

use insim::insim::{Ncn, RaceInProgress, Sta};

use super::*;
use crate::kitcar::director::{Combo, Cycle, DirectorCommand};

/// Reports what it reads of the director.
struct Watcher;

impl Service for Watcher {
    type Msg = ();
    fn update(&mut self, input: Input<()>, cx: &Context<'_>) -> Effects<()> {
        let say = |text: String| Effects::new().message(text, ConnectionId::ALL);
        match input {
            Input::Started => say(format!("watch {}", cx.director().is_some())),
            Input::Packet(Packet::Tiny(Tiny {
                subt: TinyType::Ping,
                ..
            })) => say(format!(
                "watch loading {:?}",
                cx.director().map(|director| director.loading)
            )),
            Input::World(WorldEvent::TrackChanged(_)) => say(format!(
                "watch ready {:?}",
                cx.director().map(|director| director.ready)
            )),
            _ => Effects::none(),
        }
    }
}

/// The next chat line from the watcher, skipping the director's own
/// commands and announcements.
async fn watched(lfs: &mut Lfs) -> String {
    loop {
        if let Packet::Mtc(Mtc { text, .. }) = lfs.recv().await.expect("host closed the connection")
            && text.starts_with("watch")
        {
            return text;
        }
    }
}

#[tokio::test]
async fn services_read_the_director_after_it_has_seen_each_input() {
    tokio::time::timeout(Duration::from_secs(10), async {
        let (session, mut lfs) = pair().await;
        let host = Host::spawn(session);
        let _watcher = host.start(Watcher).await.unwrap();
        assert_eq!(watched(&mut lfs).await, "watch false");

        let fe1x = "FE1X".parse().unwrap();
        host.start_director(RaceDirector::new(Combo::untimed(fe1x)))
            .await
            .unwrap();
        let _late = host.start(Watcher).await.unwrap();
        assert_eq!(watched(&mut lfs).await, "watch true");

        // Wait for the first combo to load.
        loop {
            lfs.send(TinyType::Ping).await;
            let both = [watched(&mut lfs).await, watched(&mut lfs).await];
            if both.iter().all(|line| line == "watch loading Some(false)") {
                break;
            }
        }

        // A player, then the lobby: the director sets it up, and both
        // watchers see it ready on the same input.
        lfs.send(Ncn {
            ucid: ConnectionId(1),
            uname: "driver".into(),
            ..Default::default()
        })
        .await;
        lfs.send(Sta {
            track: fe1x,
            raceinprog: RaceInProgress::No,
            ..Default::default()
        })
        .await;
        assert_eq!(watched(&mut lfs).await, "watch ready Some(true)");
        assert_eq!(watched(&mut lfs).await, "watch ready Some(true)");

        host.shutdown().await.unwrap();
    })
    .await
    .unwrap();
}

/// Asks the director to rotate when pinged.
struct Rotator;

impl Service for Rotator {
    type Msg = ();
    fn update(&mut self, input: Input<()>, _: &Context<'_>) -> Effects<()> {
        match input {
            Input::Packet(Packet::Tiny(Tiny {
                subt: TinyType::Ping,
                ..
            })) => Effects::new().director(DirectorCommand::Rotate),
            _ => Effects::none(),
        }
    }
}

#[tokio::test]
async fn services_steer_the_director() {
    tokio::time::timeout(Duration::from_secs(10), async {
        let (session, mut lfs) = pair().await;
        let host = Host::spawn(session);
        let combo = |track: &str| Combo::untimed(track.parse().unwrap());
        host.start_director(RaceDirector::new(Cycle::new([combo("FE1"), combo("BL1")])))
            .await
            .unwrap();
        let _rotator = host.start(Rotator).await.unwrap();

        lfs.send(TinyType::Ping).await;
        loop {
            if let Packet::Mtc(Mtc { text, .. }) =
                lfs.recv().await.expect("host closed the connection")
                && text.contains("Next track")
            {
                assert_eq!(text, "^3Next track: ^7BL1");
                break;
            }
        }
        host.shutdown().await.unwrap();
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn a_stopped_director_leaves_services_without_one() {
    tokio::time::timeout(Duration::from_secs(10), async {
        let (session, mut lfs) = pair().await;
        let host = Host::spawn(session);
        let fe1x = "FE1X".parse().unwrap();
        host.start_director(RaceDirector::new(Combo::untimed(fe1x)))
            .await
            .unwrap();
        let _watcher = host.start(Watcher).await.unwrap();
        assert_eq!(watched(&mut lfs).await, "watch true");

        host.stop_director().await.unwrap();
        lfs.send(TinyType::Ping).await;
        assert_eq!(watched(&mut lfs).await, "watch loading None");
        // Stopping again does nothing.
        host.stop_director().await.unwrap();

        host.shutdown().await.unwrap();
    })
    .await
    .unwrap();
}

/// Wait for the next `Mst` command matching `want`, answering any `Tiny::Axi`
/// probes along the way with `on_axi`.
async fn expect_mst(
    lfs: &mut Lfs,
    want: &str,
    mut on_axi: impl FnMut(insim::identifiers::RequestId) -> Option<insim::insim::Axi>,
) {
    loop {
        match lfs.recv().await.expect("host closed the connection") {
            Packet::Mst(insim::insim::Mst { msg, .. }) if msg == want => return,
            Packet::Tiny(Tiny {
                subt: TinyType::Axi,
                reqi,
            }) if reqi.0 >= 128 => {
                if let Some(axi) = on_axi(reqi) {
                    lfs.send(axi).await;
                }
            },
            _ => {},
        }
    }
}

async fn wait_for_ready_chat(lfs: &mut Lfs) {
    loop {
        if let Packet::Mtc(Mtc { text, .. }) = lfs.recv().await.expect("host closed the connection")
            && text.contains("/ready")
        {
            return;
        }
    }
}

fn system_mso(msg: &str) -> insim::insim::Mso {
    insim::insim::Mso {
        usertype: insim::insim::MsoUserType::System,
        msg: msg.into(),
        ..Default::default()
    }
}

#[tokio::test]
async fn layout_rotation_waits_for_track_loaded_clear_and_axload() {
    use insim::insim::Axi;

    use crate::kitcar::director::Layout;

    tokio::time::timeout(Duration::from_secs(10), async {
        let (session, mut lfs) = pair().await;
        let host = Host::spawn(session);
        let we2x = "WE2X".parse().unwrap();
        let ky1x = "KY1X".parse().unwrap();
        let target = "Lake Kyoto Loop V1.1";

        host.start_director(RaceDirector::new(
            Combo::untimed(ky1x).layout(Layout::Axload(target.into())),
        ))
        .await
        .unwrap();

        // Start on WE2X with a player -> director switches to KY1X.
        lfs.send(Sta {
            track: we2x,
            raceinprog: RaceInProgress::No,
            ..Default::default()
        })
        .await;
        lfs.send(Ncn {
            ucid: ConnectionId(1),
            uname: "driver".into(),
            ..Default::default()
        })
        .await;
        expect_mst(&mut lfs, "/track KY1X", |_| None).await;

        // TrackChanged arrives; LFS autoloads Mini Oval and finishes with Track loaded.
        lfs.send(Sta {
            track: ky1x,
            raceinprog: RaceInProgress::No,
            ..Default::default()
        })
        .await;
        // Wait until the director's setup message is out (ensuring taps are armed).
        loop {
            if let Packet::Mtc(Mtc { text, .. }) = lfs.recv().await.unwrap()
                && text.contains("loading layout")
            {
                break;
            }
        }
        tokio::task::yield_now().await;
        lfs.send(system_mso("Track loaded (KY1X)")).await;

        // Director probes Axi (sees autoloaded Mini Oval), then clears it.
        expect_mst(&mut lfs, "/axclear", |reqi| {
            Some(Axi {
                reqi,
                numo: 180,
                lname: Some("KY1X_Mini Oval".into()),
                ..Default::default()
            })
        })
        .await;

        // Confirm clear with Tiny::Axc -> director sends /axload.
        lfs.send(Tiny {
            reqi: insim::identifiers::RequestId(0),
            subt: TinyType::Axc,
        })
        .await;
        expect_mst(&mut lfs, &format!("/axload {target}"), |_| None).await;

        // Confirm load with Track loaded -> director announces /ready.
        lfs.send(system_mso("Track loaded (KY1X)")).await;
        wait_for_ready_chat(&mut lfs).await;

        host.shutdown().await.unwrap();
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn host_loading_track_retries_clear_and_sends_layout_objects() {
    use insim::{
        core::object::{ObjectCoordinate, ObjectInfo, Raw},
        insim::Axi,
    };

    use crate::kitcar::director::Layout;

    tokio::time::timeout(Duration::from_secs(10), async {
        let (session, mut lfs) = pair().await;
        let host = Host::spawn(session);
        let ky1x = "KY1X".parse().unwrap();
        let raw = Raw {
            index: 0,
            xyz: ObjectCoordinate::default(),
            flags: 0,
            heading: 0,
        };

        host.start_director(RaceDirector::new(
            Combo::untimed(ky1x).layout(Layout::Objects(vec![ObjectInfo::Unknown(raw)])),
        ))
        .await
        .unwrap();

        lfs.send(Sta {
            track: ky1x,
            raceinprog: RaceInProgress::No,
            ..Default::default()
        })
        .await;
        lfs.send(Ncn {
            ucid: ConnectionId(1),
            uname: "driver".into(),
            ..Default::default()
        })
        .await;

        // First /axclear is rejected with "Host is loading track".
        expect_mst(&mut lfs, "/axclear", |_| None).await;
        lfs.send(system_mso("Host is loading track")).await;
        tokio::time::sleep(Duration::from_millis(20)).await;
        lfs.send(system_mso("Track loaded (KY1X)")).await;

        // Director retries /axclear; track is empty so Tiny::Axi probe confirms clear.
        expect_mst(&mut lfs, "/axclear", |_| None).await;
        loop {
            match lfs.recv().await.unwrap() {
                Packet::Tiny(Tiny {
                    subt: TinyType::Axi,
                    reqi,
                }) if reqi.0 >= 128 => {
                    lfs.send(Axi {
                        reqi,
                        numo: 0,
                        lname: None,
                        ..Default::default()
                    })
                    .await;
                },
                Packet::Axm(_) => break,
                _ => {},
            }
        }
        wait_for_ready_chat(&mut lfs).await;

        host.shutdown().await.unwrap();
    })
    .await
    .unwrap();
}
