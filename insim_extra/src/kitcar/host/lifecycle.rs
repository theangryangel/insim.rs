//! Stopping services.

use super::Loop;
use crate::kitcar::service::Input;

impl Loop {
    pub(super) async fn stop(&mut self, index: usize) {
        tracing::info!(
            service = self.services[index].service.name(),
            "service stopped"
        );
        self.services[index].slot.stopping = true;
        self.deliver(index, Input::Stopping).await;
        #[cfg(feature = "ui")]
        {
            let buttons = self.services[index].service.clear(&mut self.pools);
            self.send_all(buttons).await;
        }
        drop(self.services.remove(index));
    }

    pub(super) async fn stop_all(&mut self) {
        while !self.services.is_empty() {
            self.stop(self.services.len() - 1).await;
        }
    }

    pub(super) async fn remove_stopped(&mut self) {
        loop {
            let Some(index) = self.services.iter().position(|m| m.slot.stopping) else {
                return;
            };
            self.stop(index).await;
        }
    }
}
