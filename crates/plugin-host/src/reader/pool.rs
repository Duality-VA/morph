//! The dedicated reader threads.
//!
//! Why this file exists: a parser can recurse and cannot be interrupted. The
//! pool gives the Readers a 16 MiB stack, a bounded queue and a panic boundary,
//! and replaces a thread that outlives its call.

use std::collections::VecDeque;
use std::panic::AssertUnwindSafe;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Instant;

use crate::limits::{READER_MAX_ABANDONED, READER_QUEUE, READER_STACK_BYTES, READER_THREADS};

use super::{Bounds, Deadline, ReadOpts, ReaderError, ReaderResult, detect_kind, read_bytes};

/// One file handed to the pool.
pub struct ReadJob {
    /// The file's bytes.
    pub bytes: Vec<u8>,
    /// The entry's extension without the dot.
    pub ext: String,
    /// The options the Reader applies.
    pub opts: ReadOpts,
    /// When the caller stops waiting.
    pub deadline: Instant,
}

impl ReadJob {
    /// A job with one deadline.
    pub fn new(bytes: Vec<u8>, ext: String, opts: ReadOpts, deadline: Instant) -> Self {
        Self {
            bytes,
            ext,
            opts,
            deadline,
        }
    }
}

struct Inner {
    queue: Mutex<VecDeque<QueuedJob>>,
    ready: Condvar,
    shutdown: AtomicBool,
    abandoned: AtomicUsize,
    retire: AtomicUsize,
    workers: Mutex<Vec<JoinHandle<()>>>,
}

struct QueuedJob {
    job: ReadJob,
    reply: Box<dyn FnOnce(Result<ReaderResult, ReaderError>) + Send>,
}

/// A cloneable handle to the reader threads.
#[derive(Clone)]
pub struct ReaderPool {
    inner: Arc<Inner>,
}

impl ReaderPool {
    /// Starts the documented reader threads.
    pub fn start() -> std::io::Result<Self> {
        let pool = Self {
            inner: Arc::new(Inner {
                queue: Mutex::new(VecDeque::new()),
                ready: Condvar::new(),
                shutdown: AtomicBool::new(false),
                abandoned: AtomicUsize::new(0),
                retire: AtomicUsize::new(0),
                workers: Mutex::new(Vec::new()),
            }),
        };
        for index in 0..READER_THREADS {
            pool.spawn_worker(index)?;
        }
        Ok(pool)
    }

    /// A pool with no threads; every job answers `Timeout`.
    pub fn disabled() -> Self {
        Self {
            inner: Arc::new(Inner {
                queue: Mutex::new(VecDeque::new()),
                ready: Condvar::new(),
                shutdown: AtomicBool::new(true),
                abandoned: AtomicUsize::new(0),
                retire: AtomicUsize::new(0),
                workers: Mutex::new(Vec::new()),
            }),
        }
    }

    /// Queues one job. The reply runs on a reader thread, or here when the
    /// queue is full or the pool is shutting down.
    pub fn submit(
        &self,
        job: ReadJob,
        reply: Box<dyn FnOnce(Result<ReaderResult, ReaderError>) + Send>,
    ) {
        if self.inner.shutdown.load(Ordering::SeqCst)
            || self.inner.abandoned.load(Ordering::SeqCst) >= READER_MAX_ABANDONED
        {
            reply(Err(ReaderError::Timeout));
            return;
        }
        let mut queue = self
            .inner
            .queue
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if queue.len() >= READER_QUEUE {
            drop(queue);
            reply(Err(ReaderError::Timeout));
            return;
        }
        queue.push_back(QueuedJob { job, reply });
        self.inner.ready.notify_one();
    }

    /// Declares that the caller stopped waiting. A replacement thread starts
    /// and the old one exits after its current job.
    pub fn abandon(&self) {
        if self.inner.shutdown.load(Ordering::SeqCst) {
            return;
        }
        let abandoned = self.inner.abandoned.fetch_add(1, Ordering::SeqCst) + 1;
        self.inner.retire.fetch_add(1, Ordering::SeqCst);
        self.inner.ready.notify_all();
        if abandoned <= READER_MAX_ABANDONED {
            let index = READER_THREADS + abandoned;
            let _ = self.spawn_worker(index);
        }
    }

    /// Stops the threads, waiting at most until `deadline`.
    pub fn shutdown(&self, deadline: Instant) {
        self.inner.shutdown.store(true, Ordering::SeqCst);
        self.inner.ready.notify_all();
        loop {
            let finished = {
                let mut workers = self
                    .inner
                    .workers
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                let mut keep = Vec::with_capacity(workers.len());
                let mut finished = Vec::new();
                for worker in workers.drain(..) {
                    if worker.is_finished() {
                        finished.push(worker);
                    } else {
                        keep.push(worker);
                    }
                }
                *workers = keep;
                finished
            };
            for worker in finished {
                let _ = worker.join();
            }
            let empty = self
                .inner
                .workers
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .is_empty();
            if empty || Instant::now() >= deadline {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    fn spawn_worker(&self, index: usize) -> std::io::Result<()> {
        let inner = Arc::clone(&self.inner);
        let worker = std::thread::Builder::new()
            .name(format!("morph-reader-{index}"))
            .stack_size(READER_STACK_BYTES)
            .spawn(move || run(inner))?;
        self.inner
            .workers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(worker);
        Ok(())
    }
}

fn run(inner: Arc<Inner>) {
    loop {
        let queued = {
            let mut queue = inner.queue.lock().unwrap_or_else(PoisonError::into_inner);
            loop {
                if let Some(job) = queue.pop_front() {
                    break Some(job);
                }
                if inner.shutdown.load(Ordering::SeqCst) {
                    break None;
                }
                queue = inner
                    .ready
                    .wait(queue)
                    .unwrap_or_else(PoisonError::into_inner);
            }
        };
        let Some(QueuedJob { job, reply }) = queued else {
            if inner.retire.load(Ordering::SeqCst) > 0 {
                inner.retire.fetch_sub(1, Ordering::SeqCst);
                inner.abandoned.fetch_sub(1, Ordering::SeqCst);
            }
            return;
        };

        let outcome = if Instant::now() >= job.deadline {
            Err(ReaderError::Timeout)
        } else {
            let kind = detect_kind(&job.bytes, &job.ext);
            let mut bounds = Bounds::new(Deadline::at(job.deadline));
            match std::panic::catch_unwind(AssertUnwindSafe(|| {
                read_bytes(&job.bytes, &job.ext, &job.opts, &mut bounds)
            })) {
                Ok(result) => result,
                Err(_) => Err(ReaderError::Internal { kind }),
            }
        };
        reply(outcome);
    }
}

/// The workspace builds with unwinding panics; `catch_unwind` needs that.
#[cfg(test)]
pub(crate) const fn panics_unwind() -> bool {
    cfg!(panic = "unwind")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn a_plain_text_job_round_trips() {
        let pool = ReaderPool::start().expect("a pool");
        let (sender, receiver) = mpsc::channel();
        pool.submit(
            ReadJob::new(
                b"hello".to_vec(),
                "txt".to_owned(),
                ReadOpts::default(),
                Instant::now() + Duration::from_secs(2),
            ),
            Box::new(move |result| {
                let _ = sender.send(result);
            }),
        );
        let result = receiver
            .recv_timeout(Duration::from_secs(5))
            .expect("a reply")
            .expect("a text result");
        assert_eq!(result.kind, crate::reader::ReaderKind::Text);
        pool.shutdown(Instant::now() + Duration::from_secs(1));
    }

    #[test]
    fn a_disabled_pool_answers_timeout() {
        let pool = ReaderPool::disabled();
        let (sender, receiver) = mpsc::channel();
        pool.submit(
            ReadJob::new(
                b"hello".to_vec(),
                "txt".to_owned(),
                ReadOpts::default(),
                Instant::now(),
            ),
            Box::new(move |result| {
                let _ = sender.send(result);
            }),
        );
        assert!(matches!(
            receiver.recv().expect("a reply"),
            Err(ReaderError::Timeout)
        ));
    }

    #[test]
    fn the_build_unwinds_on_panic() {
        assert!(panics_unwind());
    }
}
