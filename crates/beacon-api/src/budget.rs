//! Bounded request-scoped execution. Physical HTTP attempts hold permits
//! through response-body consumption; cancellation and deadline cover waits,
//! reads and retry backoff. No session or persistent state.

use std::{
    future::Future,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use tokio::sync::{OwnedSemaphorePermit, Semaphore, watch};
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
    completed: Option<watch::Sender<usize>>,
}

tokio::task_local! {
    static CURRENT: Arc<BudgetState>;
}

fn global_workflows() -> &'static Arc<Semaphore> {
    static CAP: OnceLock<Arc<Semaphore>> = OnceLock::new();
    CAP.get_or_init(|| Arc::new(Semaphore::new(16)))
}

fn global_http() -> &'static Arc<Semaphore> {
    static CAP: OnceLock<Arc<Semaphore>> = OnceLock::new();
    CAP.get_or_init(|| Arc::new(Semaphore::new(16)))
}

fn failure(code: BudgetCode, message: &str) -> BudgetExceeded {
    BudgetExceeded {
        code,
        message: message.to_owned(),
    }
}

fn current() -> Option<Arc<BudgetState>> {
    CURRENT.try_with(Arc::clone).ok()
}

pub fn active() -> bool {
    current().is_some()
}

pub fn attempts_used() -> usize {
    current()
        .map(|s| s.attempts.load(Ordering::SeqCst))
        .unwrap_or(0)
}

pub fn cancel_token() -> Option<CancellationToken> {
    current().map(|s| s.cancel.clone())
}

pub fn deadline_remaining() -> Option<Duration> {
    current().map(|s| s.deadline.saturating_duration_since(Instant::now()))
}

/// Bound a network operation, including a permit wait or response-body read.
pub async fn within<F: Future>(fut: F) -> Result<F::Output, BudgetExceeded> {
    let Some(state) = current() else {
        return Ok(fut.await);
    };
    if state.cancel.is_cancelled() {
        return Err(failure(BudgetCode::Cancelled, "request cancelled"));
    }
    let remaining = state.deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(failure(BudgetCode::Deadline, "request deadline exceeded"));
    }
    tokio::select! {
        biased;
        _ = state.cancel.cancelled() => Err(failure(BudgetCode::Cancelled, "request cancelled")),
        _ = tokio::time::sleep(remaining) => Err(failure(BudgetCode::Deadline, "request deadline exceeded")),
        result = fut => Ok(result),
    }
}

/// RAII guard held by the client until the HTTP attempt has ended, including
/// the complete (bounded) response body. Dropping it releases both permits.
pub struct AttemptPermit {
    _global: OwnedSemaphorePermit,
    _request: Option<OwnedSemaphorePermit>,
    completed: Option<watch::Sender<usize>>,
}

impl Drop for AttemptPermit {
    fn drop(&mut self) {
        if let Some(sender) = &self.completed {
            // Progress represents ended attempts, not successful operations.
            sender.send_modify(|count| *count = count.saturating_add(1));
        }
    }
}

pub async fn acquire_attempt() -> Result<AttemptPermit, BudgetExceeded> {
    let state = current();
    let request = match &state {
        Some(s) => Some(
            within(s.concurrent.clone().acquire_owned())
                .await?
                .map_err(|_| failure(BudgetCode::Concurrency, "request admission closed"))?,
        ),
        None => None,
    };
    let global = within(global_http().clone().acquire_owned())
        .await?
        .map_err(|_| failure(BudgetCode::Concurrency, "HTTP admission closed"))?;
    if let Some(s) = &state {
        if s.cancel.is_cancelled() {
            return Err(failure(BudgetCode::Cancelled, "request cancelled"));
        }
        if Instant::now() >= s.deadline {
            return Err(failure(BudgetCode::Deadline, "request deadline exceeded"));
        }
        s.attempts
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| {
                (n < s.max_attempts).then_some(n + 1)
            })
            .map_err(|_| failure(BudgetCode::Attempts, "attempt budget exhausted"))?;
    }
    Ok(AttemptPermit {
        _global: global,
        _request: request,
        completed: state.and_then(|s| s.completed.clone()),
    })
}

pub async fn run_with_budget<F: Future>(
    max_attempts: usize,
    deadline: Duration,
    cancel: CancellationToken,
    max_concurrent: usize,
    fut: F,
) -> Result<F::Output, BudgetExceeded> {
    run_with_budget_and_progress(max_attempts, deadline, cancel, max_concurrent, None, fut).await
}

/// Progress state is explicitly shared with the caller; never read task-local
/// counters from a spawned task. The workflow and sender share one lifetime.
pub async fn run_with_budget_and_progress<F: Future>(
    max_attempts: usize,
    deadline: Duration,
    cancel: CancellationToken,
    max_concurrent: usize,
    completed: Option<watch::Sender<usize>>,
    fut: F,
) -> Result<F::Output, BudgetExceeded> {
    let state = Arc::new(BudgetState {
        max_attempts,
        deadline: Instant::now() + deadline,
        cancel: cancel.clone(),
        attempts: AtomicUsize::new(0),
        concurrent: Arc::new(Semaphore::new(max_concurrent.max(1))),
        info_cache: tokio::sync::OnceCell::new(),
        completed,
    });
    let _admission = CURRENT
        .scope(
            state.clone(),
            within(global_workflows().clone().acquire_owned()),
        )
        .await?
        .map_err(|_| failure(BudgetCode::Concurrency, "workflow admission closed"))?;
    // Individual HTTP futures also observe this deadline, allowing joins
    // to return completed sections rather than hanging on a slow read.
    let remaining = state.deadline.saturating_duration_since(Instant::now());
    let scoped = CURRENT.scope(state, fut);
    tokio::select! {
        biased;
        output = scoped => Ok(output),
        _ = cancel.cancelled() => Err(failure(BudgetCode::Cancelled, "request cancelled")),
        _ = tokio::time::sleep(remaining) => Err(failure(BudgetCode::Deadline, "request deadline exceeded")),
    }
}

pub async fn cancel_aware_sleep(delay: Duration) -> bool {
    within(tokio::time::sleep(delay)).await.is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn attempt_permits_hold_until_drop_and_progress_counts_ends() {
        let (sender, receiver) = watch::channel(0);
        run_with_budget_and_progress(
            3,
            Duration::from_secs(2),
            CancellationToken::new(),
            1,
            Some(sender),
            async {
                let first = acquire_attempt().await.unwrap();
                assert_eq!(attempts_used(), 1);
                assert_eq!(*receiver.borrow(), 0);
                assert!(
                    tokio::time::timeout(Duration::from_millis(20), acquire_attempt())
                        .await
                        .is_err()
                );
                drop(first);
                assert_eq!(*receiver.borrow(), 1);
                let second = acquire_attempt().await.unwrap();
                drop(second);
                let third = acquire_attempt().await.unwrap();
                drop(third);
                assert!(matches!(
                    acquire_attempt().await,
                    Err(BudgetExceeded {
                        code: BudgetCode::Attempts,
                        ..
                    })
                ));
                assert_eq!(attempts_used(), 3);
            },
        )
        .await
        .unwrap();
        assert_eq!(*receiver.borrow(), 3);
    }

    #[tokio::test]
    async fn cancellation_interrupts_an_active_wait() {
        let cancel = CancellationToken::new();
        let other = cancel.clone();
        let output = run_with_budget(
            1,
            Duration::from_secs(2),
            cancel,
            1,
            async move {
                let permit = acquire_attempt().await.unwrap();
                let (result, ()) = tokio::join!(within(std::future::pending::<()>()), async {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                    other.cancel();
                });
                drop(permit);
                result
            },
        )
        .await;
        assert!(matches!(
            output,
            Ok(Err(BudgetExceeded {
                code: BudgetCode::Cancelled,
                ..
            })) | Err(BudgetExceeded {
                code: BudgetCode::Cancelled,
                ..
            })
        ));
    }
}
