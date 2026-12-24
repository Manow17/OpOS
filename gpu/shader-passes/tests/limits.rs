//! A valid shader as large as one may be takes memory by its size, not by its
//! variables times its blocks.

use opos_shader::*;
use opos_shader_passes::{facts, optimize};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// The system's memory, of which there is only so much.
struct Little {
    used: AtomicUsize,
}

const MOST: usize = 1 << 30;

// SAFETY: what the system gives, or nothing.
unsafe impl GlobalAlloc for Little {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if self.used.fetch_add(layout.size(), Relaxed) + layout.size() > MOST {
            return core::ptr::null_mut();
        }
        // SAFETY: the caller's promise.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        self.used.fetch_sub(layout.size(), Relaxed);
        // SAFETY: the caller's promise.
        unsafe { System.dealloc(at, layout) }
    }
}

#[global_allocator]
static MEMORY: Little = Little { used: AtomicUsize::new(0) };

/// As many loops as may be, each with a variable of its own out of
/// as many as there may be.
#[test]
fn many_loops_and_variables() {
    let mut s = read("shader compute group 8 1 1 shared 64\n0 {\n}").unwrap();
    s.vars = vec![Type::I32; check::VALUES];
    let give = |s: &mut Shader, of, op| {
        s.values.push(of);
        Inst { first: Value(s.values.len() as u32 - 1), count: 1, op }
    };
    let nothing = |op| Inst { first: Value(0), count: 0, op };
    let word = give(&mut s, Type::I32, Op::RootWord(0));
    let end = word.first;
    s.blocks[0].push(word);
    let loops = (check::BLOCKS as u32 - 1) / 2;
    for i in 0..loops {
        let (var, body, leave) = (Var(i * (check::VALUES as u32 / loops)), Block(2 * i + 1), Block(2 * i + 2));
        let was = give(&mut s, Type::I32, Op::Get(var));
        let over = give(&mut s, Type::Bool, Op::Compare(Cmp::LtU, end, was.first));
        let next = give(&mut s, Type::I32, Op::Binary(Bin::Add, was.first, end));
        let store = nothing(Op::Store { to: Place::Shared, at: end, values: [was.first; 4], count: 1 });
        let out = nothing(Op::If { on: over.first, then: leave, other: None });
        let set = nothing(Op::Set(var, next.first));
        s.blocks.extend([vec![was, over, store, out, next, set], vec![nothing(Op::Break)]]);
        s.blocks[0].push(nothing(Op::Loop(body)));
    }
    assert_eq!(check(&s), Ok(()));
    assert_eq!(facts(&s).varies.len(), s.values.len());
    optimize(&mut s);
    assert_eq!(check(&s), Ok(()));
    assert_eq!((s.vars.len(), s.blocks.len()), (loops as usize, 2 * loops as usize + 1));
}
