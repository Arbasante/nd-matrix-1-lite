//! Worker threads that share the seven layers of one audio block (D305).
//!
//! [`RenderPool::run`] hands a slice of independent items to the calling (audio) thread and the
//! workers. Every item is claimed once with one atomic word, the caller claims items too, and it
//! returns when the last one is done. A worker that wakes late finds nothing left, so the caller
//! never waits for a thread that has not started. No lock and no allocation in `run`: the job lives
//! on the caller's stack, and waking a parked worker is one `Thread::unpark`.
//!
//! This is the only module of the audio path with `unsafe`; the claim protocol that makes it sound
//! is described at [`Shared`].

mod fp_control;
pub use fp_control::flush_denormals;
mod threads;

pub use threads::{default_threads, threads_from, MAX_THREADS, THREADS_ENV};

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;

/// Frames one parallel pass covers at most; longer blocks take several passes.
///
/// ASSUMED: 256 = the usual upper end of a live buffer, so a live block needs one pass, and the
/// layer buffers stay at 14 KB. `ns4 bench --threads N` shows the cost of a pass.
pub const MAX_CHUNK: usize = 256;

/// Layers rendered side by side.
pub const LAYERS: usize = 7;

/// Polls a worker makes for the next job before it parks.
///
/// ASSUMED: 4000 `pause` instructions, some tens of microseconds: covers the serial mix between two
/// passes of one block, and is short against the pause between two blocks.
const WORKER_SPINS: u32 = 4_000;

/// Polls the caller makes for the last items before it also yields its time slice.
///
/// ASSUMED: long enough that a running worker finishes, so the yield only happens when the OS took
/// a worker off its core.
const CALLER_SPINS: u32 = 20_000;

/// One [`RenderPool::run`] call, on the caller's stack. `batch` points to a [`Batch`].
struct Job {
    batch: *const (),
    /// Runs item `i` of the batch.
    call: unsafe fn(*const (), usize),
    /// Floating point mode of the caller (denormal flushing), so workers compute the same bits.
    fp: fp_control::Mode,
}

struct Batch<T> {
    items: *mut T,
    work: fn(&mut T),
}

/// Runs item `i`.
///
/// # Safety
/// `batch` must point to a live `Batch<T>` whose `items` has more than `i` elements, and no other
/// thread may use element `i` during the call.
unsafe fn call_item<T>(batch: *const (), i: usize) {
    // SAFETY: guaranteed by the caller.
    let item = unsafe {
        let batch = &*batch.cast::<Batch<T>>();
        (&mut *batch.items.add(i), batch.work)
    };
    (item.1)(item.0);
}

/// State shared by the caller and the workers.
///
/// Protocol: the caller stores `job` and `pending = n`, then publishes `ticket` (`Release`). A
/// thread owns item `i` after it lowered the ticket's item count by compare-and-swap (`Acquire`);
/// only then does it read `job`. It lowers `pending` after the item is done, and the caller returns
/// from `run` (which ends the life of the job and the items) only at `pending == 0`. So whoever
/// holds a claim keeps the job alive, and whoever reads a stale ticket fails the swap, because the
/// pass number in the ticket never repeats.
struct Shared {
    /// `pass << 16 | items << 8 | items not claimed yet`.
    ticket: AtomicU64,
    job: AtomicPtr<Job>,
    /// Items not finished yet.
    pending: AtomicUsize,
    panicked: AtomicBool,
    quit: AtomicBool,
}

impl Shared {
    fn new() -> Self {
        Self {
            ticket: AtomicU64::new(0),
            job: AtomicPtr::new(std::ptr::null_mut()),
            pending: AtomicUsize::new(0),
            panicked: AtomicBool::new(false),
            quit: AtomicBool::new(false),
        }
    }

    /// Claims the next item, in order. `None` when every item has an owner.
    fn claim(&self) -> Option<usize> {
        let mut t = self.ticket.load(Ordering::Acquire);
        loop {
            let left = t & 0xFF;
            if left == 0 {
                return None;
            }
            match self
                .ticket
                .compare_exchange_weak(t, t - 1, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => return Some((((t >> 8) & 0xFF) - left) as usize),
                Err(now) => t = now,
            }
        }
    }

    /// Runs the claimed item `i` and marks it finished, also when it panics.
    fn execute(&self, i: usize, is_worker: bool) {
        let job = self.job.load(Ordering::Acquire);
        // SAFETY: the claim on `i` keeps `pending` above zero, so the job and its items are alive
        // and were published before the ticket; the swap gave `i` to this thread alone.
        let result = catch_unwind(AssertUnwindSafe(|| unsafe {
            let job = &*job;
            if is_worker {
                fp_control::set(job.fp);
            }
            (job.call)(job.batch, i);
        }));
        if result.is_err() {
            self.panicked.store(true, Ordering::Relaxed);
        }
        self.pending.fetch_sub(1, Ordering::Release);
    }
}

fn worker(shared: &Shared) {
    let mut spins = 0;
    while !shared.quit.load(Ordering::Acquire) {
        if let Some(i) = shared.claim() {
            shared.execute(i, true);
            spins = 0;
        } else if spins < WORKER_SPINS {
            spins += 1;
            std::hint::spin_loop();
        } else {
            // `unpark` before this call leaves a token, so a job published since the last `claim`
            // is never missed.
            std::thread::park();
            spins = 0;
        }
    }
}

/// The workers plus the layer buffers of a pass. Make and drop it outside the audio callback.
pub struct RenderPool {
    shared: Arc<Shared>,
    workers: Vec<JoinHandle<()>>,
    /// Output of each layer (after its FX rack) for one pass.
    pub(crate) buffers: Box<[[[f32; 2]; MAX_CHUNK]]>,
}

impl RenderPool {
    /// A pool without workers: everything runs on the calling thread.
    pub fn serial() -> Self {
        Self::new(1, || {})
    }

    /// A pool of `threads` threads, the caller included (`0` and `1` mean no workers). Each worker
    /// calls `on_start` first, for instance to raise its priority.
    pub fn new(threads: usize, on_start: fn()) -> Self {
        let shared = Arc::new(Shared::new());
        let workers = (1..threads.clamp(1, MAX_THREADS))
            .filter_map(|i| {
                let shared = Arc::clone(&shared);
                // A thread the OS refuses is left out: the others take its items.
                std::thread::Builder::new()
                    .name(format!("ns4-render-{i}"))
                    .spawn(move || {
                        on_start();
                        worker(&shared);
                    })
                    .ok()
            })
            .collect();
        Self {
            shared,
            workers,
            buffers: vec![[[0.0; 2]; MAX_CHUNK]; LAYERS].into_boxed_slice(),
        }
    }

    /// Threads that take part, the caller included.
    pub fn threads(&self) -> usize {
        self.workers.len() + 1
    }

    /// Calls `work` once for every item, spread over the pool, and returns when all are done.
    /// Allocation and lock free. Panics if an item panicked, after all the others finished.
    pub fn run<T: Send>(&mut self, items: &mut [T], work: fn(&mut T)) {
        let n = items.len();
        if self.workers.is_empty() || n < 2 {
            items.iter_mut().for_each(work);
            return;
        }
        assert!(n <= 0xFF, "the ticket counts at most 255 items");
        let batch = Batch {
            items: items.as_mut_ptr(),
            work,
        };
        let mut job = Job {
            batch: std::ptr::from_ref(&batch).cast(),
            call: call_item::<T>,
            fp: fp_control::get(),
        };
        let s = &*self.shared;
        s.job.store(&mut job, Ordering::Relaxed);
        s.pending.store(n, Ordering::Relaxed);
        let pass = (s.ticket.load(Ordering::Relaxed) >> 16) + 1;
        let n64 = n as u64;
        s.ticket
            .store(pass << 16 | n64 << 8 | n64, Ordering::Release);
        for w in self.workers.iter().take(n - 1) {
            w.thread().unpark();
        }
        while let Some(i) = s.claim() {
            s.execute(i, false);
        }
        let mut spins = 0;
        while s.pending.load(Ordering::Acquire) != 0 {
            if spins < CALLER_SPINS {
                spins += 1;
                std::hint::spin_loop();
            } else {
                std::thread::yield_now();
            }
        }
        if s.panicked.swap(false, Ordering::Relaxed) {
            panic!("a layer panicked while rendering");
        }
    }
}

impl Drop for RenderPool {
    fn drop(&mut self) {
        self.shared.quit.store(true, Ordering::Release);
        for w in self.workers.drain(..) {
            w.thread().unpark();
            let _ = w.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_item_runs_exactly_once_over_many_passes() {
        for threads in [1, 2, 4] {
            let mut pool = RenderPool::new(threads, || {});
            assert_eq!(pool.threads(), threads);
            let mut items = [0u32; LAYERS];
            for pass in 1..=20_000u32 {
                // Different lengths, so a late worker meets tickets of other shapes.
                let n = 1 + pass as usize % LAYERS;
                let before = items;
                pool.run(&mut items[..n], |x| *x += 1);
                for (i, (a, b)) in items.iter().zip(before).enumerate() {
                    assert_eq!(*a, b + u32::from(i < n), "pass {pass}, item {i}");
                }
            }
        }
    }

    #[test]
    fn workers_take_items_and_parked_workers_wake_up() {
        let mut pool = RenderPool::new(2, || {});
        let caller = std::thread::current().id();
        for _ in 0..3 {
            // Long enough for the worker to park.
            std::thread::sleep(std::time::Duration::from_millis(20));
            let mut ids = [None; 2];
            pool.run(&mut ids, |id| {
                std::thread::sleep(std::time::Duration::from_millis(50));
                *id = Some(std::thread::current().id());
            });
            assert!(ids.iter().all(Option::is_some));
            assert!(
                ids.iter().any(|id| *id != Some(caller)),
                "the worker never helped"
            );
        }
    }

    #[test]
    fn a_panicking_item_reaches_the_caller_and_the_pool_survives() {
        let mut pool = RenderPool::new(3, || {});
        let mut items = [1, 2, 3, 4];
        let r = catch_unwind(AssertUnwindSafe(|| {
            pool.run(&mut items, |x| {
                assert!(*x != 3, "item three");
                *x *= 10;
            });
        }));
        assert!(r.is_err());
        assert_eq!(items, [10, 20, 3, 40], "the other items finished");
        pool.run(&mut items, |x| *x = 0);
        assert_eq!(items, [0; 4]);
    }

    #[test]
    fn a_serial_pool_has_no_workers() {
        let mut pool = RenderPool::serial();
        assert_eq!(pool.threads(), 1);
        let mut ids = [None; 3];
        pool.run(&mut ids, |id| *id = Some(std::thread::current().id()));
        assert_eq!(ids, [Some(std::thread::current().id()); 3]);
    }
}
