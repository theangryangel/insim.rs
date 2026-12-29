//! The host end to end, against a fake LFS.

use std::time::Duration;

use insim::{
    Packet,
    identifiers::ConnectionId,
    insim::{Mtc, Tiny, TinyType},
    test::{Lfs, pair},
};

use super::*;
use crate::{
    kitcar::{
        Effects,
        service::{Context, Input},
    },
    world::WorldEvent,
};

#[derive(Debug, PartialEq)]
struct TickKey;

#[derive(Debug, Clone)]
enum Msg {
    Tick,
    Loaded(u32),
}

/// Announces every step it sees, so the fake LFS can follow along.
struct Probe(&'static str);

impl Service for Probe {
    type Msg = Msg;
    fn update(&mut self, input: Input<Msg>, cx: &Context<'_>) -> Effects<Msg> {
        let say = |text: String| Effects::new().message(text, ConnectionId::ALL);
        let name = self.0;
        match input {
            Input::Started => say(format!("{name} started")).schedule_after(
                TickKey,
                Duration::from_millis(20),
                Msg::Tick,
            ),
            Input::Msg(Msg::Tick) => say(format!("{name} tick")).task(|_| async { Msg::Loaded(7) }),
            Input::Msg(Msg::Loaded(n)) => say(format!("{name} loaded {n}")),
            Input::World(WorldEvent::Ready(_)) => {
                say(format!("{name} ready {}", cx.world().is_ready()))
            },
            Input::Packet(Packet::Tiny(Tiny {
                subt: TinyType::Ping,
                ..
            })) => say(format!("{name} pong")).stop(),
            Input::Stopping => say(format!("{name} bye")),
            _ => Effects::none(),
        }
    }
}

/// The next chat line from the host, skipping its own startup requests.
async fn line(lfs: &mut Lfs) -> String {
    loop {
        match lfs.recv().await.expect("host closed the connection") {
            Packet::Mtc(Mtc { text, .. }) => return text,
            Packet::Tiny(Tiny { reqi, .. }) if reqi.0 != 0 => {},
            other => panic!("unexpected {other:?}"),
        }
    }
}

#[tokio::test]
async fn modes_get_timers_tasks_ready_and_stop_in_order() {
    tokio::time::timeout(Duration::from_secs(10), async {
        let (session, mut lfs) = pair().await;
        let host = Host::spawn(session);
        // The startup requests end with a ping.
        let ping = loop {
            if let Some(Packet::Tiny(Tiny {
                subt: TinyType::Ping,
                reqi,
            })) = lfs.recv().await
            {
                break reqi;
            }
        };
        let service = host.start(Probe("a")).await.unwrap();

        assert_eq!(line(&mut lfs).await, "a started");
        assert_eq!(line(&mut lfs).await, "a tick");
        assert_eq!(line(&mut lfs).await, "a loaded 7");
        // Its reply means every startup reply is in.
        lfs.send(Tiny {
            subt: TinyType::Reply,
            reqi: ping,
        })
        .await;
        assert_eq!(line(&mut lfs).await, "a ready true");

        service.stop().await;
        assert_eq!(line(&mut lfs).await, "a bye");

        // A new service on the same connection, without reconnecting.
        let mut service = host.start(Probe("b")).await.unwrap();
        assert_eq!(line(&mut lfs).await, "b started");
        assert_eq!(line(&mut lfs).await, "b tick");
        assert_eq!(line(&mut lfs).await, "b loaded 7");
        // A service can stop itself.
        lfs.send(TinyType::Ping).await;
        assert_eq!(line(&mut lfs).await, "b pong");
        assert_eq!(line(&mut lfs).await, "b bye");
        service.finished().await;

        host.shutdown().await.unwrap();
        let close: Tiny = lfs.expect().await;
        assert_eq!(close.subt, TinyType::Close);
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn a_closed_connection_stops_modes_and_ends_the_host() {
    tokio::time::timeout(Duration::from_secs(10), async {
        let (session, lfs) = pair().await;
        let mut host = Host::spawn(session);
        let mut service = host.start(Probe("a")).await.unwrap();
        drop(lfs);
        service.finished().await;
        // The connection ended rather than being shut down.
        let _ = host.closed().await;
        assert!(matches!(host.closed().await, Err(HostError::Closed)));
        assert!(matches!(
            host.start(Probe("late")).await,
            Err(HostError::Closed)
        ));
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn services_can_send_requests_and_collect_replies() {
    use insim::insim::{Axi, Ncn};

    #[derive(Debug, Clone)]
    enum ReqMsg {
        Layout(Option<String>),
        Conns(Vec<String>),
    }

    struct Requester;

    impl Service for Requester {
        type Msg = ReqMsg;
        fn update(&mut self, input: Input<ReqMsg>, cx: &Context<'_>) -> Effects<ReqMsg> {
            match input {
                Input::Started => cx.request(TinyType::Axi, |res: insim::Result<Axi>| {
                    ReqMsg::Layout(res.ok().and_then(|axi| axi.lname))
                }),
                Input::Msg(ReqMsg::Layout(name)) => Effects::new()
                    .message(
                        format!("axi {}", name.unwrap_or_default()),
                        ConnectionId::ALL,
                    )
                    .and(cx.request_all_within(
                        TinyType::Ncn,
                        Duration::from_millis(200),
                        |res: insim::Result<Vec<Ncn>>| {
                            ReqMsg::Conns(
                                res.unwrap_or_default()
                                    .into_iter()
                                    .map(|ncn| ncn.uname)
                                    .collect(),
                            )
                        },
                    )),
                Input::Msg(ReqMsg::Conns(names)) => {
                    Effects::new().message(format!("ncns {}", names.join(",")), ConnectionId::ALL)
                },
                Input::Packet(Packet::Tiny(Tiny {
                    subt: TinyType::Ping,
                    ..
                })) => cx.packet(Mtc::new(ConnectionId::ALL, "still dispatching")),
                _ => Effects::none(),
            }
        }
    }

    tokio::time::timeout(Duration::from_secs(10), async {
        let (session, mut lfs) = pair().await;
        let host = Host::spawn(session);
        // Drain World::startup() packets (ending with startup Ping).
        loop {
            if let Some(Packet::Tiny(Tiny {
                subt: TinyType::Ping,
                ..
            })) = lfs.recv().await
            {
                break;
            }
        }

        let _service = host.start(Requester).await.unwrap();

        // Host allocates a ReqI in 128..=255 for TinyType::Axi.
        let axi_req: Tiny = lfs.expect().await;
        assert_eq!(axi_req.subt, TinyType::Axi);
        assert!(axi_req.reqi.0 >= 128, "expected reserved reqi: {axi_req:?}");

        lfs.send(TinyType::Ping).await;
        assert_eq!(line(&mut lfs).await, "still dispatching");

        lfs.send(Axi {
            reqi: axi_req.reqi,
            lname: Some("Lake Kyoto".into()),
            ..Default::default()
        })
        .await;
        assert_eq!(line(&mut lfs).await, "axi Lake Kyoto");

        // Next the service sends request_all_within for TinyType::Ncn.
        let ncn_req: Tiny = lfs.expect().await;
        assert_eq!(ncn_req.subt, TinyType::Ncn);
        assert!(ncn_req.reqi.0 >= 128, "expected reserved reqi: {ncn_req:?}");

        for (ucid, uname) in [(1, "alice"), (2, "bob")] {
            lfs.send(Ncn {
                reqi: ncn_req.reqi,
                ucid: ConnectionId(ucid),
                uname: uname.into(),
                ..Default::default()
            })
            .await;
        }
        assert_eq!(line(&mut lfs).await, "ncns alice,bob");

        host.shutdown().await.unwrap();
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn replaced_tasks_lose_insim_access() {
    use crate::kitcar::TaskContext;

    struct ContextProbe(mpsc::UnboundedSender<TaskContext>);

    impl Service for ContextProbe {
        type Msg = ();

        fn update(&mut self, input: Input<()>, _: &Context<'_>) -> Effects<()> {
            match input {
                Input::Started
                | Input::Packet(Packet::Tiny(Tiny {
                    subt: TinyType::Ping,
                    ..
                })) => {
                    let out = self.0.clone();
                    Effects::new().keyed_task(TickKey, move |cx| async move {
                        out.send(cx).unwrap();
                        std::future::pending::<()>().await;
                    })
                },
                _ => Effects::none(),
            }
        }
    }

    tokio::time::timeout(Duration::from_secs(10), async {
        let (session, mut lfs) = pair().await;
        let host = Host::spawn(session);
        let (out, mut contexts) = mpsc::unbounded_channel();
        let service = host.start(ContextProbe(out)).await.unwrap();
        let old = contexts.recv().await.unwrap();

        lfs.send(TinyType::Ping).await;
        let current = contexts.recv().await.unwrap();
        let chat = |text| Mtc::new(ConnectionId::ALL, text);
        assert!(matches!(
            old.send(chat("stale")).await,
            Err(insim::Error::Disconnected)
        ));
        current.send(chat("current")).await.unwrap();
        assert_eq!(line(&mut lfs).await, "current");

        service.stop().await;
        assert!(matches!(
            current.send(chat("stopped")).await,
            Err(insim::Error::Disconnected)
        ));
        host.shutdown().await.unwrap();
    })
    .await
    .unwrap();
}

mod director;
#[cfg(feature = "ui-flexbox")]
mod ui;
