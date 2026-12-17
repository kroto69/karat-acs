//! Pembatas konkuren dinamis untuk sesi CWMP dan summon keluar.
//!
//! Batas dibaca ulang setiap waiter bangun, jadi perubahan dari menu
//! Pengaturan langsung berlaku tanpa restart dan tanpa semaphore statis baru.

use crate::util;
use std::sync::{Arc, Mutex};

/// Pembatas konkuren yang batasnya bisa diubah dari menu Pengaturan tanpa restart.
pub struct DynamicLimiter {
    in_use: Mutex<usize>,
    notify: tokio::sync::Notify,
}
pub struct LimitPermit {
    limiter: Arc<DynamicLimiter>,
}
impl Drop for LimitPermit {
    fn drop(&mut self) {
        let mut n = util::lock(&self.limiter.in_use);
        *n = n.saturating_sub(1);
        drop(n);
        self.limiter.notify.notify_waiters();
    }
}
impl DynamicLimiter {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            in_use: Mutex::new(0),
            notify: tokio::sync::Notify::new(),
        })
    }
    pub fn wake(&self) {
        self.notify.notify_waiters();
    }
    pub fn in_use(&self) -> usize {
        *util::lock(&self.in_use)
    }
    /// Antre sampai ada slot atau timeout. `limit` dibaca ulang tiap bangun,
    /// jadi menaikkan batas dari Pengaturan langsung melonggarkan antrean.
    pub async fn acquire<F: Fn() -> usize>(
        self: &Arc<Self>,
        limit: F,
        timeout: std::time::Duration,
    ) -> Option<LimitPermit> {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            {
                let mut n = util::lock(&self.in_use);
                if *n < limit().max(1) {
                    *n += 1;
                    return Some(LimitPermit {
                        limiter: self.clone(),
                    });
                }
            }
            let notified = self.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            // cek sekali lagi sesudah enable supaya tidak kehilangan wake
            {
                let mut n = util::lock(&self.in_use);
                if *n < limit().max(1) {
                    *n += 1;
                    return Some(LimitPermit {
                        limiter: self.clone(),
                    });
                }
            }
            if tokio::time::timeout_at(deadline, notified).await.is_err() {
                return None;
            }
        }
    }
}
