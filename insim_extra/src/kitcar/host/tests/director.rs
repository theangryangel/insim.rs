//! Services reading, steering, and receiving events from the host's director.

use insim::insim::{Axi, Mso, MsoUserType, Mst, Ncn, RaceInProgress, Sta};

use super::*;
use crate::director::{DirectorCommand, DirectorConfig, DirectorEvent, DirectorPhase, Layout};

/// Applies a config on start and reports director status & events via chat.
struct DriverService {
    initial: Option<DirectorConfig>,
}

impl Service for DriverService {
    type Msg = ();
    fn update(&mut self, input: Input<()>, cx: &Context<'_>) -> Effects<()> {
        let say = |text: String| Effects::new().message(text, ConnectionId::ALL);
        match input {
            Input::Started => {
                if let Some(config) = self.initial.take() {
                    Effects::new().director(DirectorCommand::apply(config))
                } else {
                    say(format!(
                        "watch ready {}",
                        matches!(cx.director().phase, DirectorPhase::Ready { .. })
                    ))
                }
            },
            Input::World(WorldEvent::TrackChanged(_)) => say(format!(
                "watch ready {}",
                matches!(cx.director().phase, DirectorPhase::Ready { .. })
            )),
            Input::Director(DirectorEvent::Ready(_)) => say("watch event Ready".into()),
            _ => Effects::none(),
        }
    }
}

/// The next chat line from the watcher service.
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
async fn services_read_the_director_and_receive_ready_events() {
    tokio::time::timeout(Duration::from_secs(10), async {
        let (session, mut lfs) = pair().await;
        let host = Host::spawn(session);
        let fe1x = "FE1X".parse().unwrap();

        let _driver = host
            .start(DriverService {
                initial: Some(DirectorConfig::untimed(fe1x)),
            })
            .await
            .unwrap();
        let _watcher = host.start(DriverService { initial: None }).await.unwrap();
        assert_eq!(watched(&mut lfs).await, "watch ready false");

        // A player, then the lobby: the director sets it up before services
        // see TrackChanged, and delivers DirectorEvent::Ready to both.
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

        let mut lines = Vec::new();
        for _ in 0..4 {
            lines.push(watched(&mut lfs).await);
        }
        assert_eq!(
            lines.iter().filter(|l| *l == "watch ready true").count(),
            2,
            "{lines:?}"
        );
        assert_eq!(
            lines.iter().filter(|l| *l == "watch event Ready").count(),
            2,
            "{lines:?}"
        );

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
    mut on_axi: impl FnMut(insim::identifiers::RequestId) -> Option<Axi>,
) {
    loop {
        match lfs.recv().await.expect("host closed the connection") {
            Packet::Mst(Mst { msg, .. }) if msg == want => return,
            Packet::Tiny(Tiny {
                subt: TinyType::Axi,
                reqi,
            }) if reqi.0 > 0 => {
                if let Some(axi) = on_axi(reqi) {
                    lfs.send(axi).await;
                }
            },
            _ => {},
        }
    }
}

fn system_mso(msg: &str) -> Mso {
    Mso {
        usertype: MsoUserType::System,
        msg: msg.into(),
        ..Default::default()
    }
}

#[tokio::test]
async fn layout_rotation_waits_for_track_loaded_clear_and_axload() {
    tokio::time::timeout(Duration::from_secs(10), async {
        let (session, mut lfs) = pair().await;
        let host = Host::spawn(session);
        let we2x = "WE2X".parse().unwrap();
        let ky1x = "KY1X".parse().unwrap();
        let target = "Lake Kyoto Loop V1.1";

        let _driver = host
            .start(DriverService {
                initial: Some(DirectorConfig::untimed(ky1x).layout(Layout::Axload(target.into()))),
            })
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
        expect_mst(&mut lfs, "/laps no", |_| None).await;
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

        // Confirm load with Track loaded -> director emits Ready to service.
        lfs.send(system_mso("Track loaded (KY1X)")).await;
        assert_eq!(watched(&mut lfs).await, "watch event Ready");

        host.shutdown().await.unwrap();
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn host_loading_track_retries_clear_and_sends_layout_objects() {
    use insim::core::object::{ObjectCoordinate, ObjectInfo, Raw};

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

        let _driver = host
            .start(DriverService {
                initial: Some(
                    DirectorConfig::untimed(ky1x)
                        .layout(Layout::Objects(vec![ObjectInfo::Unknown(raw)])),
                ),
            })
            .await
            .unwrap();

        lfs.send(Sta {
            track: ky1x,
            raceinprog: RaceInProgress::No,
            ..Default::default()
        })
        .await;

        // First /axclear is rejected with "Host is loading track".
        expect_mst(&mut lfs, "/axclear", |_| None).await;
        lfs.send(system_mso("Host is loading track")).await;
        lfs.send(system_mso("Track loaded (KY1X)")).await;

        // Director retries /axclear; track is empty so Tiny::Axi probe confirms clear.
        expect_mst(&mut lfs, "/axclear", |_| None).await;
        loop {
            match lfs.recv().await.unwrap() {
                Packet::Tiny(Tiny {
                    subt: TinyType::Axi,
                    reqi,
                }) if reqi.0 > 0 => {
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
        assert_eq!(watched(&mut lfs).await, "watch event Ready");

        host.shutdown().await.unwrap();
    })
    .await
    .unwrap();
}
