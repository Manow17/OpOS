//! Queries on the render engine: counters read before and after, and their
//! difference (2a:1126, 2c2:967 on).

use crate::batch::Batch;
use crate::caches;
use crate::forms::pipe_control as pc;
use crate::list::{List, held};
use crate::numbers::{Do, Keep};
use opos_gputypes::{Error, QueryKind};

/// Counters in the order of Direct3D 11's statistics: vertices, primitives,
/// vertex shaders, geometry shaders and their primitives, primitives into the
/// clipper and out of it, pixel, hull, domain and compute shaders.
const COUNTERS: [u32; 11] = [0x2310, 0x2318, 0x2320, 0x2328, 0x2330, 0x2338, 0x2340, 0x2348, 0x2300, 0x2308, 0x2290];

/// What the engine writes when everything before is done.
#[derive(Clone, Copy)]
enum Write {
    Samples = 2,
    Time = 3,
}

fn write(batch: &mut Batch, what: Write, to: u64) {
    if let Write::Samples = what {
        batch.put(&pc::FORM, |f| {
            f.on(&[pc::DEPTH_STALL_ENABLE]);
        });
    }
    batch.put(&pc::FORM, |f| {
        f.set(pc::POST_SYNC_OPERATION, what as u32).set(pc::ADDRESS, to);
        match what {
            Write::Samples => f.on(&[pc::DEPTH_STALL_ENABLE]),
            Write::Time => f.on(&[pc::COMMAND_STREAMER_STALL_ENABLE]),
        };
    });
}

impl List<'_> {
    fn rest(&mut self) {
        self.engine.wait(caches::WAIT);
        self.engine.settle();
    }

    pub fn begin(&mut self, kind: QueryKind, to: u64) -> Result<(), Error> {
        let kept = self.engine.batch.states.write(&[0; 32], 64)?;
        match kind {
            QueryKind::Time => return Ok(()),
            QueryKind::Output(_) => return Err(Error::Unsupported),
            QueryKind::Samples | QueryKind::AnySample => write(&mut self.engine.batch, Write::Samples, kept),
            QueryKind::Statistics => {
                self.rest();
                let first = !self.queries.iter().any(|q| q.0 == QueryKind::Statistics);
                let mut n = self.numbers();
                if first {
                    n.is(held::EXCESS, 0);
                }
                n.store(held::EXCESS, kept + 88);
                for (i, counter) in COUNTERS.into_iter().enumerate() {
                    n.take(0, counter);
                    n.store(0, kept + 8 * i as u64);
                }
            }
        }
        self.queries.push((kind, to, kept));
        Ok(())
    }

    pub fn end(&mut self, kind: QueryKind, to: u64) -> Result<(), Error> {
        if kind == QueryKind::Time {
            self.engine.settle();
            write(&mut self.engine.batch, Write::Time, to);
            return Ok(());
        }
        let Some(i) = self.queries.iter().rposition(|q| (q.0, q.1) == (kind, to)) else {
            return Err(Error::Invalid("a query that did not begin"));
        };
        let (_, _, kept) = self.queries.remove(i);
        if kind == QueryKind::Statistics {
            self.rest();
            let mut n = self.numbers();
            for (i, counter) in COUNTERS.into_iter().enumerate() {
                n.take(0, counter);
                n.load(1, kept + 8 * i as u64);
                n.work(0, 0, Do::Sub, 1, Keep::Result);
                if i == 10 {
                    // Less what the back end computed in between.
                    n.load(1, kept + 88);
                    n.work(1, held::EXCESS, Do::Sub, 1, Keep::Result);
                    n.work(0, 0, Do::Sub, 1, Keep::Result);
                }
                n.store(0, to + 8 * i as u64);
            }
            return Ok(());
        }
        write(&mut self.engine.batch, Write::Samples, kept + 8);
        // What the pipe writes later has to be there before it is read (8:23).
        self.engine.batch.put(&pc::FORM, |f| {
            f.on(&[pc::COMMAND_STREAMER_STALL_ENABLE, pc::PIPE_CONTROL_FLUSH_ENABLE]);
        });
        let mut n = self.numbers();
        n.load(0, kept + 8);
        n.load(1, kept);
        n.work(0, 0, Do::Sub, 1, Keep::Result);
        if kind == QueryKind::AnySample {
            n.is(1, 1);
            n.work(0, 0, Do::Or, 0, Keep::NotZero);
            n.work(0, 0, Do::And, 1, Keep::Result);
        }
        n.store(0, to);
        Ok(())
    }
}
