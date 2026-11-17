//! `spawn_blocking` helper that handles a missing runtime and join failures.
//!
//! Every `PlatformFs` call runs through [`blocking`], so the async executor
//! never waits on disk I/O. Bare `tokio::task::spawn_blocking` panics when no
//! runtime is active; this helper returns `EngineError::Internal` instead.

use tokio::runtime::Handle;
use tokio::task::JoinError;

// MOR-5: `EngineError`, `Result`, and `VfsPath` come from engine-core.
use engine_core::{EngineError, Result, VfsPath};

/// Runs `f` on a tokio blocking thread and returns its result.
///
/// `op` and `path` only label errors; `path` is `None` for operations without
/// one, such as `roots`.
///
/// - No active tokio runtime gives `EngineError::Internal`.
/// - A panic inside `f` gives `EngineError::Internal` naming `op` and `path`.
/// - A task cancelled by runtime shutdown gives `EngineError::Cancelled`.
///
/// The closure owns everything it touches (an `Arc` clone of the platform and
/// owned inputs), because it outlives the caller if the caller's future is
/// dropped.
pub(crate) async fn blocking<T, F>(op: &'static str, path: Option<&VfsPath>, f: F) -> Result<T>
where
    F: FnOnce() -> Result<T> + Send + 'static,
    T: Send + 'static,
{
    let handle = Handle::try_current().map_err(|err| EngineError::Internal {
        message: format!("{}: no tokio runtime available: {err}", context(op, path)),
    })?;
    run_on(&handle, op, path, f).await
}

/// Runs `f` on `handle`'s blocking pool. Split from [`blocking`] so tests can
/// pick the runtime.
async fn run_on<T, F>(handle: &Handle, op: &'static str, path: Option<&VfsPath>, f: F) -> Result<T>
where
    F: FnOnce() -> Result<T> + Send + 'static,
    T: Send + 'static,
{
    match handle.spawn_blocking(f).await {
        Ok(result) => result,
        Err(err) => Err(join_error_to_engine(&err, op, path)),
    }
}

/// Maps a failed blocking task to an `EngineError`.
fn join_error_to_engine(err: &JoinError, op: &'static str, path: Option<&VfsPath>) -> EngineError {
    if err.is_cancelled() {
        EngineError::Cancelled
    } else {
        EngineError::Internal {
            message: format!("{}: blocking task panicked", context(op, path)),
        }
    }
}

/// `"{op} {path}"`, or just `op` when there is no path.
fn context(op: &str, path: Option<&VfsPath>) -> String {
    match path {
        Some(path) => format!("{op} {}", path.display()),
        None => op.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_core::ProviderId;
    use std::future::Future;
    use std::task::{Context, Poll, Waker};
    use tokio::runtime::Builder;

    /// Polls `fut` once with no runtime active.
    fn poll_once<F: Future>(fut: F) -> Poll<F::Output> {
        let mut fut = std::pin::pin!(fut);
        fut.as_mut().poll(&mut Context::from_waker(Waker::noop()))
    }

    fn path() -> VfsPath {
        let abs = if cfg!(windows) { r"C:\a\b" } else { "/a/b" };
        match VfsPath::new(ProviderId::new("local"), abs) {
            Ok(p) => p,
            Err(e) => panic!("fixture path rejected: {e}"),
        }
    }

    #[test]
    fn no_runtime_is_internal_not_a_panic() {
        let p = path();
        let polled = poll_once(blocking("stat", Some(&p), || Ok(1)));
        match polled {
            Poll::Ready(Err(EngineError::Internal { message })) => {
                assert!(message.contains("stat"), "{message}");
                assert!(message.contains(&p.display()), "{message}");
            }
            other => panic!("expected ready Internal, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn returns_the_closure_result() {
        let got = blocking("stat", Some(&path()), || Ok(42)).await;
        assert_eq!(got, Ok(42));
    }

    #[tokio::test]
    async fn passes_the_closure_error_through() {
        let p = path();
        let got: Result<()> = blocking("read", Some(&p), {
            let p = p.clone();
            move || Err(EngineError::NotFound { path: p })
        })
        .await;
        assert_eq!(got, Err(EngineError::NotFound { path: p }));
    }

    #[tokio::test]
    async fn runs_on_a_blocking_thread_not_the_caller() {
        let caller = std::thread::current().id();
        let worker = blocking("stat", None, || Ok(std::thread::current().id()))
            .await
            .unwrap();
        assert_ne!(caller, worker);
    }

    #[tokio::test]
    async fn panicking_closure_is_internal_naming_op_and_path() {
        let p = path();
        let got: Result<()> = blocking("list", Some(&p), || panic!("platform blew up")).await;
        match got {
            Err(EngineError::Internal { message }) => {
                assert!(message.contains("list"), "{message}");
                assert!(message.contains(&p.display()), "{message}");
            }
            other => panic!("expected Internal, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn panic_without_a_path_names_only_the_op() {
        let got: Result<()> = blocking("roots", None, || panic!("boom")).await;
        match got {
            Err(EngineError::Internal { message }) => assert!(message.starts_with("roots:")),
            other => panic!("expected Internal, got {other:?}"),
        }
    }

    #[test]
    fn task_spawned_after_runtime_shutdown_is_cancelled() {
        let pool = Builder::new_multi_thread()
            .worker_threads(1)
            .build()
            .unwrap();
        let handle = pool.handle().clone();
        pool.shutdown_background();

        let driver_rt = Builder::new_current_thread().build().unwrap();
        let got = driver_rt.block_on(run_on(&handle, "stat", None, || Ok(1)));
        assert_eq!(got, Err(EngineError::Cancelled));
    }
}
