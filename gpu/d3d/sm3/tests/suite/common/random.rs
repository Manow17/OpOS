//! Shaders at random that Direct3D takes, as text. What they calculate is
//! exact on every device: nothing approximated, nothing without a bound.

pub struct Random(u64);

impl Random {
    pub fn new(seed: u64) -> Random {
        Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ 0x5851_f42d_4c95_7f2d)
    }

    pub fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(0x1405_7b7e_f767_814f);
        let x = self.0;
        (((x >> 18) ^ x) >> 27) as u32 ^ (x >> 59) as u32
    }

    pub fn below(&mut self, n: usize) -> usize {
        self.next() as usize % n
    }

    pub fn once_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }

    pub fn of<'a, T: ?Sized>(&mut self, list: &[&'a T]) -> &'a T {
        list[self.below(list.len())]
    }
}

/// Writes a line.
macro_rules! say {
    ($to:expr, $($what:tt)*) => {{
        let line = format!($($what)*);
        $to.text.push_str(&line);
        $to.text.push('\n');
    }};
}

/// Temporaries a shader has. The two behind them are its own.
const TEMPS: usize = 6;

struct Writer<'a> {
    r: &'a mut Random,
    pixel: bool,
    model: u8,
    text: String,
    /// Blocks open, and loops with `aL` among them.
    depth: usize,
    loops: usize,
    rounds: usize,
    left: usize,
    /// In a subroutine that is called under a condition nothing more nests.
    labels: usize,
}

fn mask(bits: usize) -> String {
    if bits == 15 { String::new() } else { std::iter::once('.').chain("xyzw".chars().enumerate().filter(|c| bits >> c.0 & 1 != 0).map(|c| c.1)).collect() }
}

impl Writer<'_> {
    fn three(&self) -> bool {
        self.model >= 0x30
    }

    fn part(&mut self) -> char {
        ['x', 'y', 'z', 'w'][self.r.below(4)]
    }

    fn temp(&mut self) -> String {
        format!("r{}", self.r.below(TEMPS))
    }

    /// An operand; one of an instruction may be another file than temporaries.
    fn src(&mut self, other: &mut bool) -> String {
        let special = *other && self.r.once_in(2);
        let mut s = if special {
            *other = false;
            let addressed = !self.pixel && self.r.once_in(3);
            match self.r.below(3) {
                0 if addressed && self.loops > 0 && self.three() => format!("c[aL + {}]", self.r.below(30)),
                0 | 1 if addressed => format!("c[a0.{} + {}]", self.part(), 8 + self.r.below(30)),
                0 => format!("v{}", self.r.below(4)),
                _ => format!("c{}", 1 + self.r.below(12)),
            }
        } else {
            self.temp()
        };
        let absolute = self.three() && self.r.once_in(5);
        if absolute {
            s += "_abs";
        }
        if self.r.once_in(4) {
            s = format!("-{s}");
        }
        // ps_2_0 has few swizzles.
        let swizzle = match self.r.below(4) {
            0 => format!(".{}", self.part()),
            1 if !self.pixel || self.model > 0x20 => format!(".{}", (0..4).map(|_| self.part()).collect::<String>()),
            1 => self.r.of(&[".yzxw", ".zxyw", ".wzyx"]).to_string(),
            _ => String::new(),
        };
        s + &swizzle
    }

    fn inst(&mut self) {
        let mut other = true;
        let predicate = if self.model > 0x20 && self.r.once_in(6) { self.r.of(&["(p0) ", "(!p0) ", "(p0.x) ", "(!p0.z) ", "(p0.w) "]) } else { "" };
        let sat = if (self.three() || self.pixel) && self.r.once_in(5) { "_sat" } else { "" };
        let d = self.r.below(TEMPS);
        let m = 1 + self.r.below(15);
        let held = |me: &mut Self| {
            say!(me, "min r{d}, r{d}, c0.x");
            say!(me, "max r{d}, r{d}, c0.y");
        };
        let ops: &[&str] = if self.pixel {
            &["mov", "add", "mul", "mad", "min", "max", "frc", "abs", "lrp", "dp3", "dp4", "dp2add", "cmp", "crs", "m3x3", "m4x4", "sincos", "texldl"]
        } else {
            &["mov", "add", "mul", "mad", "min", "max", "frc", "abs", "lrp", "dp3", "dp4", "slt", "sge", "crs", "m3x3", "m4x3", "m3x2", "sgn", "sincos", "mova"]
        };
        match self.r.of(ops) {
            op @ ("mov" | "frc" | "abs") => {
                let s = self.src(&mut other);
                let sat = if op == "frc" { "" } else { sat };
                say!(self, "{predicate}{op}{sat} r{d}{}, {s}", mask(m));
            }
            op @ ("add" | "mul" | "min" | "max" | "slt" | "sge") => {
                let (x, y) = (self.src(&mut other), self.src(&mut other));
                say!(self, "{predicate}{op}{sat} r{d}{}, {x}, {y}", mask(m));
                if op == "mul" {
                    held(self);
                }
            }
            op @ ("dp3" | "dp4") => {
                let (x, y) = (self.src(&mut other), self.src(&mut other));
                say!(self, "{predicate}{op}{sat} r{d}{}, {x}, {y}", mask(m));
                held(self);
            }
            op @ ("mad" | "cmp") => {
                let [x, y, z] = [0; 3].map(|_| self.src(&mut other));
                say!(self, "{predicate}{op}{sat} r{d}{}, {x}, {y}, {z}", mask(m));
                held(self);
            }
            "lrp" => {
                // The result may not be what it reads.
                let [x, y, z] = [0; 3].map(|_| self.src(&mut other));
                say!(self, "lrp r6{}, {x}, {y}, {z}", mask(m));
                say!(self, "mov r{d}{}, r6", mask(m));
                held(self);
            }
            "dp2add" => {
                let (x, y) = (self.src(&mut other), self.src(&mut other));
                let (z, c) = (self.temp(), self.part());
                say!(self, "dp2add r{d}{}, {x}, {y}, {z}.{c}", mask(m));
                held(self);
            }
            "crs" => {
                let (x, y) = (self.temp(), self.temp());
                say!(self, "crs r6.xyz, {x}, {y}");
                say!(self, "mov r{d}.xyz, r6");
                held(self);
            }
            op @ ("m3x3" | "m4x4" | "m4x3" | "m3x2") => {
                let bits = match op {
                    "m4x4" => 15,
                    "m3x2" => 3,
                    _ => 7,
                };
                let x = self.temp();
                say!(self, "{op} r6{}, {x}, c{}", mask(bits), 1 + self.r.below(8));
                say!(self, "mov r{d}{}, r6", mask(bits));
                held(self);
            }
            "sgn" => {
                let x = self.src(&mut other);
                say!(self, "sgn r{d}{}, {x}, r6, r7", mask(m));
            }
            // Approximated: for those compared with a bound.
            "sincos" if self.three() && self.pixel => {
                let (x, c) = (self.temp(), self.part());
                say!(self, "frc r6, {x}.{c}");
                say!(self, "sincos r7.xy, r6.x");
                say!(self, "mov r{d}.xy, r7");
                // What it leaves behind is nobody's.
                say!(self, "mov r7, c1");
            }
            "mova" => {
                // Never halfway between two numbers.
                let x = self.temp();
                say!(self, "frc r6, {x}");
                say!(self, "mad r6, r6, c0.z, c0.w");
                say!(self, "mova a0, r6");
                say!(self, "mov r6, c1");
            }
            "texldl" if self.three() => {
                let x = self.temp();
                say!(self, "frc r6, {x}");
                // On no edge of a texel, a face or a level.
                say!(self, "mul r6, r6, c13");
                say!(self, "add r6, r6, c14");
                say!(self, "texldl r{d}{}, r6, s{}", mask(m), self.r.below(3));
            }
            _ => {}
        }
    }

    fn comparison(&mut self) -> String {
        let how = self.r.of(&["gt", "lt", "ge", "le", "eq", "ne"]);
        let (x, c, y, d) = (self.temp(), self.part(), self.temp(), self.part());
        format!("_{how} {x}.{c}, {y}.{d}")
    }

    fn block(&mut self, most: usize) {
        for _ in 0..1 + self.r.below(most) {
            if self.left == 0 {
                return;
            }
            self.left -= 1;
            let flow = self.model > 0x20 || !self.pixel && self.model == 0x20;
            if !flow || self.depth >= 3 || !self.r.once_in(4) {
                self.inst();
                continue;
            }
            let dynamic = self.model > 0x20;
            self.depth += 1;
            match self.r.below(7) {
                0 | 1 if dynamic => {
                    let c = self.comparison();
                    say!(self, "if{c}");
                    self.block(4);
                    if self.r.once_in(2) {
                        say!(self, "else");
                        self.block(4);
                    }
                    say!(self, "endif");
                }
                2 if self.rounds < if dynamic { 40 } else { 2 } => {
                    let n = self.r.below(3);
                    self.rounds *= 4;
                    let aloop = (self.three() || !self.pixel) && self.r.once_in(2) && self.loops == 0;
                    if aloop {
                        self.loops += 1;
                        say!(self, "loop aL, i{n}");
                        self.block(3);
                        self.breaks(dynamic);
                        say!(self, "endloop");
                        self.loops -= 1;
                    } else {
                        say!(self, "rep i{n}");
                        self.block(3);
                        self.breaks(dynamic);
                        say!(self, "endrep");
                    }
                    self.rounds /= 4;
                }
                3 if dynamic => {
                    let c = self.comparison().replace(['.', ','], " ");
                    let words: Vec<&str> = c.split_whitespace().collect();
                    say!(self, "setp{} p0, {}, {}", words[0], words[1], words[3]);
                }
                4 if dynamic => {
                    let c = self.part();
                    let not = self.r.of(&["", "!"]);
                    say!(self, "if {not}p0.{c}");
                    self.block(4);
                    say!(self, "endif");
                }
                5 if self.labels < 3 && self.loops == 0 => {
                    let label = self.labels;
                    self.labels += 1;
                    if self.r.once_in(2) {
                        say!(self, "call l{label}");
                    } else {
                        say!(self, "callnz l{label}, b{}", self.r.below(4));
                    }
                }
                _ => {
                    say!(self, "if b{}", self.r.below(4));
                    self.block(4);
                    say!(self, "endif");
                }
            }
            self.depth -= 1;
        }
    }

    fn breaks(&mut self, dynamic: bool) {
        if dynamic && self.r.once_in(2) {
            let c = self.comparison();
            say!(self, "break{c}");
            self.inst();
        }
    }
}

/// The instructions of a shader that finds four vectors in v0 to v3 and
/// leaves its result in r0, for a model from 2.0 on. `out` is where it goes.
pub fn body(r: &mut Random, pixel: bool, model: u8, out: &str) -> String {
    let mut w = Writer { r, pixel, model, text: String::new(), depth: 0, loops: 0, rounds: 1, left: if pixel && model == 0x20 { 10 } else { 24 }, labels: 0 };
    for n in 0..TEMPS {
        let from = if n < 4 { format!("v{n}") } else { format!("c{n}") };
        say!(w, "mov r{n}, {from}");
    }
    say!(w, "mov r6, c1");
    say!(w, "mov r7, c1");
    if !pixel {
        say!(w, "mova a0, c0.z");
    }
    if model > 0x20 {
        say!(w, "setp_gt p0, r0, r1");
    }
    while w.left > 0 {
        w.block(6);
    }
    say!(w, "add r0, r0, r1");
    say!(w, "mad r0, r2, r3, r0");
    say!(w, "add r0, r0, r4");
    say!(w, "add r0, r0, -r5");
    say!(w, "mov {out}, r0");
    if w.labels > 0 {
        say!(w, "ret");
        // Subroutines call none.
        for n in 0..w.labels {
            say!(w, "label l{n}");
            (w.left, w.depth, w.rounds) = (4, 2, 16);
            let kept = std::mem::replace(&mut w.labels, 9);
            w.block(4);
            w.labels = kept;
            say!(w, "ret");
        }
    }
    w.text
}
