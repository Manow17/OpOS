//! Graphs of the last minute.

use crate::layout::GRAPH_TITLE;
use alloc::vec::Vec;
use opos_winapp::gdi::{Dc, gui_font, mix};
use opos_winapp::listview::{LINE, TEXT, TEXT_DIM, WINDOW};
use opos_winapp::sys::{DT_LEFT, DT_RIGHT};

/// Samples a graph shows.
const SAMPLES: usize = 60;
const GRID: u32 = 0xEEF0F3;

/// Percentages, the newest last.
#[derive(Default)]
pub struct History(Vec<u32>);

impl History {
    pub fn push(&mut self, percent: u32) {
        if self.0.len() == SAMPLES {
            self.0.remove(0);
        }
        self.0.push(percent);
    }

    pub fn last(&self) -> u32 {
        self.0.last().copied().unwrap_or(0)
    }

    /// A graph in `r`: its title (in the font `d` has) and value above, the
    /// percentages below, the newest on the right, a line over a tint.
    pub fn draw(&self, d: Dc, r: [i32; 4], title: &str, value: &str, colour: u32) {
        let t = [r[0], r[1], r[2], r[1] + GRAPH_TITLE];
        d.text(title, [t[0] + 2, t[1], t[2], t[3]], TEXT, DT_LEFT);
        let bold = d.font(gui_font());
        d.text(value, [t[0], t[1], t[2] - 2, t[3]], TEXT_DIM, DT_RIGHT);
        d.font(bold);
        let p = [r[0], t[3], r[2], r[3]];
        d.fill(p, WINDOW);
        let (pw, ph) = (p[2] - p[0] - 2, p[3] - p[1] - 2);
        for k in 1..4 {
            d.hline(p[0] + 1, p[2] - 1, p[1] + 1 + ph * k / 4, GRID);
        }
        for k in 1..6 {
            let x = p[0] + 1 + pw * k / 6;
            d.fill([x, p[1] + 1, x + 1, p[3] - 1], GRID);
        }
        let history = &self.0;
        if history.len() >= 2 {
            let step = |i: usize| p[0] + 1 + pw * (SAMPLES - history.len() + i) as i32 / (SAMPLES as i32 - 1);
            let y = |v: u32| p[3] - 1 - (ph * v.min(100) as i32 / 100);
            let line: Vec<[i32; 2]> = history.iter().enumerate().map(|(i, &v)| [step(i), y(v)]).collect();
            let mut area = line.clone();
            area.push([step(history.len() - 1), p[3] - 1]);
            area.push([step(0), p[3] - 1]);
            d.polygon(&area, mix(WINDOW, colour, 48));
            d.polyline(&line, colour, 2);
        }
        d.frame(p, LINE);
    }
}
