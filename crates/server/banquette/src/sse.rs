//! Real-time SSE notification hub, live permission filtering, and presence broadcasting.

use std::sync::Arc;

use carte::UserId;
use tokio::sync::{broadcast, mpsc};

use crate::error::BanquetteError;
use crate::members::{ActiveCounts, MemberRegistry, mark_disconnected};
use crate::room::{SharedManifestCache, read_unpoisoned};
use crate::types::NotifyEvent;

const NOTIFY_CHANNEL_CAPACITY: usize = 512;

/// Broadcast hub for a single room actor's SSE notifications.
pub(crate) struct NotifyHub {
    tx: broadcast::Sender<NotifyEvent>,
    disconnect_tx: mpsc::WeakUnboundedSender<UserId>,
}

impl NotifyHub {
    pub(crate) fn new() -> (
        Self,
        mpsc::UnboundedReceiver<UserId>,
        mpsc::UnboundedSender<UserId>,
    ) {
        let (tx, _) = broadcast::channel(NOTIFY_CHANNEL_CAPACITY);
        let (disc_tx, disc_rx) = mpsc::unbounded_channel();
        let hub = Self {
            tx,
            disconnect_tx: disc_tx.downgrade(),
        };
        (hub, disc_rx, disc_tx)
    }

    pub(crate) fn publish(&self, event: NotifyEvent) {
        let _ = self.tx.send(event);
    }

    /// Subscribes `user` after verifying `r-auth: read`, updating live presence,
    /// and broadcasting `MemberPresence { active: true }` on `0 -> 1` transition.
    pub(crate) fn subscribe(
        &self,
        cache: &SharedManifestCache,
        members: &MemberRegistry,
        user: Option<UserId>,
    ) -> Result<NotifyReceiver, BanquetteError> {
        read_unpoisoned(cache).require_r_auth(user, false)?;

        if let Some(uid) = user
            && members.mark_connected(uid)
        {
            self.publish(NotifyEvent::MemberPresence {
                user_id: uid,
                active: true,
            });
        }
        let rx = self.tx.subscribe();

        Ok(NotifyReceiver {
            rx,
            disconnect_tx: self.disconnect_tx.clone(),
            user,
            cache: Arc::clone(cache),
            active_counts: members.active_counts(),
        })
    }
}

/// Permission-filtering SSE receiver returned by [`crate::BanquetteHandle::subscribe_notify`].
pub struct NotifyReceiver {
    rx: broadcast::Receiver<NotifyEvent>,
    disconnect_tx: mpsc::WeakUnboundedSender<UserId>,
    user: Option<UserId>,
    cache: SharedManifestCache,
    active_counts: ActiveCounts,
}

impl Drop for NotifyReceiver {
    fn drop(&mut self) {
        if let Some(uid) = self.user
            && mark_disconnected(&self.active_counts, uid)
            && let Some(tx) = self.disconnect_tx.upgrade()
        {
            let _ = tx.send(uid);
        }
    }
}

impl std::fmt::Debug for NotifyReceiver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NotifyReceiver")
            .field("user", &self.user)
            .finish()
    }
}

impl NotifyReceiver {
    /// Awaits the next [`NotifyEvent`] that the subscriber is currently permitted to read,
    /// skipping unauthorized events or lagged notifications. Returns `None` when the room
    /// actor shuts down.
    pub async fn recv(&mut self) -> Option<NotifyEvent> {
        loop {
            match self.rx.recv().await {
                Ok(event) => {
                    if read_unpoisoned(&self.cache).can_receive_notify(self.user, &event) {
                        return Some(event);
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    }
}
