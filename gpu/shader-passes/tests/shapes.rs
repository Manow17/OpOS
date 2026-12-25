//! What the passes make of small shaders, line by line.

mod common;

use common::{compare, lines};
use opos_shader::read;
use opos_shader_passes::{Passes, once, optimize};

/// `body` after the passes, as [`lines`].
fn after(vars: &str, body: &str) -> Vec<String> {
    let mut s = read(&format!("shader compute group 8 1 1 shared 64\n{vars}\n0 {{\n{body}\n}}")).unwrap();
    optimize(&mut s);
    lines(&s)
}

#[track_caller]
fn becomes(vars: &str, body: &str, want: &str) {
    let want: Vec<&str> = want.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    assert_eq!(after(vars, body), want);
}

#[test]
fn sums_and_products() {
    becomes(
        "",
        "v0 i32 = root 0
        v1 i32 = const 3
        v2 i32 = const 4
        v3 i32 = add v0 v1
        v4 i32 = add v2 v3
        v5 i32 = root 0
        v6 i32 = add v5 v1
        v7 i32 = mul v4 v2
        v8 i32 = sub v7 v6
        store shared v1 1 v8 v8 v8 v8",
        "v3 i32 = root 0
        v4 i32 = add v3 #3
        v5 i32 = add v3 #7
        v6 i32 = shl v5 #2
        v7 i32 = sub v6 v4
        store shared #3 1 v7 v7 v7 v7",
    );
}

/// What takes denormals away stays where they would be seen, a zero added to
/// what may be -0 too.
#[test]
fn floats_keep_their_bits() {
    becomes(
        "",
        "v0 f32 = root 0
        v1 f32 = const 1.0
        v2 f32 = mul v0 v1
        v3 f32 = mul v2 v2
        v4 f32 = mul v3 v1
        v5 f32 = const 0.0
        v6 f32 = add v4 v5
        v7 f32 = const 4.0
        v8 f32 = div v6 v7
        v9 i32 = const 0
        store shared v9 2 v8 v2 v2 v2",
        "v4 f32 = root 0
        v5 f32 = mul v4 #1.0
        v6 f32 = mul v4 v4
        v7 f32 = add v6 #0.0
        v8 f32 = mul v7 #0.25
        store shared #0 2 v8 v5 v5 v5",
    );
}

#[test]
fn a_variable_of_two_blocks() {
    becomes(
        "var i32",
        "v0 i32 = root 0
        v1 i32 = root 1
        v2 bool = lt v0 v1
        if v2 1 {
            set x0 v0
        } else 2 {
            set x0 v1
        }
        v3 i32 = get x0
        store shared v1 1 v3 v3 v3 v3",
        "v0 i32 = root 0
        v1 i32 = root 1
        v2 bool = lt v0 v1
        v3 i32 = select v2 v0 v1
        store shared v1 1 v3 v3 v3 v3",
    );
}

/// The variable is false before and true inside: it is the condition.
#[test]
fn a_variable_that_is_a_condition() {
    becomes(
        "var bool",
        "v0 i32 = root 0
        v1 i32 = root 1
        v2 bool = lt v0 v1
        v3 bool = const true
        if v2 1 {
            set x0 v3
        }
        v4 bool = get x0
        v5 i32 = convert bool_to_int v4
        store shared v1 1 v5 v5 v5 v5",
        "v0 i32 = root 0
        v1 i32 = root 1
        v2 bool = lt v0 v1
        v3 i32 = convert bool_to_int v2
        store shared v1 1 v3 v3 v3 v3",
    );
}

/// The second load is the first; the third may find what was stored.
#[test]
fn loads_until_a_store() {
    becomes(
        "",
        "v0 i32 = root 0
        v1 i32 = const 16
        v2 i32 = load shared v0
        v3 i32 = load shared v0
        store shared v1 1 v2 v2 v2 v2
        v4 i32 = load shared v0
        v5 i32 = add v2 v3
        v6 i32 = add v5 v4
        store shared v1 1 v6 v6 v6 v6",
        "v1 i32 = root 0
        v2 i32 = load shared v1
        store shared #16 1 v2 v2 v2 v2
        v3 i32 = load shared v1
        v4 i32 = add v2 v2
        v5 i32 = add v3 v4
        store shared #16 1 v5 v5 v5 v5",
    );
}

#[test]
fn a_loop_for_nobody() {
    becomes(
        "var i32",
        "v0 i32 = root 0
        v1 i32 = const 1
        loop 1 {
            v2 i32 = get x0
            v3 i32 = add v2 v1
            set x0 v3
            v4 bool = le v0 v3
            if v4 2 {
                break
            }
        }",
        "",
    );
}

/// A loop that turns once, a condition asked again, a Return at the end.
#[test]
fn flow_that_is_known() {
    becomes(
        "var i32",
        "v0 i32 = root 0
        v1 i32 = root 1
        v2 bool = lt v0 v1
        loop 1 {
            v3 i32 = add v0 v1
            set x0 v3
            break
        }
        v4 i32 = get x0
        if v2 2 {
            if v2 3 {
                store shared v0 1 v4 v4 v4 v4
            } else 4 {
                store shared v1 1 v4 v4 v4 v4
            }
            return
        }",
        "v0 i32 = root 0
        v1 i32 = root 1
        v2 bool = lt v0 v1
        v3 i32 = add v0 v1
        if v2 1 {
            store shared v0 1 v3 v3 v3 v3
        }",
    );
}

/// A load from before a loop is not the one inside, which a store of the turn
/// before may have changed.
#[test]
fn loads_in_a_loop() {
    let same = "v1 i32 = root 0
        v2 i32 = load shared v1
        loop 1 {
            v3 i32 = load shared v1
            v4 bool = le v2 v3
            if v4 2 {
                break
            }
            v5 i32 = add v3 #1
            store shared v1 1 v5 v5 v5 v5
        }";
    becomes("", &same.replace("v1 i32 =", "v0 i32 = const 1\nv1 i32 =").replace("#1", "v0"), same);
}

/// A loop that may turn again stays, though it ends with a Break.
#[test]
fn a_loop_with_a_continue() {
    let same = "v1 i32 = root 0
        loop 1 {
            v2 i32 = atomic add shared v1 #1
            v3 bool = lt v2 v1
            if v3 2 {
                continue
            }
            break
        }";
    becomes("", &same.replace("v1 i32 =", "v0 i32 = const 1\nv1 i32 =").replace("#1", "v0"), same);
}

/// Every Break leaves the same behind; what is set twice is set once.
#[test]
fn a_loop_left_in_two_ways() {
    becomes(
        "var i32
        var i32",
        "v0 i32 = root 0
        v1 i32 = const 1
        loop 1 {
            v2 i32 = atomic add shared v0 v1
            set x1 v2
            set x1 v0
            v3 bool = lt v2 v0
            if v3 2 {
                break
            }
            v4 bool = eq v2 v0
            if v4 3 {
                break
            }
        }
        v5 i32 = get x1
        store shared v1 1 v5 v5 v5 v5",
        "v1 i32 = root 0
        loop 1 {
            v2 i32 = atomic add shared v1 #1
            v3 bool = lt v2 v1
            if v3 2 {
                break
            }
            v4 bool = eq v1 v2
            if v4 3 {
                break
            }
        }
        store shared #1 1 v1 v1 v1 v1",
    );
}

/// Two values at two Breaks: the variable has to carry them.
#[test]
fn a_loop_left_with_two_values() {
    let same = "v1 i32 = root 0
        loop 1 {
            v2 i32 = atomic add shared v1 #1
            v3 bool = lt v2 v1
            if v3 2 {
                set x0 #1
                break
            }
            v4 bool = eq v1 v2
            if v4 3 {
                set x0 v1
                break
            }
        }
        v5 i32 = get x0
        store shared #1 1 v5 v5 v5 v5";
    becomes("var i32", &same.replace("v1 i32 =", "v0 i32 = const 1\nv1 i32 =").replace("#1", "v0"), same);
}

/// What is set and set again before anybody asks is set once.
#[test]
fn a_variable_set_twice() {
    becomes(
        "var i32",
        "v0 i32 = root 0
        v1 i32 = const 1
        loop 1 {
            v2 i32 = get x0
            v3 i32 = atomic add shared v0 v2
            set x0 v0
            set x0 v3
            v4 bool = lt v3 v0
            if v4 2 {
                break
            }
        }",
        "v0 i32 = root 0
        loop 1 {
            v1 i32 = get x0
            v2 i32 = atomic add shared v0 v1
            set x0 v2
            v3 bool = lt v2 v0
            if v3 2 {
                break
            }
        }",
    );
}

/// What is not valid stays as it is.
#[test]
fn nothing_of_what_is_wrong() {
    let mut s = read("shader compute\n0 {\nv0 i32 = root 0\n}").unwrap();
    s.blocks[0][0].first.0 = 7;
    let before = s.clone();
    optimize(&mut s);
    assert_eq!(s, before);
}

/// A block run for every lane still reads its variable after it wrote it.
#[test]
fn a_get_behind_its_set() {
    let text = "shader compute group 8 1 1 shared 64
var i32
0 {
  v0 i32 = system local_x
  v1 i32 = const 2
  v2 i32 = shl v0 v1
  v3 bool = lt v0 v1
  if v3 1 {
    set x0 v2
    v4 i32 = get x0
    v5 i32 = add v4 v1
    set x0 v5
  }
  v6 i32 = get x0
  store shared v2 1 v6 v6 v6 v6
}";
    let s = read(text).unwrap();
    for passes in [Passes { flat: true, ..Passes::NONE }, Passes { flat: true, vars: true, ..Passes::NONE }] {
        (0..8).for_each(|seed| compare(seed, &s, &once(&s, passes)).unwrap());
    }
}
