//! [`Service`]: one update function over its own state.

#[cfg(feature = "ui")]
use std::collections::HashMap;
use std::{
    any::Any,
    time::{Duration, Instant},
};

#[cfg(feature = "ui")]
use insim::identifiers::ConnectionId;
use insim::{Packet, net::Response};

#[cfg(feature = "ui")]
use crate::ui::{Delivery, Key, Node, Outbox, Screen, Ui, id_pool::ClickIdPool};
use crate::{
    director::{DirectorEvent, DirectorStatus},
    kitcar::effects::Effects,
    world::{World, WorldEvent},
};

/// A game, idle screen or long-lived service run by a
/// [`Host`](crate::kitcar::Host).
///
/// Unlike tower's `Service`, this isn't request/response. It sees every input
/// on the connection, one at a time, with `&mut self`, so state needs no
/// locks. `update` does no I/O: it returns [`Effects`] for the host to carry
/// out. Slow work goes in [`Effects::task`] and comes back as a message.
///
/// Reusable pieces are plain structs held as fields, combined with
/// [`Effects::and`] and [`Effects::map`].
///
/// `view` draws buttons straight from state, so nothing needs
/// syncing. The host redraws after each update and sends only the changes.
/// Per-player UI state (an open dialog, a scroll position) lives in
/// `Component`s placed with `Ui::component`, which the host keeps per
/// player.
pub trait Service: Send + 'static {
    /// Timer payloads, task results and button clicks.
    type Msg: Clone + Send + 'static;

    /// React to one input.
    fn update(&mut self, input: Input<Self::Msg>, cx: &Context<'_>) -> Effects<Self::Msg>;

    /// Draw one player's buttons. Clicks arrive as [`Input::Msg`]. Never
    /// called for the local connection (UCID 0).
    #[cfg(feature = "ui")]
    fn view(
        &self,
        ucid: ConnectionId,
        ui: &mut Ui<'_, Self::Msg>,
        cx: &Context<'_>,
    ) -> Option<Node<Self::Msg>> {
        let _ = (ucid, ui, cx);
        None
    }
}

/// One input to a [`Service`], in the order the host received it.
#[derive(Debug)]
#[non_exhaustive]
pub enum Input<M> {
    /// The first input. Arm timers, attach streams, set up the track.
    Started,
    /// A packet from LFS. The world already reflects it.
    Packet(Packet),
    /// A world change caused by the preceding packet, or
    /// [`WorldEvent::Ready`] once the world has caught up after connecting.
    World(WorldEvent),
    /// A lifecycle event from the host's [`Director`](crate::director::Director).
    Director(DirectorEvent),
    /// One of the service's own messages.
    Msg(M),
    /// The last input. Packets returned now are still sent; timers and tasks
    /// are dropped.
    Stopping,
}

impl<M> Input<M> {
    pub(crate) fn map<N>(self, f: impl FnOnce(M) -> N) -> Input<N> {
        match self {
            Self::Started => Input::Started,
            Self::Packet(packet) => Input::Packet(packet),
            Self::World(event) => Input::World(event),
            Self::Director(event) => Input::Director(event),
            Self::Msg(msg) => Input::Msg(f(msg)),
            Self::Stopping => Input::Stopping,
        }
    }
    /// The packet, if any.
    pub fn packet(&self) -> Option<&Packet> {
        match self {
            Self::Packet(packet) => Some(packet),
            _ => None,
        }
    }
    /// The world event, if any.
    pub fn world(&self) -> Option<&WorldEvent> {
        match self {
            Self::World(event) => Some(event),
            _ => None,
        }
    }
    /// The director event, if any.
    pub fn director(&self) -> Option<&DirectorEvent> {
        match self {
            Self::Director(event) => Some(event),
            _ => None,
        }
    }
}

/// Read-only context for one [`Service::update`] or `Service::view`.
#[derive(Debug, Clone, Copy)]
pub struct Context<'a> {
    world: &'a World,
    director: DirectorStatus<'a>,
    now: Instant,
}

impl<'a> Context<'a> {
    /// For calling `update` directly, as tests do.
    pub fn new(world: &'a World, now: Instant) -> Self {
        Self {
            world,
            director: DirectorStatus::default(),
            now,
        }
    }
    /// With a director status to read, as the host gives every service.
    /// Tests build a [`DirectorStatus`] directly.
    pub fn with_director(mut self, director: DirectorStatus<'a>) -> Self {
        self.director = director;
        self
    }
    /// What the host's [`Director`](crate::director::Director) is doing: current phase
    /// and active config.
    pub fn director(&self) -> DirectorStatus<'a> {
        self.director
    }
    /// The server mirror, already updated for this input.
    pub fn world(&self) -> &'a World {
        self.world
    }
    /// The time of this input. Use it over `Instant::now()` to keep updates
    /// deterministic.
    pub fn now(&self) -> Instant {
        self.now
    }

    /// Return an effect that sends a packet after this update.
    pub fn packet<M: Send + 'static>(&self, packet: impl Into<Packet>) -> Effects<M> {
        Effects::new().packet(packet)
    }

    /// Return an effect that sends a request and delivers the first reply as a message.
    pub fn request<T: Response, M: Send + 'static>(
        &self,
        packet: impl Into<Packet>,
        map: impl FnOnce(insim::Result<T>) -> M + Send + 'static,
    ) -> Effects<M> {
        Effects::new().request(packet, map)
    }

    /// Return an effect that collects replies until the default quiet period elapses.
    pub fn request_all<T: Response, M: Send + 'static>(
        &self,
        packet: impl Into<Packet>,
        map: impl FnOnce(insim::Result<Vec<T>>) -> M + Send + 'static,
    ) -> Effects<M> {
        Effects::new().request_all(packet, map)
    }

    /// Like [`Self::request_all`], with an explicit quiet period.
    pub fn request_all_within<T: Response, M: Send + 'static>(
        &self,
        packet: impl Into<Packet>,
        quiet: Duration,
        map: impl FnOnce(insim::Result<Vec<T>>) -> M + Send + 'static,
    ) -> Effects<M> {
        Effects::new().request_all_within(packet, quiet, map)
    }
}

pub(crate) type AnyMsg = Box<dyn Any + Send>;
/// One click-id pool per connection, shared by every service drawing on it.
#[cfg(feature = "ui")]
pub(crate) type Pools = HashMap<ConnectionId, ClickIdPool>;

/// A service with its message type erased, so the host can hold several, plus
/// its per-player screens.
pub(crate) trait ErasedService: Send {
    fn update(
        &mut self,
        input: Input<AnyMsg>,
        cx: &Context<'_>,
        #[cfg(feature = "ui")] pools: &mut Pools,
    ) -> Effects<AnyMsg>;
    /// Deliver a message to the components placed with `key`, for one player
    /// or all.
    #[cfg(feature = "ui")]
    fn send(
        &mut self,
        ucid: Option<ConnectionId>,
        key: &dyn Key,
        msg: &dyn Any,
        cx: &Context<'_>,
    ) -> Effects<AnyMsg>;
    /// Where components on this service's screens send their task and timer
    /// results. Given once, before the service starts.
    #[cfg(feature = "ui")]
    fn set_outbox(&mut self, outbox: Outbox);
    /// A component's task or timer result, back from the outbox.
    #[cfg(feature = "ui")]
    fn deliver(&mut self, delivery: Delivery, cx: &Context<'_>) -> Effects<AnyMsg>;
    #[cfg(feature = "ui")]
    fn needs_render(&self) -> bool;
    /// The earliest redraw a view asked for with
    /// [`Ui::redraw_at`](crate::ui::Ui::redraw_at).
    #[cfg(feature = "ui")]
    fn redraw_at(&self) -> Option<Instant>;
    /// The service's type, for logs.
    fn name(&self) -> &'static str;
    /// Redraw what changed. Returns the buttons, and the effects of anything
    /// components reported to the view as they mounted.
    #[cfg(feature = "ui")]
    fn render(&mut self, cx: &Context<'_>, pools: &mut Pools) -> (Vec<Packet>, Effects<AnyMsg>);
    /// Remove every button this service has drawn.
    #[cfg(feature = "ui")]
    fn clear(&mut self, pools: &mut Pools) -> Vec<Packet>;
}

pub(crate) struct Typed<S: Service> {
    service: S,
    #[cfg(feature = "ui")]
    screens: HashMap<ConnectionId, Screen<S::Msg>>,
    // State changed, so every screen needs redrawing.
    #[cfg(feature = "ui")]
    dirty: bool,
    #[cfg(feature = "ui")]
    outbox: Option<Outbox>,
}

impl<S: Service> Typed<S> {
    pub(crate) fn new(service: S) -> Self {
        Self {
            service,
            #[cfg(feature = "ui")]
            screens: HashMap::new(),
            #[cfg(feature = "ui")]
            dirty: true,
            #[cfg(feature = "ui")]
            outbox: None,
        }
    }
    fn run(&mut self, input: Input<S::Msg>, cx: &Context<'_>) -> Effects<AnyMsg> {
        #[cfg(feature = "ui")]
        {
            self.dirty = true;
        }
        self.service
            .update(input, cx)
            .map(|msg| Box::new(msg) as AnyMsg)
    }
    #[cfg(feature = "ui")]
    fn run_all(&mut self, msgs: Vec<S::Msg>, cx: &Context<'_>) -> Effects<AnyMsg> {
        msgs.into_iter().fold(Effects::new(), |effects, msg| {
            effects.and(self.run(Input::Msg(msg), cx))
        })
    }
}

impl<S: Service> ErasedService for Typed<S> {
    fn update(
        &mut self,
        input: Input<AnyMsg>,
        cx: &Context<'_>,
        #[cfg(feature = "ui")] pools: &mut Pools,
    ) -> Effects<AnyMsg> {
        let input = input.map(|msg| {
            *msg.downcast::<S::Msg>()
                .expect("the host only delivers a service its own messages")
        });
        // Button packets also become messages from the view or its components.
        #[cfg(feature = "ui")]
        let clicked = match &input {
            Input::Packet(
                packet @ (Packet::Btc(insim::insim::Btc { ucid, .. })
                | Packet::Btt(insim::insim::Btt { ucid, .. })
                | Packet::Bfn(insim::insim::Bfn { ucid, .. })),
            ) => match (self.screens.get_mut(ucid), pools.get_mut(ucid)) {
                (Some(screen), Some(pool)) => screen.handle(packet, pool),
                _ => Vec::new(),
            },
            _ => Vec::new(),
        };
        let effects = self.run(input, cx);
        #[cfg(feature = "ui")]
        {
            effects.and(self.run_all(clicked, cx))
        }
        #[cfg(not(feature = "ui"))]
        {
            effects
        }
    }

    #[cfg(feature = "ui")]
    fn send(
        &mut self,
        ucid: Option<ConnectionId>,
        key: &dyn Key,
        msg: &dyn Any,
        cx: &Context<'_>,
    ) -> Effects<AnyMsg> {
        let mut msgs = Vec::new();
        for (screen_ucid, screen) in &mut self.screens {
            if ucid.is_none_or(|ucid| ucid == *screen_ucid) {
                msgs.extend(screen.send(key, msg));
            }
        }
        self.run_all(msgs, cx)
    }

    #[cfg(feature = "ui")]
    fn set_outbox(&mut self, outbox: Outbox) {
        self.outbox = Some(outbox);
    }

    #[cfg(feature = "ui")]
    fn deliver(&mut self, delivery: Delivery, cx: &Context<'_>) -> Effects<AnyMsg> {
        let msgs = match self.screens.get_mut(&delivery.ucid()) {
            Some(screen) => screen.deliver(delivery),
            None => Vec::new(),
        };
        self.run_all(msgs, cx)
    }

    #[cfg(feature = "ui")]
    fn needs_render(&self) -> bool {
        self.dirty || self.screens.values().any(Screen::is_dirty)
    }

    fn name(&self) -> &'static str {
        std::any::type_name::<S>()
    }

    #[cfg(feature = "ui")]
    fn redraw_at(&self) -> Option<Instant> {
        self.screens.values().filter_map(Screen::redraw_at).min()
    }

    #[cfg(feature = "ui")]
    fn render(&mut self, cx: &Context<'_>, pools: &mut Pools) -> (Vec<Packet>, Effects<AnyMsg>) {
        // Excludes the server's own connection (UCID 0).
        let connections: Vec<ConnectionId> = cx.world().connections().map(|c| c.ucid).collect();
        // Players who left take their buttons with them.
        self.screens.retain(|ucid, _| connections.contains(ucid));
        let mut packets = Vec::new();
        let mut raised = Vec::new();
        for ucid in connections {
            let outbox = &self.outbox;
            let screen = self.screens.entry(ucid).or_insert_with(|| match outbox {
                Some(outbox) => Screen::with_outbox(ucid, outbox.clone()),
                None => Screen::new(ucid),
            });
            let due = screen.redraw_at().is_some_and(|at| at <= cx.now());
            if !(self.dirty || screen.is_dirty() || due) {
                continue;
            }
            let pool = pools.entry(ucid).or_insert_with(ClickIdPool::new);
            let service = &self.service;
            packets.extend(screen.render(pool, cx.now(), |ui| service.view(ucid, ui, cx)));
            raised.extend(screen.take_messages());
        }
        self.dirty = false;
        let effects = self.run_all(raised, cx);
        (packets, effects)
    }

    #[cfg(feature = "ui")]
    fn clear(&mut self, pools: &mut Pools) -> Vec<Packet> {
        let mut packets = Vec::new();
        for (ucid, mut screen) in self.screens.drain() {
            if let Some(pool) = pools.get_mut(&ucid) {
                packets.extend(screen.clear(pool));
            }
        }
        packets
    }
}
