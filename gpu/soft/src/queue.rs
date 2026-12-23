//! Queues: a thread each, which waits for fences, runs lists and signals.

use crate::list::List;
use crate::sys::{Lock, Thread};
use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};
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

/// What the queue and its thread share.
struct Work {
    crew: Arc<dyn Crew>,
    /// Counts the jobs given.
    bell: Bell,
    /// Rings once, when the queue goes; `stopped` is set before.
    stop: Bell,
    stopped: AtomicBool,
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
        !self.stopped.load(Ordering::Acquire)
    }

    fn run(&self) {
        let mut done = 0;
        while self.reach(self.bell.at(done + 1)) {
            let Some(job) = self.jobs.lock().waiting.pop_front() else { break };
            done += 1;
            if job.wait.iter().all(|&p| self.reach(p)) {
                for list in job.lists.iter().filter_map(|l| l.any().downcast_ref::<List>()) {
                    // SAFETY: the layer keeps what the lists name until this
                    // job has signalled, and its users order what they share.
                    // A list out of memory is left where it was, like a job
                    // of a real GPU that fails: nobody hangs behind it.
                    _ = unsafe { list.run(&*self.crew, &self.stopped) };
                }
            }
            self.signal(&job);
        }
        // Nobody hangs behind a queue that ends.
        let left = core::mem::take(&mut self.jobs.lock().waiting);
        left.iter().for_each(|job| self.signal(job));
    }

    fn signal(&self, job: &Job) {
        job.signal.iter().for_each(|&p| _ = self.system().signal(p));
    }
}

pub struct Queue {
    work: Arc<Work>,
    _thread: Thread,
}

impl Queue {
    pub fn new(system: &Arc<dyn System>, crew: &Arc<dyn Crew>) -> Result<Queue, Error> {
        let work = Arc::new(Work { crew: crew.clone(), bell: Bell::new(system)?, stop: Bell::new(system)?, stopped: AtomicBool::new(false), jobs: Lock::default() });
        let thread = Thread::start({
            let work = work.clone();
            move || work.run()
        })?;
        Ok(Queue { work, _thread: thread })
    }
}

impl BackQueue for Queue {
    fn submit(&self, lists: &[Arc<dyn Ready>], wait: &[Point], signal: &[Point]) -> Result<(), Error> {
        if !lists.iter().all(|l| l.any().is::<List>()) {
            return Err(Error::Invalid("a list of another back end"));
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
        self.work.stopped.store(true, Ordering::Release);
        _ = self.work.system().signal(self.work.stop.at(1));
        // The thread's end is waited for when its field is dropped.
    }
}
