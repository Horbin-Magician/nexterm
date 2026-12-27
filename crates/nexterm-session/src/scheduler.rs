//! One FIFO for all SSH transports. Only the next item on each connection
//! joins the FIFO, so a large batch cannot monopolize the queue.
use crate::{CancellationToken, FailureKind};
use anyhow::{Result, ensure};
use std::{
    collections::VecDeque,
    sync::{LazyLock, Mutex, MutexGuard},
};
use tokio::sync::Notify;

pub static TRANSFERS: LazyLock<TransferPool> = LazyLock::new(TransferPool::default);

pub struct TransferPool {
    state: Mutex<State>,
    changed: Notify,
}
struct State {
    active: usize,
    limit: usize,
    sequence: u64,
    waiting: VecDeque<u64>,
}
impl Default for TransferPool {
    fn default() -> Self {
        Self {
            state: Mutex::new(State {
                active: 0,
                limit: 3,
                sequence: 0,
                waiting: VecDeque::new(),
            }),
            changed: Notify::new(),
        }
    }
}
impl TransferPool {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn set_limit(&self, limit: usize) -> Result<()> {
        ensure!((1..=16).contains(&limit), i18n::t("同时传输数应为 1–16"));
        self.lock().limit = limit;
        self.changed.notify_waiters();
        Ok(())
    }
    pub fn counts(&self) -> (usize, usize, usize) {
        let s = self.lock();
        (s.active, s.waiting.len(), s.limit)
    }
    pub(crate) async fn acquire(&self, stop: &CancellationToken) -> Result<Permit<'_>> {
        let seq = {
            let mut s = self.lock();
            s.sequence = s.sequence.wrapping_add(1);
            let seq = s.sequence;
            s.waiting.push_back(seq);
            seq
        };
        let mut pending = Permit {
            pool: self,
            waiting: Some(seq),
        };
        loop {
            let signal = self.changed.notified();
            tokio::pin!(signal);
            signal.as_mut().enable();
            ensure!(!stop.is_cancelled(), FailureKind::Cancelled);
            {
                let mut s = self.lock();
                if s.active < s.limit && s.waiting.front() == Some(&seq) {
                    s.waiting.pop_front();
                    s.active += 1;
                    pending.waiting = None;
                    self.changed.notify_waiters();
                    return Ok(pending);
                }
            }
            tokio::select! {_=stop.cancelled()=>anyhow::bail!(FailureKind::Cancelled),_=signal=>{}}
        }
    }
}
/// Releasing a slot or abandoning a wait always wakes the new head.
pub(crate) struct Permit<'a> {
    pool: &'a TransferPool,
    waiting: Option<u64>,
}
impl Drop for Permit<'_> {
    fn drop(&mut self) {
        let mut s = self.pool.lock();
        if let Some(seq) = self.waiting {
            s.waiting.retain(|v| *v != seq);
        } else {
            s.active -= 1;
        }
        drop(s);
        self.pool.changed.notify_waiters();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn fair_across_sessions_including_dropped_and_cancelled_waiters() {
        let pool = TransferPool::default();
        let stop = CancellationToken::new();
        pool.set_limit(2).unwrap();
        let a = pool.acquire(&stop).await.unwrap();
        let b = pool.acquire(&stop).await.unwrap();
        let cancel = CancellationToken::new();
        let mut third = Box::pin(pool.acquire(&cancel));
        let mut fourth = Box::pin(pool.acquire(&stop));
        let mut fifth = Box::pin(pool.acquire(&stop));
        let mut last = Box::pin(pool.acquire(&stop));
        for f in [&mut third, &mut fourth, &mut fifth, &mut last] {
            assert!(futures::poll!(f).is_pending());
        }
        assert_eq!(pool.counts(), (2, 4, 2));
        cancel.cancel();
        assert!(third.await.is_err());
        drop(fourth);
        drop(a);
        assert!(futures::poll!(&mut last).is_pending());
        let active = fifth.await.unwrap();
        pool.set_limit(1).unwrap();
        drop(b);
        assert!(futures::poll!(&mut last).is_pending());
        drop(active);
        drop(last.await.unwrap());
        assert_eq!(pool.counts(), (0, 0, 1));
    }
}
