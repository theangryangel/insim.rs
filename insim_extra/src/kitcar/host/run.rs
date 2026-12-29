//! The host's loop, and finding who an input is for.

use tokio::sync::mpsc;

use super::{Command, Fired, Loop, Running, Slot, TaskRequest};
#[cfg(feature = "ui")]
use crate::ui::Outbox;
use crate::{
    kitcar::{error::HostError, service::Input},
    timers,
    world::World,
};

impl Loop {
    pub(super) async fn run(
        mut self,
        mut commands: mpsc::Receiver<Command>,
        mut results: mpsc::UnboundedReceiver<Fired>,
        mut task_requests: mpsc::Receiver<TaskRequest>,
    ) -> Result<(), HostError> {
        // What was there before we connected. The world reports Ready once
        // every reply is in.
        for request in World::startup() {
            if let Err(error) = self.connection.send(request).await {
                tracing::warn!(%error, "failed to send a startup request");
            }
        }
        loop {
            #[cfg(feature = "ui")]
            let wake = self.render_at();
            #[cfg(not(feature = "ui"))]
            let wake: Option<std::time::Instant> = None;
            let director_wake = self.director.next_deadline();
            tokio::select! {
                biased;
                command = commands.recv() => match command {
                    Some(Command::Start { mut service, done, reply }) => {
                        let id = self.next_id;
                        tracing::info!(service = service.name(), "service started");
                        self.next_id += 1;
                        #[cfg(feature = "ui")]
                        {
                            let results = self.results_tx.clone();
                            service.set_outbox(Outbox::new(move |delivery| {
                                results.send(Fired::Ui { owner: id, delivery }).is_ok()
                            }));
                        }
                        #[cfg(not(feature = "ui"))]
                        let _ = &mut service;
                        self.services.push(Running {
                            slot: Slot::new(id, &self.results_tx),
                            service,
                            done: Some(done),
                        });
                        let _ = reply.send(id);
                        self.deliver(self.services.len() - 1, Input::Started).await;
                    },
                    Some(Command::Stop { id, reply }) => {
                        if let Some(index) = self.index_of(id) {
                            self.stop(index).await;
                        }
                        let _ = reply.send(());
                    },
                    Some(Command::Shutdown { reply }) => {
                        self.stop_all().await;
                        let _ = reply.send(self.connection.shutdown().await);
                        return Ok(());
                    },
                    // Every `Host` handle is gone, so nothing can start or stop services.
                    None => {
                        self.stop_all().await;
                        let _ = self.connection.shutdown().await;
                        return Ok(());
                    },
                },
                item = self.receiver.recv() => match item {
                    Some(Ok(packet)) => self.on_packet(packet).await,
                    Some(Err(error @ insim::Error::IncompleteDecode { .. })) => {
                        tracing::warn!(%error, "skipping a partially decoded packet");
                    },
                    Some(Err(error)) => {
                        self.stop_all().await;
                        return Err(error.into());
                    },
                    None => {
                        tracing::info!("connection closed");
                        self.stop_all().await;
                        return Ok(());
                    },
                },
                Some(TaskRequest { owner, job, run }) = task_requests.recv() => {
                    if let Some(index) = self.index_of(owner).filter(|&i| self.live(i))
                        && self.services[index].slot.timers.contains(job)
                    {
                        run(&self.connection).await;
                    }
                },
                Some(fired) = results.recv() => match fired {
                    Fired::Job { owner, job, msg } => {
                        if let Some(index) = self.index_of(owner).filter(|&i| self.live(i))
                            && self.services[index].slot.timers.accept(job)
                        {
                            self.deliver(index, Input::Msg(msg)).await;
                        }
                    },
                    #[cfg(feature = "ui")]
                    Fired::Ui { owner, delivery } => {
                        if let Some(index) = self.index_of(owner)
                            && self.live(index)
                        {
                            self.deliver_ui(index, delivery).await;
                        }
                    },
                },
                () = tokio::time::sleep_until(
                    tokio::time::Instant::from_std(director_wake.unwrap_or_else(timers::now)),
                ), if director_wake.is_some() => {
                    self.tick_director(timers::now()).await;
                },
                // Time for a frame; the render follows below.
                () = tokio::time::sleep_until(
                    tokio::time::Instant::from_std(wake.unwrap_or_else(timers::now)),
                ), if wake.is_some() => {},
            }
            self.remove_stopped().await;
            #[cfg(feature = "ui")]
            if self.render_at().is_some_and(|at| timers::now() >= at) {
                self.render().await;
            }
        }
    }

    // By index, so no borrow of `services` is held across an await.
    pub(super) fn index_of(&self, id: u64) -> Option<usize> {
        self.services.iter().position(|m| m.slot.id == id)
    }

    /// Running and not stopping.
    pub(super) fn live(&self, index: usize) -> bool {
        self.services.get(index).is_some_and(|s| !s.slot.stopping)
    }
}
