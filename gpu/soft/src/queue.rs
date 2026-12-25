//! Queues: a thread each, which waits for fences, runs lists and signals, and
//! another, which sees to it that they end.

use crate::list::List;
use crate::sys::{Lock, Thread};
use crate::watch::{LOOK, Looks, Watch};
use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use opos_gputypes::Error;
use opos_gputypes::backend::{BackQueue, Crew, Point, Ready, System};

/// A fence of the queue's own.
struct Bell {
    system: Arc<dyn System>,
    fence: u64,
}

impl Bell {
    fn new(system: &Arc<dyn System>) -> Result<Bell, Error> {
        Ok(Bell { fence: system.fence(0)?, system: system.clone() })
    }

    fn at(&self, value: u64) -> Point {
        Point { fence: self.fence, value }
    }
}

impl Drop for Bell {
    fn drop(&mut self) {
        self.system.close_fence(self.fence);
    }
}

struct Job {
    lists: Vec<Arc<dyn Ready>>,
    wait: Vec<Point>,
    signal: Vec<Point>,
}

#[derive(Default)]
struct Jobs {
    given: u64,
    waiting: VecDeque<Job>,
}

/// What the queue and its threads share.
struct Work {
    crew: Arc<dyn Crew>,
    /// Counts the jobs given.
    bell: Bell,
    /// Rings once, when the queue goes; `gone` is set before.
    stop: Bell,
    gone: AtomicBool,
    /// Jobs done or given up.
    done: AtomicU64,
    watch: Watch,
    /// The device's.
    lost: Arc<AtomicBool>,
    jobs: Lock<Jobs>,
}

impl Work {
    fn system(&self) -> &dyn System {
        &*self.bell.system
    }

    /// Waits for a point. False: the queue stops.
    fn reach(&self, point: Point) -> bool {
        // A fence that was closed, or a lost device, is no reason to wait.
        _ = self.system().wait(&[point, self.stop.at(1)], false, -1);
        !self.gone.load(Ordering::Acquire)
    }

    fn run(&self) {
        while self.reach(self.bell.at(self.done.load(Ordering::Relaxed) + 1)) {
            let Some(job) = self.jobs.lock().waiting.pop_front() else { break };
            if job.wait.iter().all(|&p| self.reach(p)) && !self.lost.load(Ordering::Acquire) {
                for list in job.lists.iter().filter_map(|l| l.any().downcast_ref::<List>()) {
                    // SAFETY: the layer keeps what the lists name until this
                    // job has signalled, and its users order what they share.
                    // A list out of memory is left where it was, like a job
                    // of a real GPU that fails: nobody hangs behind it.
                    _ = unsafe { list.run(&*self.crew, &self.watch) };
                }
            }
            self.signal(&job);
            self.done.fetch_add(1, Ordering::Relaxed);
        }
        // Nobody hangs behind a queue that ends.
        let left = core::mem::take(&mut self.jobs.lock().waiting);
        left.iter().for_each(|job| self.signal(job));
    }

    /// Looks at the shaders as long as there are jobs.
    fn guard(&self) {
        let mut looks = Looks::default();
        while self.reach(self.bell.at(self.done.load(Ordering::Relaxed) + 1)) {
            _ = self.system().wait(&[self.stop.at(1)], true, LOOK);
            if looks.endless(&self.watch) {
                self.lost.store(true, Ordering::Release);
                return self.watch.stop();
            }
        }
    }

    /// Has both threads end, as soon as they can.
    fn end(&self) {
        self.gone.store(true, Ordering::Release);
        self.watch.stop();
        _ = self.system().signal(self.stop.at(1));
    }

    fn signal(&self, job: &Job) {
        job.signal.iter().for_each(|&p| _ = self.system().signal(p));
    }
}

pub struct Queue {
    work: Arc<Work>,
    _threads: [Thread; 2],
}

impl Queue {
    pub fn new(system: &Arc<dyn System>, crew: &Arc<dyn Crew>, lost: &Arc<AtomicBool>) -> Result<Queue, Error> {
        let work = Arc::new(Work {
            crew: crew.clone(),
            bell: Bell::new(system)?,
            stop: Bell::new(system)?,
            gone: AtomicBool::new(false),
            done: AtomicU64::new(0),
            watch: Watch::new(),
            lost: lost.clone(),
            jobs: Lock::default(),
        });
        let start = |body: fn(&Work)| {
            let work = work.clone();
            Thread::start(move || body(&work))
        };
        let runs = start(Work::run)?;
        let guards = start(Work::guard).inspect_err(|_| work.end())?;
        Ok(Queue { work, _threads: [runs, guards] })
    }
}

impl BackQueue for Queue {
    fn submit(&self, lists: &[Arc<dyn Ready>], wait: &[Point], signal: &[Point]) -> Result<(), Error> {
        if !lists.iter().all(|l| l.any().is::<List>()) {
            return Err(Error::Invalid("a list of another back end"));
        }
        if self.work.lost.load(Ordering::Acquire) {
            return Err(Error::Lost);
        }
        let mut jobs = self.work.jobs.lock();
        self.work.system().signal(self.work.bell.at(jobs.given + 1))?;
        jobs.given += 1;
        jobs.waiting.push_back(Job { lists: lists.to_vec(), wait: wait.to_vec(), signal: signal.to_vec() });
        Ok(())
    }
}

impl Drop for Queue {
    fn drop(&mut self) {
        self.work.end();
        // The threads' end is waited for when their field is dropped.
    }
}
