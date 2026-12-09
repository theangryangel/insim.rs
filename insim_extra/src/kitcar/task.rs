//! InSim access for work started by Kitcar.

use std::time::Duration;

use futures::{FutureExt, future::BoxFuture};
use insim::{
    Error, Packet, Result,
    net::{Policy, REQUEST_ALL_QUIET, Response, Sender, Tap},
};
use tokio::sync::{mpsc, oneshot};

use crate::timers::JobId;

/// The host lends this to a task started with
/// [`Effects::task`](super::Effects::task) or
/// [`Effects::keyed_task`](super::Effects::keyed_task). Each operation is
/// checked against the running task before it reaches InSim. If the task or
/// host stops, further operations fail with [`Error::Disconnected`].
///
/// Return a service message from the task to act on its result using the
/// current [`World`](crate::world::World).
#[derive(Debug)]
pub struct TaskContext {
    host: Option<TaskHost>,
}

#[derive(Debug)]
struct TaskHost {
    owner: u64,
    job: JobId,
    requests: mpsc::Sender<TaskRequest>,
}

type TaskFn = Box<dyn for<'a> FnOnce(&'a Sender) -> BoxFuture<'a, ()> + Send>;

pub(crate) struct TaskRequest {
    pub(crate) owner: u64,
    pub(crate) job: JobId,
    pub(crate) run: TaskFn,
}

impl TaskContext {
    pub(crate) fn new(owner: u64, job: JobId, requests: mpsc::Sender<TaskRequest>) -> Self {
        Self {
            host: Some(TaskHost {
                owner,
                job,
                requests,
            }),
        }
    }

    /// For running extracted effects without a host.
    pub(crate) fn detached() -> Self {
        Self { host: None }
    }

    /// Send a packet and wait for the connection to accept it.
    pub async fn send(&self, packet: impl Into<Packet>) -> Result<()> {
        let packet = packet.into();
        self.call(move |sender| sender.send(packet).boxed()).await
    }

    /// Copy matching packets into a tap. To catch an uncorrelated reply, await
    /// this before sending the command from the same task. Taps still feed the
    /// normal packet dispatch and can observe a packet before World is updated.
    pub async fn tap(
        &self,
        filter: impl FnMut(&Packet) -> bool + Send + 'static,
        policy: Policy,
    ) -> Result<Tap> {
        self.call(move |sender| sender.tap(filter, policy).boxed())
            .await
    }

    /// Send a request with a reserved ReqI and wait for the first reply of
    /// type `T`. Use a timeout if LFS might not answer.
    pub async fn request<T: Response>(&self, packet: impl Into<Packet>) -> Result<T> {
        let packet = packet.into();
        self.call(move |sender| sender.queue_request::<T>(packet).boxed())
            .await?
            .await
    }

    /// Collect replies of type `T` until no reply has arrived for
    /// [`REQUEST_ALL_QUIET`].
    pub async fn request_all<T: Response>(&self, packet: impl Into<Packet>) -> Result<Vec<T>> {
        self.request_all_within(packet, REQUEST_ALL_QUIET).await
    }

    /// Like [`Self::request_all`], with an explicit quiet period.
    pub async fn request_all_within<T: Response>(
        &self,
        packet: impl Into<Packet>,
        quiet: Duration,
    ) -> Result<Vec<T>> {
        let packet = packet.into();
        self.call(move |sender| sender.queue_request_all::<T>(packet, quiet).boxed())
            .await?
            .await
    }

    async fn call<T: Send + 'static>(
        &self,
        run: impl for<'a> FnOnce(&'a Sender) -> BoxFuture<'a, Result<T>> + Send + 'static,
    ) -> Result<T> {
        let host = self.host.as_ref().ok_or(Error::Disconnected)?;
        let (mut reply, response) = oneshot::channel();
        host.requests
            .send(TaskRequest {
                owner: host.owner,
                job: host.job,
                run: Box::new(move |sender| {
                    async move {
                        tokio::select! {
                            biased;
                            () = reply.closed() => {},
                            result = run(sender) => { let _ = reply.send(result); },
                        }
                    }
                    .boxed()
                }),
            })
            .await
            .map_err(|_| Error::Disconnected)?;
        response.await.unwrap_or(Err(Error::Disconnected))
    }
}
