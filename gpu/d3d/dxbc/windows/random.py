"""Random shaders whose results are exact, whatever a compiler makes of them.

    random.py <seed> <count> <out folder>

writes `count` compute shaders, cs-random-<seed>.hlsl and on with the seeds that follow,
and for every fourth of them a pixel shader with derivatives, ps-random-<seed>.hlsl.

How they stay exact: every float expression carries its size in bits, `whole` and `part`:
it is a multiple of 2^-part and no larger than 2^whole. As long as both together fit a
float, no sum and no product is ever rounded, so the compiler may rearrange at will. What
would not fit is snapped first. Integers wrap around and never lose anything. Nothing
divides by zero, makes an infinity or a NaN, or shows the sign of a zero.
"""
import os
import sys

# This file has the name of a module of the standard library: that one is wanted.
sys.path = [p for p in sys.path if os.path.abspath(p or ".") != os.path.dirname(os.path.abspath(__file__))]
from random import Random  # noqa: E402

FLOAT_BITS, DOUBLE_BITS = 22, 48
VARIABLE = (6, 4)  # what SNAP leaves, and every float variable holds
NAMES = {"f": "float", "i": "int", "u": "uint", "b": "bool", "d": "double"}

HEAD = """\
// stage {stage}
// models {models}
// Made by random.py from the seed {seed}.
#include "world.hlsl"
#define SNAP(x) (clamp(floor((x) * 16), -1024, 1024) * 0.0625)
{tables}"""


def named(kind, n):
    return NAMES[kind] + (str(n) if n > 1 else "")


class Var:
    def __init__(self, name, kind, n, bits=None, fixed=False):
        self.name, self.kind, self.n, self.bits, self.fixed = name, kind, n, bits, fixed


class Array(Var):
    def __init__(self, name, kind, n, length, fixed=False):
        super().__init__(name, kind, n, VARIABLE, fixed)
        self.length = length


class Maker:
    def __init__(self, seed, stage):
        self.r = Random(f"{stage} {seed}")
        self.stage, self.seed = stage, seed
        self.five = self.chance(0.6)  # may use what only model 5 has
        self.doubles = self.five and stage == "cs" and self.chance(0.35)
        self.names = 0
        self.vars, self.arrays, self.tables, self.functions = [], [], [], []
        self.lines, self.indent = [], 1
        self.loops = 0          # how many loops around this place
        self.can_leave = None   # "loop" or "switch": what a break would end
        self.returns = None     # the kind of what the function returns; "main" in main
        self.derivatives = False
        self.outputs = 0

    # Small helpers.
    def chance(self, p):
        return self.r.random() < p

    def pick(self, *options):
        return self.r.choice(options)

    def name(self, letter):
        self.names += 1
        return f"{letter}{self.names}"

    def line(self, text):
        self.lines.append("    " * self.indent + text)

    def swizzle(self, have, want):
        return "".join(self.r.choice("xyzw"[:have]) for _ in range(want))

    # Expressions: each gives its text; the floats and doubles also their size.
    def leaf(self, kind, n):
        """A variable or a constant."""
        have = [v for v in self.vars if v.kind == kind and (v.n > 1 or n == 1)]
        if have and self.chance(0.88):
            v = self.r.choice(have)
            text = v.name if v.n == n and self.chance(0.6) else v.name + (f".{self.swizzle(v.n, n)}" if v.n > 1 else "")
            return text, v.bits
        if kind == "f":
            values = [self.r.randint(-32, 32) / 4 for _ in range(n)]
            return self.vector(kind, n, [repr(v) for v in values]), (3, 2)
        if kind == "d":
            return f"{self.r.randint(-64, 64) / 8}L", (3, 3)
        if kind == "b":
            return self.vector(kind, n, [self.pick("true", "false") for _ in range(n)]), None
        some = [0, 1, 2, 3, 5, 7, 15, 31, 100, 255, 0xffff, 0x7fffffff, self.r.getrandbits(31), self.r.getrandbits(8)]
        if kind == "u":
            some += [0xffffffff, 0x80000000, self.r.getrandbits(32)]
            return self.vector(kind, n, [f"{self.r.choice(some)}u" for _ in range(n)]), None
        return self.vector(kind, n, [str(self.r.choice(some) * self.pick(1, 1, -1)) for _ in range(n)]), None

    def vector(self, kind, n, parts):
        return parts[0] if n == 1 and kind != "f" else f"{named(kind, n)}({', '.join(parts)})"

    def index(self, length, depth):
        """A number below `length`."""
        e = self.expr("u", 1, depth)[0]
        return f"({e}) & {length - 1}" if length & (length - 1) == 0 else f"({e}) % {length}"

    def read(self, kind, n, depth):
        """Something from a buffer, a table or an array; None if there is nothing of this kind."""
        options = [a for a in self.arrays if a.kind == kind and (a.n > 1 or n == 1)]
        if kind == "f":
            options += ["f", "f", "g", "tb"]
        elif kind == "i":
            options += ["n", "n", "ti"]
        elif kind == "u":
            options += ["tbu", "tu"] + (["tr"] if self.five else [])
        if not options:
            return None
        o = self.r.choice(options)
        if isinstance(o, Array):
            text = f"{o.name}[{self.index(o.length, depth)}]"
            return text + (f".{self.swizzle(o.n, n)}" if o.n > 1 else ""), o.bits if kind == "f" else None
        if o == "tr":
            return f"tr.Load{n if n > 1 else ''}(({self.expr('u', 1, depth)[0]}) & 1020)", None
        if o in ("tu", "ti"):
            k = self.name("q")
            self.line(f"uint {k} = {self.index(64, depth)};")
            return f"{o}[uint2({k} & 7, {k} >> 3)].{self.swizzle(4, n)}", None
        length, bits = {"f": (16, (3, 2)), "g": (4, (5, 2)), "tb": (64, (3, 2)), "n": (16, None), "tbu": (32, None)}[o]
        return f"{o}[{self.index(length, depth)}].{self.swizzle(4, n)}", bits

    def expr(self, kind, n, depth):
        if depth <= 0:
            return self.leaf(kind, n)
        if self.chance(0.2):
            got = self.read(kind, n, depth - 2)
            if got:
                return got
        if self.chance(0.12):
            c, (a, x), (b, y) = self.expr("b", self.pick(1, n), depth - 1)[0], self.expr(kind, n, depth - 1), self.expr(kind, n, depth - 1)
            if kind == "d":
                a, b = f"(double)({a})", f"(double)({b})"
            return f"(({c}) ? {a} : {b})", x and y and (max(x[0], y[0]), max(x[1], y[1]))
        if self.chance(0.08) and n > 1:
            parts = [self.expr(kind, 1, depth - 2) for _ in range(n)]
            bits = parts[0][1] and tuple(max(p[1][k] for p in parts) for k in (0, 1))
            return f"{named(kind, n)}({', '.join(p[0] for p in parts)})", bits
        calls = [g for g in self.functions if g.kind == kind and g.n == n]
        if calls and self.chance(0.2):
            g = self.r.choice(calls)
            given = [self.fit(k, m, depth - 2) for k, m in g.takes]
            return f"{g.name}({', '.join(given)})", g.bits
        return getattr(self, {"f": "float_", "d": "double_", "b": "bool_"}.get(kind, "whole_"))(*((kind, n, depth) if kind in "iu" else (n, depth)))

    def fit(self, kind, n, depth):
        """An expression that a variable of this kind can hold."""
        text, bits = self.expr(kind, n, depth)
        if kind == "f" and (bits[0] > VARIABLE[0] or bits[1] > VARIABLE[1]):
            return f"SNAP({text})"
        if kind == "d" and (bits[0] > 16 or bits[1] > 16):
            return f"(double)({self.fit('f', 1, depth - 1)})"
        return text

    def pair(self, n, depth, kind="f"):
        limit = FLOAT_BITS if kind == "f" else DOUBLE_BITS
        got = [self.expr(kind, n, depth - 1) for _ in range(3)]
        for k, (text, bits) in enumerate(got):
            if sum(bits) > limit // 2 - 1:
                got[k] = (f"SNAP({text})" if kind == "f" else f"(double)({self.fit('f', 1, depth - 2)})", VARIABLE)
        return got

    def float_(self, n, depth):
        (a, x), (b, y), (c, z) = self.pair(n, depth)
        larger = (max(x[0], y[0]), max(x[1], y[1]))
        what = self.r.randrange(16)
        if what < 3:
            return f"({a} {self.pick('+', '-')} {b})", (larger[0] + 1, larger[1])
        if what < 5:
            return f"({a} * {b})", (x[0] + y[0], x[1] + y[1])
        if what == 5:
            # The product is snapped so that the sum fits whatever c is, fused or not.
            return f"(SNAP({a} * {b}) + {c})", (max(6, z[0]) + 1, max(4, z[1]))
        if what == 6:
            product = (x[0] + y[0], x[1] + y[1])
            total = (max(product[0], z[0]) + 1, max(product[1], z[1]))
            if sum(total) <= FLOAT_BITS:
                return f"({a} * {b} {self.pick('+', '-')} {c})", total
            return f"max({a}, {b})", larger
        if what == 7:
            return f"{self.pick('min', 'max')}({a}, {b})", larger
        if what == 8:
            return f"{self.pick('floor', 'ceil', 'round', 'trunc')}({a})", (x[0], 0)
        if what == 9:
            return f"frac({a})", (0, x[1])
        if what == 10:
            return f"saturate({a})", (0, x[1])
        if what == 11:
            return (f"abs({a})", x) if self.chance(0.6) else (f"-({a})", x)
        if what == 12:
            m = self.pick(2, 3, 4)
            (a, x), (b, y), _ = self.pair(m, depth)
            total = (x[0] + y[0] + 2, x[1] + y[1])
            if sum(total) <= FLOAT_BITS:
                return f"{named('f', n)}(dot({a}, {b}){'.' + 'x' * n if n > 1 else ''})", total
            return f"{named('f', n)}({a}.{self.swizzle(m, n)})", x
        if what == 13:
            return self.pick(f"{named('f', n)}(sign({a}))", f"step({a}, {b})"), (0, 0)
        if what == 14 and self.derivatives:
            few = sum(x) <= FLOAT_BITS - 2
            text = a if few else f"SNAP({a})"
            x = x if few else VARIABLE
            kinds = ["ddx", "ddy"] + (["ddx_coarse", "ddy_coarse", "ddx_fine", "ddy_fine"] if self.five else [])
            return f"{self.r.choice(kinds)}({text})", (x[0] + 1, x[1])
        kind = self.pick("i", "u")
        e = self.expr(kind, n, depth - 1)[0]
        if kind == "i" and self.chance(0.5):
            return f"{named('f', n)}(clamp({e}, -100, 100))", (7, 0)
        return f"{named('f', n)}(({e}) & 63)", (6, 0)

    def double_(self, n, depth):
        if self.chance(0.3):
            text, bits = self.expr("f", 1, depth - 1)
            return f"(double)({text})", bits
        if self.chance(0.15):
            # Signed ones are never zero nor below: WARP gives four threads the sign of the first.
            u = f"(({self.expr('u', 1, depth - 1)[0]}) & 0xffff)"
            return self.pick(f"(double)({u})", f"(double)(int)({u} | 1)"), (16, 0)
        (a, x), (b, y), (c, z) = self.pair(1, depth, "d")
        larger = (max(x[0], y[0]), max(x[1], y[1]))
        what = self.r.randrange(6)
        if what < 2:
            return f"({a} {self.pick('+', '-')} {b})", (larger[0] + 1, larger[1])
        if what == 2:
            return f"({a} * {b})", (x[0] + y[0], x[1] + y[1])
        if what == 3:
            total = (max(x[0] + y[0], z[0]) + 1, max(x[1] + y[1], z[1]))
            if sum(total) <= DOUBLE_BITS:
                return f"fma({a}, {b}, {c})", total
        if what == 4:
            return f"abs((double)({a}))", x
        return f"{self.pick('min', 'max')}({a}, {b})", larger

    def whole_(self, kind, n, depth):
        a, b, c = (self.expr(kind, n, depth - 1)[0] for _ in range(3))
        what = self.r.randrange(17)
        if what < 5:
            return f"({a} {self.pick('+', '-', '*', '&', '|', '^')} {b})", None
        if what == 5:
            return f"({a} * {b} + {c})", None
        if what == 6:
            return f"(({a}) {self.pick('<<', '>>')} {self.r.randint(1, 31)})", None
        if what == 7:
            return f"(({a}) {self.pick('<<', '>>')} (({b}) & 31))", None
        if what == 8:
            return f"{self.pick('min', 'max')}({a}, {b})", None
        if what == 9:
            return f"{self.pick('~', '-') if kind == 'i' else '~'}({a})", None
        if what == 10 and kind == "u":
            return f"(({a}) {self.pick('/', '%')} (({b}) | {self.pick(1, 2, 64, 0x1000)}u))", None
        if what == 10:
            return self.pick(f"abs({a})", f"(({a}) / {self.pick(3, 7, 16, 1000)})", f"(({a}) % {self.pick(3, 8, 10, 999)})"), None
        if what == 11 and self.five:
            u = self.expr("u", n, depth - 1)[0]
            one = self.pick("countbits", "reversebits", "firstbitlow", "firstbithigh")
            return f"{named(kind, n)}({one}({u}))", None
        if what == 12:
            by, width = self.r.randint(0, 24), self.r.randint(1, 8)
            return f"((({a}) >> {by}) & {(1 << width) - 1})", None
        if what == 13:
            by, width = self.r.randint(0, 24), self.r.randint(1, 8)
            mask = ((1 << width) - 1) << by
            return f"((({a}) & ~{mask}) | ((({b}) << {by}) & {mask}))", None
        if what == 14:
            text, bits = self.expr("f", n, depth - 1)
            if kind == "u":
                text = f"abs({text})"
            scale = f" * {1 << min(bits[1], 4)}" if self.chance(0.5) and sum(bits) < FLOAT_BITS else ""
            return f"{named(kind, n)}({text}{scale})", None
        if what == 15:
            return f"{named(kind, n)}({self.expr('b', n, depth - 1)[0]})", None
        other = "u" if kind == "i" else "i"
        return f"{named(kind, n)}({self.expr(other, n, depth - 1)[0]})", None

    def bool_(self, n, depth):
        what = self.r.randrange(8)
        if what == 0:
            m = self.pick(2, 3, 4)
            return f"{named('b', n)}({self.pick('any', 'all')}({self.expr('b', m, depth - 1)[0]}){'.' + 'x' * n if n > 1 else ''})", None
        if what == 1:
            a, b = (self.expr("b", n, depth - 1)[0] for _ in range(2))
            return f"(({a}) {self.pick('&&', '||')} ({b}))", None
        if what == 2:
            return f"!({self.expr('b', n, depth - 1)[0]})", None
        kind = self.r.choice("fiu" + ("d" if self.doubles and n == 1 else ""))
        a, b = (self.expr(kind, n, depth - 1)[0] for _ in range(2))
        return f"(({a}) {self.pick('<', '<=', '>', '>=', '==', '!=')} ({b}))", None

    def condition(self):
        """What to branch by. The buffer keeps the compiler from knowing it: a [branch] that it can
        decide makes it stumble over the attributes inside."""
        return f"({self.expr('b', 1, 2)[0]}) != (n[{self.r.randrange(16)}].{self.pick(*'xyzw')} > {self.r.randint(-50, 500)})"

    # Statements.
    def kind(self):
        return self.r.choice("fffiiuuub" + ("dd" if self.doubles else ""))

    def declare(self, kind=None):
        kind = kind or self.kind()
        n = 1 if kind == "d" else self.r.randint(1, 4)
        text = self.fit(kind, n, 3)
        name = self.name("v")
        self.line(f"{named(kind, n)} {name} = {text};")
        self.vars.append(Var(name, kind, n, {"f": VARIABLE, "d": (16, 16)}.get(kind)))

    def declare_array(self):
        kind, n, length = self.r.choice("ffiu"), self.r.randint(1, 4), self.pick(2, 4, 4, 5, 8)
        name, k = self.name("a"), self.name("k")
        self.line(f"{named(kind, n)} {name}[{length}];")
        self.vars.append(Var(k, "u", 1, fixed=True))
        self.line(f"[loop] for (uint {k} = 0; {k} < {length}; {k}++) {{")
        self.indent += 1
        text = self.fit(kind, n, 2)
        self.line(f"{name}[{k}] = {text};")
        self.indent -= 1
        self.line("}")
        self.vars.pop()
        self.arrays.append(Array(name, kind, n, length))

    def assign(self):
        where = [v for v in self.vars + self.arrays * 2 if not v.fixed]
        if not where:
            return self.declare()
        v = self.r.choice(where)
        target, n = v.name, v.n
        if isinstance(v, Array):
            target += f"[{self.index(v.length, 1)}]"
        if v.n > 1 and self.chance(0.5):
            some = sorted(self.r.sample(range(v.n), self.r.randint(1, v.n)))
            target += "." + "".join("xyzw"[k] for k in some)
            n = len(some)
        if v.kind in "iu" and self.chance(0.4):
            self.line(f"{target} {self.pick('+=', '-=', '*=', '^=', '|=', '&=')} {self.expr(v.kind, n, 2)[0]};")
        elif v.kind == "f" and self.chance(0.4):
            text, bits = self.expr("f", n, 1)
            if sum(bits) < FLOAT_BITS - 2:
                self.line(f"{target} = SNAP({target} {self.pick('+', '-')} {text});")
        else:
            self.line(f"{target} = {self.fit(v.kind, n, 3)};")

    def block(self, count, depth):
        """Statements in braces, whose names end with them."""
        here = len(self.vars), len(self.arrays)
        self.indent += 1
        for _ in range(count):
            self.statement(depth - 1)
        self.indent -= 1
        del self.vars[here[0]:], self.arrays[here[1]:]

    def branch(self, depth):
        c = self.condition()
        self.line(f"{self.pick('[branch] ', '[branch] ', '')}if ({c}) {{")
        self.block(self.r.randint(1, 3), depth)
        if self.chance(0.5):
            self.line("} else {")
            self.block(self.r.randint(1, 3), depth)
        self.line("}")

    def loop(self, depth):
        k, count = self.name("k"), self.r.randint(3, 8)
        saved, self.can_leave = self.can_leave, "loop"
        self.loops += 1
        self.vars.append(Var(k, "u", 1, fixed=True))
        if self.chance(0.7):
            self.line(f"[loop] for (uint {k} = 0; {k} < {count}; {k}{self.pick('++', '++', ' += 2')}) {{")
            self.block(self.r.randint(1, 4), depth)
        else:  # counted first, so that a continue skips nothing
            self.line(f"uint {k} = 0;")
            self.line(f"[loop] while ({k} < {count}) {{")
            self.line(f"    {k}++;")
            self.block(self.r.randint(1, 4), depth)
        self.line("}")
        self.vars.pop()
        self.loops -= 1
        self.can_leave = saved

    def leave(self):
        """A way out of here."""
        ways = []
        if self.can_leave:
            ways += ["break"]
        if self.can_leave == "loop":
            ways += ["break", "continue", "continue"]
        if self.returns and self.stage == "cs" or self.returns not in (None, "main"):
            ways += ["return"]
        if self.stage == "ps" and self.returns == "main" and not self.loops:
            ways += ["discard"]
        if not ways:
            return self.assign()
        way = self.r.choice(ways)
        if way == "return" and self.returns != "main":
            way += " " + self.fit(*self.returns, 2)
        c = self.condition()
        own = "i" if self.returns == "main" else f"(uint)n[{self.r.randrange(16)}].w"
        rare = f"({c}) && ({self.expr('u', 1, 1)[0]} + {own}) % 5 == 1" if way[0] in "rd" else c
        self.line(f"{self.pick('', '[branch] ', '[flatten] ') if way != 'break' or self.can_leave == 'loop' else ''}if ({rare}) {way};")

    def switch(self, depth):
        saved, self.can_leave = self.can_leave, "switch"
        count = self.r.randint(2, 5)
        labels = self.r.sample(range(8), count)
        default = self.r.randint(0, count)
        self.line(f"{self.pick('[forcecase] ', '[forcecase] ', '')}switch ((({self.expr('u', 1, 2)[0]}) ^ n[{self.r.randrange(16)}].x) & 7) {{")
        self.indent += 1
        for k, label in enumerate(labels):
            text = f"case {label}: " + ("default: " if k == default else "")
            if k + 1 < count and self.chance(0.2):
                self.line(text)
                continue
            self.line(text + "{")
            self.block(self.r.randint(1, 2), depth)
            self.line("    break;")
            self.line("}")
        self.indent -= 1
        self.line("}")
        self.can_leave = saved

    def statement(self, depth):
        what = self.r.random()
        deep = depth <= 0
        outside, self.derivatives = self.derivatives, self.derivatives and self.indent == 1
        if what < 0.25:
            self.declare()
        elif what < 0.6 or deep and what < 0.85:
            self.assign()
        elif deep:
            self.leave()
        elif what < 0.72:
            self.branch(depth)
        elif what < 0.82 and self.loops < 2:
            self.loop(depth)
        elif what < 0.9:
            self.switch(depth)
        elif what < 0.95 and len(self.arrays) < 3:
            self.declare_array()
        else:
            self.leave()
        self.derivatives = outside

    # The parts of a file.
    def table(self):
        kind, n, length = self.r.choice("fiu"), self.r.randint(1, 4), self.pick(3, 4, 5, 8)
        name = self.name("t_")
        rows = []
        for _ in range(length):
            row = [str(self.r.randint(-32, 32) / 4) if kind == "f" else str(self.r.getrandbits(self.pick(4, 8, 31))) for _ in range(n)]
            rows.append("{ " + ", ".join(row) + " }" if n > 1 else row[0])
        self.tables.append(Array(name, kind, n, length, fixed=True))
        return f"static const {named(kind, n)} {name}[{length}] = {{ {', '.join(rows)} }};\n"

    def function(self):
        g = Var(self.name("g_"), self.r.choice("fiub"), self.r.randint(1, 4), VARIABLE)
        g.takes = [(self.r.choice("fiu"), self.r.randint(1, 4)) for _ in range(self.r.randint(1, 3))]
        g.bits = VARIABLE if g.kind == "f" else None
        names = [self.name("p") for _ in g.takes]
        self.vars = [Var(name, k, m, VARIABLE if k == "f" else None) for name, (k, m) in zip(names, g.takes)]
        self.arrays, self.lines, self.returns = list(self.tables), [], (g.kind, g.n)
        for _ in range(self.r.randint(1, 3)):
            self.statement(1)
        self.line(f"return {self.fit(g.kind, g.n, 3)};")
        self.functions.append(g)
        takes = ", ".join(f"{named(k, m)} {name}" for name, (k, m) in zip(names, g.takes))
        return "\n".join([f"{named(g.kind, g.n)} {g.name}({takes}) {{"] + self.lines + ["}", ""])

    def result(self):
        """Four words that show something of what has come out so far."""
        if self.doubles and self.chance(0.3):
            d = self.name("d")
            self.line(f"double {d} = {self.fit('d', 1, 2)};")
            return f"uint4(int({d}), uint(abs({d}) * 32768.0L), {d} > 1.5L, {d} < 0.0L)"
        if self.chance(0.6):
            return f"uint4({', '.join(self.word() for _ in range(4))})"
        kind = self.r.choice("ffiuub")
        text, bits = self.expr(kind, 4, 2)
        if kind == "f":
            text = f"int4(({text}) * {1 << bits[1]})" if sum(bits) <= FLOAT_BITS else f"int4({text})"
        return f"(uint4)({text}) + uint4({self.word()}, i, 0, 1)"

    def word(self):
        """One word of a variable or an array."""
        v = self.r.choice([v for v in self.vars + self.arrays if v.kind != "d"])
        text = v.name + (f"[{self.index(v.length, 1)}]" if isinstance(v, Array) else "") + (f".{self.swizzle(v.n, 1)}" if v.n > 1 else "")
        return f"(uint)int({text} * 16)" if v.kind == "f" else f"(uint)({text})"

    def make(self):
        tables = "".join(self.table() for _ in range(self.r.randint(0, 2)))
        functions = "".join(self.function() for _ in range(self.r.randint(0, 2)))
        self.arrays, self.lines, self.returns, self.can_leave = list(self.tables), [], "main", None
        self.derivatives = self.stage == "ps"
        models = "5_0 5_1" if self.five else "4_1 5_0 5_1" if self.stage == "ps" and self.chance(0.5) else "4_0 4_1 5_0 5_1"
        self.vars = [Var("i", "u", 1, fixed=True)]
        if self.stage == "ps":
            self.vars.append(Var("at", "u", 2, fixed=True))
        for kind in "fiu":
            self.declare(kind)
        results = self.r.randint(1, 4)
        for k in range(results):
            for _ in range(self.r.randint(2, 4)):
                self.statement(3)
            shown = self.result()
            if self.stage == "cs":
                self.line(f"o.Store4(i * 64 + {16 * k}, {shown});")
            else:
                self.line(f"r.o{k} = {shown};")
        out = HEAD.format(stage=self.stage, models=models, seed=self.seed, tables=tables)
        if self.stage == "cs":
            out += "RWByteAddressBuffer o : register(u0);\n\n" + functions
            out += "[numthreads(8, 1, 1)]\nvoid main(uint i : SV_DispatchThreadID) {\n"
        else:
            out += "struct Out { " + " ".join(f"uint4 o{k} : SV_Target{k};" for k in range(results)) + " };\n\n" + functions
            out += "Out main(Pixel p) {\n    uint2 at = p.at.xy;\n    uint i = at.x + at.y * 8;\n    Out r;\n"
            self.line("return r;")
        return out + "\n".join(self.lines) + "\n}\n"


def main():
    seed, count, folder = int(sys.argv[1]), int(sys.argv[2]), sys.argv[3]
    os.makedirs(folder, exist_ok=True)
    for s in range(seed, seed + count):
        for stage in ("cs", "ps") if s % 4 == 0 else ("cs",):
            with open(os.path.join(folder, f"{stage}-random-{s}.hlsl"), "w", newline="\n") as f:
                f.write(Maker(s, stage).make())


if __name__ == "__main__":
    main()
