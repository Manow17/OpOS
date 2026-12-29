//! Queries and predication.
//!
//! A list ends whenever it must, and so does what the GPU counts in it: a
//! query's answer is the sum of its slices, one for each list (and each stretch
//! between the runtime's own draws) that something was drawn in.

use super::Context;
use super::recorder::{Recorder, pointer};
use super::state::{State, part};
use super::Work;
use crate::memory::Place;
use crate::query::{Query, predicate, size};
use alloc::vec::Vec;
use opos_com::{E_INVALIDARG, S_FALSE, S_OK};
use opos_d3d_abi::d3d11::*;
use opos_d3d_abi::dxgi::DXGI_ERROR_INVALID_CALL;
use opos_d3d_abi::Held;
use opos_gputypes::{Command, Error, QueryKind, Use};

/// Ticks of a second, as WARP counts them.
const FREQUENCY: u64 = 10_000_000;
/// The most numbers that a query has.
const NUMBERS: usize = 11;

/// What a query has counted so far.
#[derive(Default)]
pub struct Progress {
    phase: Phase,
    /// Another one for each time it is ended.
    serial: u64,
    slices: Vec<Place>,
    /// Where its end is, on the immediate context's fence.
    point: u64,
}

#[derive(Default, Clone, Copy, PartialEq)]
enum Phase {
    #[default]
    New,
    Open,
    Ended,
}

/// A query between its Begin and its End.
pub struct Open {
    query: Held<Query>,
    /// What it counts into in this list.
    slice: Option<Place>,
}

/// What the layer counts for a query, and in how many numbers. None: nothing
/// that is counted between two places.
fn counts(kind: D3D11_QUERY) -> Option<(QueryKind, u64)> {
    match kind {
        D3D11_QUERY_OCCLUSION => Some((QueryKind::Samples, 1)),
        D3D11_QUERY_OCCLUSION_PREDICATE => Some((QueryKind::AnySample, 1)),
        D3D11_QUERY_PIPELINE_STATISTICS => Some((QueryKind::Statistics, NUMBERS as u64)),
        _ => None,
    }
}

fn only_ends(kind: D3D11_QUERY) -> bool {
    matches!(kind, D3D11_QUERY_EVENT | D3D11_QUERY_TIMESTAMP)
}

impl Progress {
    /// The sum of its slices, which the GPU has written.
    fn sum(&self) -> [u64; NUMBERS] {
        let mut sum = [0u64; NUMBERS];
        for slice in &self.slices {
            for (i, sum) in sum.iter_mut().enumerate().take(slice.buffer.size as usize / 8) {
                // SAFETY: inside the slice.
                *sum = sum.wrapping_add(unsafe { pointer(&slice.buffer).cast::<u64>().add(i).read_volatile() });
            }
        }
        sum
    }
}

/// What a program gets.
fn answer(kind: D3D11_QUERY, sum: &[u64; NUMBERS], frequency: u64) -> Vec<u8> {
    let words = |numbers: &[u64]| numbers.iter().flat_map(|n| n.to_le_bytes()).collect();
    match kind {
        D3D11_QUERY_EVENT => 1u32.to_le_bytes().to_vec(),
        D3D11_QUERY_TIMESTAMP => words(&[(u128::from(sum[0]) * u128::from(FREQUENCY) / u128::from(frequency.max(1))) as u64]),
        // Never disjoint: the clock does not change its pace.
        D3D11_QUERY_TIMESTAMP_DISJOINT => words(&[FREQUENCY, 0]),
        _ if predicate(kind) => u32::from(sum[0] != 0).to_le_bytes().to_vec(),
        _ => words(&sum[..size(kind).unwrap_or(0) as usize / 8]),
    }
}

impl Recorder {
    pub fn begin(&mut self, query: &Held<Query>) {
        if only_ends(query.desc.Query) {
            return;
        }
        self.stop(query);
        let mut progress = query.progress.lock();
        progress.slices.clear();
        progress.phase = Phase::Open;
        drop(progress);
        self.open.push(Open { query: query.clone(), slice: None });
    }

    pub fn end(&mut self, query: &Held<Query>) {
        let kind = query.desc.Query;
        if only_ends(kind) || !self.stop(query) {
            query.progress.lock().slices.clear();
        }
        if kind == D3D11_QUERY_TIMESTAMP
            && let Ok(slice) = self.slice(1)
        {
            self.push(Command::QueryEnd { kind: QueryKind::Time, to: slice.buffer.clone() });
            query.progress.lock().slices.push(slice);
        }
        // Its answer comes with this list, even if there is nothing else in it.
        self.count_one();
        let mut progress = query.progress.lock();
        progress.phase = Phase::Ended;
        progress.serial += 1;
        progress.point = self.point();
    }

    /// Whether it was open.
    fn stop(&mut self, query: &Held<Query>) -> bool {
        let Some(at) = self.open.iter().position(|o| core::ptr::eq(&*o.query, &**query)) else { return false };
        self.pause(at);
        self.open.swap_remove(at);
        true
    }

    /// Memory for a query's numbers, which this list writes.
    fn slice(&mut self, numbers: u64) -> Result<Place, Error> {
        let slice = self.device.memory.buffer(numbers * 8, true)?;
        self.bytes(&slice.buffer, &slice.hold, Use::CopyTo);
        Ok(slice)
    }

    fn pause(&mut self, at: usize) {
        let open = &mut self.open[at];
        if let (Some(slice), Some((kind, _))) = (open.slice.take(), counts(open.query.desc.Query)) {
            open.query.progress.lock().slices.push(slice.clone());
            self.list.push(Command::QueryEnd { kind, to: slice.buffer });
        }
    }

    /// The list ends, or the runtime draws something itself: nothing of that
    /// is counted.
    pub fn pause_queries(&mut self) {
        (0..self.open.len()).for_each(|at| self.pause(at));
    }

    /// Something of the program's is about to be drawn.
    pub fn resume_queries(&mut self) {
        for at in 0..self.open.len() {
            let Some((kind, numbers)) = counts(self.open[at].query.desc.Query).filter(|_| self.open[at].slice.is_none()) else { continue };
            if let Ok(slice) = self.slice(numbers) {
                self.push(Command::QueryBegin { kind, to: slice.buffer.clone() });
                self.open[at].slice = Some(slice);
            }
        }
    }

    /// Has the GPU leave out what comes next, or not, as the state says.
    pub fn predicated(&mut self, state: &State) {
        let wants = state.predicate.as_ref().and_then(|query| {
            let progress = query.progress.lock();
            // One that has no answer yet holds up nothing.
            (progress.phase == Phase::Ended).then(|| (&raw const **query as usize, progress.serial, state.predicate_value))
        });
        if self.condition == wants {
            return;
        }
        let condition = state.predicate.as_ref().filter(|_| wants.is_some()).and_then(|query| self.condition(query).ok());
        self.unconditional();
        if let Some(from) = condition {
            self.bytes(&from.buffer, &from.hold, Use::Indirect);
            self.push(Command::Predicate { from: Some(from.buffer), equal_zero: !state.predicate_value });
            self.condition = wants;
        }
    }

    /// The runtime's own work is never left out.
    pub fn unconditional(&mut self) {
        if self.condition.take().is_some() {
            self.push(Command::Predicate { from: None, equal_zero: false });
            // What stands in for constants may not have been written.
            self.dirty |= part::each(part::CONSTANTS);
        }
    }

    /// A predicate's answer as one number that the GPU reads.
    fn condition(&mut self, query: &Query) -> Result<Place, Error> {
        let (slices, point) = {
            let progress = query.progress.lock();
            (progress.slices.clone(), progress.point)
        };
        if let [one] = &slices[..] {
            return Ok(one.clone());
        }
        // The GPU does not add: for once it is waited for.
        if !slices.is_empty() {
            self.over(point, true)?;
        }
        let sum = query.progress.lock().sum()[0];
        let place = self.device.memory.buffer(8, false)?;
        // SAFETY: a new place of that size.
        unsafe { pointer(&place.buffer).cast::<u64>().write(sum) };
        Ok(place)
    }
}

impl Context {
    /// GetData: S_FALSE while the answer is not there; `data` gets it if it
    /// is as long as that.
    pub fn data(&self, query: &Query, data: Option<&mut [u8]>, flags: u32) -> i32 {
        let kind = query.desc.Query;
        if self.deferred {
            return DXGI_ERROR_INVALID_CALL;
        }
        // A predicate that is only a hint tells programs nothing.
        let hint = query.desc.MiscFlags & D3D11_QUERY_MISC_PREDICATEHINT != 0;
        if hint || flags & !D3D11_ASYNC_GETDATA_DONOTFLUSH != 0 || data.as_ref().is_some_and(|d| Some(d.len() as u32) != size(kind)) {
            return E_INVALIDARG;
        }
        let mut entered = self.enter();
        let Work::Now(rec) = &mut entered.inner.work else { return self.child.device().removed() };
        let point = {
            let progress = query.progress.lock();
            if progress.phase != Phase::Ended {
                return DXGI_ERROR_INVALID_CALL;
            }
            progress.point
        };
        if rec.passed() < point {
            if point == rec.point() && flags & D3D11_ASYNC_GETDATA_DONOTFLUSH == 0 {
                _ = rec.submit(None);
            }
            return S_FALSE;
        }
        let lost = rec.device.removed();
        if lost != S_OK {
            return lost;
        }
        if let Some(data) = data {
            data.copy_from_slice(&answer(kind, &query.progress.lock().sum(), rec.device.gpu.device.info().timer));
        }
        S_OK
    }
}
