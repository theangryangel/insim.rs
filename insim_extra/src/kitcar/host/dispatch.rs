//! Handing inputs to the director and services, and carrying out their
//! effects.

use std::{collections::VecDeque, time::Instant};

use insim::Packet;

use super::{Loop, context};
#[cfg(feature = "ui")]
use crate::ui::Delivery;
use crate::{
    director::DirectorOutput,
    kitcar::{
        Effects, TaskContext,
        effects::Effect,
        service::{AnyMsg, Input},
    },
    timers::{self, Job},
    world::Applied,
};

impl Loop {
    pub(super) async fn on_packet(&mut self, packet: Packet) {
        let now = timers::now();
        let Applied { events, requests } = self.world.apply(&packet);
        // Requests the world needs to stay in step.
        for request in requests {
            if let Err(error) = self.connection.send(request).await {
                tracing::warn!(%error, "failed to send a request for the world");
            }
        }
        // Director updates before any service sees the packet.
        let mut director_out = self.director.on_packet(&packet, &self.world, now);
        for event in &events {
            let step = self.director.on_world(event, &self.world, now);
            director_out.packets.extend(step.packets);
            director_out.events.extend(step.events);
        }
        self.send_director_packets(director_out.packets).await;

        let count = self.services.len();
        for index in 0..count {
            if !self.live(index) {
                continue;
            }
            self.deliver(index, Input::Packet(packet.clone())).await;
            for event in &events {
                if !self.live(index) {
                    break;
                }
                self.deliver(index, Input::World(event.clone())).await;
            }
            for event in &director_out.events {
                if !self.live(index) {
                    break;
                }
                self.deliver(index, Input::Director(*event)).await;
            }
        }
        #[cfg(feature = "ui")]
        if let Packet::Cnl(cnl) = &packet {
            // Click ids are per connection, so a reused UCID starts fresh.
            let _ = self.pools.remove(&cnl.ucid);
        }
    }

    pub(super) async fn tick_director(&mut self, now: Instant) {
        let out = self.director.tick(&self.world, now);
        self.finish_director_step(out, now).await;
        self.drive_director(now).await;
    }

    pub(super) async fn deliver(&mut self, index: usize, input: Input<AnyMsg>) {
        let now = timers::now();
        self.deliver_once(index, input, now).await;
        self.drive_director(now).await;
    }

    async fn deliver_once(&mut self, index: usize, input: Input<AnyMsg>, now: Instant) {
        let effects = {
            let cx = context(&self.world, &self.director, now);
            self.services[index].service.update(
                input,
                &cx,
                #[cfg(feature = "ui")]
                &mut self.pools,
            )
        };
        self.apply(index, effects, now).await;
    }

    /// Hand a component's task or timer result to its screen.
    #[cfg(feature = "ui")]
    pub(super) async fn deliver_ui(&mut self, index: usize, delivery: Delivery) {
        let now = timers::now();
        let effects = {
            let cx = context(&self.world, &self.director, now);
            self.services[index].service.deliver(delivery, &cx)
        };
        self.apply(index, effects, now).await;
        self.drive_director(now).await;
    }

    /// Hand the director the commands services just gave it.
    pub(super) async fn drive_director(&mut self, now: Instant) {
        while !self.commands.is_empty() {
            for command in std::mem::take(&mut self.commands) {
                let out = self.director.command(command, &self.world, now);
                self.finish_director_step(out, now).await;
            }
        }
    }

    async fn finish_director_step(&mut self, out: DirectorOutput, now: Instant) {
        self.send_director_packets(out.packets).await;
        if out.events.is_empty() {
            return;
        }
        let count = self.services.len();
        for index in 0..count {
            for event in &out.events {
                if !self.live(index) {
                    break;
                }
                self.deliver_once(index, Input::Director(*event), now).await;
            }
        }
    }

    async fn send_director_packets(&mut self, packets: Vec<Packet>) {
        for packet in packets {
            if let Err(error) = self.connection.send(packet).await {
                tracing::warn!(%error, "failed to send a packet from director");
            }
        }
    }

    pub(super) async fn apply(&mut self, index: usize, effects: Effects<AnyMsg>, now: Instant) {
        let mut queue: VecDeque<_> = effects.items.into();
        while let Some(effect) = queue.pop_front() {
            match effect {
                Effect::Packet(packet) => {
                    if let Err(error) = self.connection.send(packet).await {
                        tracing::warn!(%error, "failed to send a packet from a service");
                    }
                },
                Effect::Request { key, packet, run } => {
                    self.run_job(
                        index,
                        Job::Task {
                            key,
                            run: Box::new(move |cx| run(cx, packet)),
                        },
                        now,
                    );
                },
                Effect::Job(job) => self.run_job(index, job, now),
                #[cfg(feature = "ui")]
                Effect::Send { ucid, key, msg } => {
                    let more = {
                        let cx = context(&self.world, &self.director, now);
                        self.services[index].service.send(ucid, &*key, &*msg, &cx)
                    };
                    // Component replies run before the remaining effects.
                    for effect in more.items.into_iter().rev() {
                        queue.push_front(effect);
                    }
                },
                Effect::Stop => self.services[index].slot.stopping = true,
                Effect::Director(command) => self.commands.push(command),
            }
        }
    }

    fn run_job(&mut self, index: usize, job: Job<AnyMsg, TaskContext>, now: Instant) {
        let requests = self.task_requests.clone();
        let slot = &mut self.services[index].slot;
        let owner = slot.id;
        slot.timers
            .run_with(job, now, |job| TaskContext::new(owner, job, requests));
    }
}
