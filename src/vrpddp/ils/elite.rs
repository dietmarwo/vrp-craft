use std::sync::mpsc::{sync_channel, Receiver, SyncSender};

use super::Solution;

/// Each worker owns its endpoints. If it exits early, the peer's send or
/// receive can finish without waiting for another epoch.
pub(in crate::vrpddp) struct Exchange {
    send: SyncSender<Option<Solution>>,
    receive: Receiver<Option<Solution>>,
    every: u64,
    fixed_work: bool,
}

impl Exchange {
    pub fn pair(iterations: u64, fixed_work: bool) -> (Self, Self) {
        let every = (iterations / 4).clamp(1, 32);
        let (send_first, receive_second) = sync_channel(1);
        let (send_second, receive_first) = sync_channel(1);
        (
            Self {
                send: send_first,
                receive: receive_first,
                every,
                fixed_work,
            },
            Self {
                send: send_second,
                receive: receive_second,
                every,
                fixed_work,
            },
        )
    }

    pub fn due(&self, iterations: u64) -> bool {
        iterations.checked_rem(self.every) == Some(0)
    }

    /// Fixed work pairs corresponding epochs for repeatability. With a
    /// deadline, a worker can poll a bounded mailbox without waiting.
    pub fn share(&self, offer: Option<Solution>) -> (bool, Option<Solution>) {
        let has_offer = offer.is_some();
        if self.fixed_work {
            let sent = self.send.send(offer).is_ok();
            return (sent && has_offer, self.receive.recv().ok().flatten());
        }

        let sent = has_offer && self.send.try_send(offer).is_ok();
        (sent, self.receive.try_recv().ok().flatten())
    }
}
