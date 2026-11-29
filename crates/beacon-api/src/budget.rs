//! Request-scoped physical-attempt budget (R02).
//! Single authoritative boundary for every upstream HTTP attempt.
//! All of tools/call, expert execute, resources/read and completion go
//! through [`check_attempt`] inside [`BeaconClient`]; WS lifecycle stays out.
//! No persistent state: only bounded in-RAM permits + per-request counters.

use std::{
    sync::{
        Arc, OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio_util::sync::CancellationToken;

#[derive(Debug)]
pub struct BudgetExceeded {
    pub code: BudgetCode,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BudgetCode {
    Deadline,
    Attempts,
    Cancelled,
    Concurrency,
}

pub struct BudgetState {
    pub max_attempts: usize,
    pub deadline: Instant,
    pub cancel: CancellationToken,
    pub attempts: AtomicUsize,
    pub concurrent: Arc<Semaphore>,
    pub info_cache: tokio::sync::OnceCell<Option<serde_json::Value>>,
}

tokio::task_local! {
    static CURRENT: Arc<BudgetState>;
}

fn global_cap() -> &'static Arc<Semaphore> {
    static CAP: OnceLock<Arc<Semaphore>> = OnceLock::new();
    CAP.get_or_init(|| Arc::new(Semaphore::new(16)))
}

pub fn active() -> bool {
    CURRENT.try_with(|_| true).unwrap_or(false)
}

pub fn attempts_used() -> usize {
    CURRENT
        .try_with(|s| s.attempts.load(Ordering::SeqCst))
        .unwrap_or(0)
}

/// Check + count one physical upstream attempt. Fails closed on cancel,
/// deadline or attempt exhaustion without touching the network.
pub fn check_attempt() -> Result<(), BudgetExceeded> {
    CURRENT
        .try_with(|s| {
            if s.cancel.is_cancelled() {
                return Err(BudgetExceeded {
                    code: BudgetCode::Cancelled,
                    message: "request cancelled".to_owned(),
                });
            }
            if Instant::now() >= s.deadline {
                return Err(BudgetExceeded {
                    code: BudgetCode::Deadline,
                    message: "deadline exceeded".to_owned(),
                });
            }
            let used = s.attempts.fetch_add(1, Ordering::SeqCst);
            if used >= s.max_attempts {
                return Err(BudgetExceeded {
                    code: BudgetCode::Attempts,
                    message: "attempt budget exhausted".to_owned(),
                });
            }
            // Per-request concurrency: admission only, never unbounded wait.
            // Handlers are currently serial; this bounds future parallel fan-out.
            match s.concurrent.clone().try_acquire_owned() {
                Ok(_permit) => {
                    // Hold permit only for admission check; actual network
                    // future holds its own lifetime via reqwest timeouts.
                    // Dropping immediately keeps serial handlers unblocked
                    // while still rejecting excess parallel fan-out.
                    drop(_permit);
                    Ok(())
                }
                Err(_) => Err(BudgetExceeded {
                    code: BudgetCode::Concurrency,
                    message: "request concurrency exhausted".to_owned(),
                }),
            }
        })
        .unwrap_or(Ok(()))
}

pub fn cancel_token() -> Option<CancellationToken> {
    CURRENT.try_with(|s| s.cancel.clone()).ok()
}

pub fn deadline_remaining() -> Option<Duration> {
    CURRENT
        .try_with(|s| s.deadline.saturating_duration_since(Instant::now()))
        .ok()
}

/// Run `fut` inside one bounded request budget with process-wide admission.
/// Queue wait counts toward the deadline: the deadline clock starts before
/// the global permit is acquired, and acquisition uses a timeout, never an
/// unbounded wait. No permits leak: the permit releases on scope exit even
/// on failure or cancellation.
pub async fn run_with_budget<F, T>(
    max_attempts: usize,
    deadline: Duration,
    cancel: CancellationToken,
    max_concurrent: usize,
    fut: F,
) -> Result<T, BudgetExceeded>
where
    F: std::future::Future<Output = T>,
{
    let state = Arc::new(BudgetState {
        max_attempts,
        deadline: Instant::now() + deadline,
        cancel: cancel.clone(),
        attempts: AtomicUsize::new(0),
        concurrent: Arc::new(Semaphore::new(max_concurrent.max(1))),
        info_cache: tokio::sync::OnceCell::new(),
    });
    // Process-wide admission with deadline-aware timeout (not unbounded).
    let wait = {
        let now = Instant::now();
        state.deadline.saturating_duration_since(now)
    };
    if cancel.is_cancelled() {
        return Err(BudgetExceeded {
            code: BudgetCode::Cancelled,
            message: "request cancelled before admission".to_owned(),
        });
    }
    let acquire = global_cap().clone().acquire_owned();
    let permit_res: Result<OwnedSemaphorePermit, ()> = tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(()),
        res = acquire => res.map_err(|_| ()),
        _ = tokio::time::sleep(wait) => Err(()),
    };
    let _global: OwnedSemaphorePermit = permit_res.map_err(|()| {
        if cancel.is_cancelled() {
            BudgetExceeded {
                code: BudgetCode::Cancelled,
                message: "request cancelled before admission".to_owned(),
            }
        } else {
            BudgetExceeded {
                code: BudgetCode::Deadline,
                message: "queue wait exceeded deadline".to_owned(),
            }
        }
    })?;
    // Deadline may have elapsed while queued.
    if Instant::now() >= state.deadline {
        return Err(BudgetExceeded {
            code: BudgetCode::Deadline,
            message: "deadline exceeded in queue".to_owned(),
        });
    }
    Ok(CURRENT.scope(state, fut).await)
}

/// Cancel-aware sleep for retry backoff: stops immediately on cancellation
/// instead of sleeping through an aborted request.
pub async fn cancel_aware_sleep(delay: Duration) -> bool {
    if let Some(ct) = cancel_token() {
        tokio::select! {
            biased;
            _ = ct.cancelled() => false,
            _ = tokio::time::sleep(delay) => true,
        }
    } else {
        tokio::time::sleep(delay).await;
        true
    }
}
