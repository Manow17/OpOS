"""Random HLSL for the judge, to find where our compiler and Windows's differ.

    python random.py <seed> <count> <folder>

It writes <stage>-random-<seed>-<number>.hlsl: mostly compute shaders, some pixel and
vertex shaders. The same seed gives the same shaders. README.md says how to run them.

The programs have no undefined behaviour and only exact numbers. Of every float the size is
known: its value is below 2^whole and a multiple of 2^-part, and what would not fit a
float any more goes through SNAP first; so no order of working it out changes a bit.

Kept out, because fxc gets it wrong (README.md says how): return in a switch, a switch
without default, arrays and matrices written or read with a variable index in a switch,
several elements of a matrix in an array written at once, abs of the least int, constant
buffers copied unchanged into arrays.
"""
import sys

# This file has the name of the module it needs.
sys.path = sys.path[1:]
from pathlib import Path
from random import Random

HEAD = {
    "cs": """RWByteAddressBuffer o : register(u0);
#define PUT(k, v) o.Store4(i * 1024 + (k) * 16, asuint(v));""",
    "ps": """static uint4 sums[4];
#define PUT(k, v) sums[(k) % 4] = sums[(k) % 4] * 31 + asuint(v);""",
}
HEAD["vs"] = HEAD["ps"]
SNAP = "#define SNAP(x) (clamp(floor((x) * 16), -1024, 1024) * 0.0625) // to 64, in sixteenths"
MAIN = {
    "cs": ("[numthreads(8, 1, 1)]\nvoid main(uint i : SV_DispatchThreadID) {", "}"),
    "ps": ("struct Out { uint4 a[4] : SV_Target; };\n\nOut main(Pixel p) {\n    uint i = ((uint)p.at.x + (uint)p.at.y * 3) & 15;",
           "    Out r;\n    r.a = sums;\n    return r;\n}"),
    "vs": ("struct Out { float4 p : SV_Position; nointerpolation uint4 a[4] : A; };\n\nOut main(uint v : SV_VertexID) {\n    uint i = v & 15;",
           "    Out r;\n    r.p = 1;\n    r.a = sums;\n    return r;\n}"),
}
WORDS = {"f": "float", "i": "int", "u": "uint", "b": "bool"}
PLAIN = 6, 4  # the size of every float variable: up to 64, in sixteenths
BITS = 22     # what a float may have, two less than it can


def vec(kind, n):
    return ("v", kind, n)


def word(t):
    """A type as HLSL writes it, without what comes behind the name."""
    if t[0] == "v":
        return WORDS[t[1]] + (str(t[2]) if t[2] > 1 else "")
    if t[0] == "m":
        return f"float{t[1]}x{t[2]}"
    return t[1] if t[0] == "s" else word(t[1])


def declared(t, name):
    if t[0] == "a":
        return f"{word(t)} {name}[{t[2]}]" + (f"[{t[1][2]}]" if t[1][0] == "a" else "")
    return f"{word(t)} {name}"


def arrays(t):
    """Whether there is an array or a matrix in it."""
    return t[0] in "am" or t[0] == "s" and any(arrays(ft) for _, ft in t[2])


class Float:
    """The text of an expression of floats, and how large and how fine it may be."""
    def __init__(self, text, whole, part):
        self.text, self.whole, self.part = text, whole, part


class Maker:
    def __init__(self, seed, number):
        self.r = Random(f"{seed} {number}")
        self.stage = self.r.choice(["cs"] * 6 + ["ps", "vs"])
        self.new = self.r.random() < 0.4  # only model 5.0
        self.structs, self.functions, self.count = [], [], 0
        self.vars, self.loops, self.calls = [], [], 0
        self.here = ["i"]  # the number of the thread, where it is known
        self.switching = False

    # ---- Types and names ----

    def name(self, of="v"):
        self.count += 1
        return f"{of}{self.count}"

    def vector(self):
        return vec(self.r.choice("ffffiiiuub"), self.r.choice([1, 1, 2, 3, 4, 4]))

    def type(self, depth=2):
        k = self.r.random()
        if k < 0.6 or not depth:
            return self.vector()
        if k < 0.72:
            return ("m", self.r.randint(2, 4), self.r.randint(2, 4))
        if k < 0.86 and depth > 1:
            return ("a", self.type(depth - 1) if self.r.random() < 0.7 else self.vector(), self.r.randint(2, 4))
        return self.r.choice(self.structs) if self.structs else self.vector()

    def struct(self):
        fields = [(self.name("m"), self.type(1)) for _ in range(self.r.randint(2, 4))]
        t = ("s", self.name("S"), tuple(fields))
        text = f"struct {t[1]} {{ " + " ".join(declared(ft, fn) + ";" for fn, ft in fields) + " };"
        self.structs.append(t)
        return text

    # ---- Reading and writing places ----

    def index(self, size):
        """A whole number below size, known or not."""
        r = self.r
        names = self.here + self.loops + [n for n, t, _ in self.vars if t == vec("u", 1)]
        if r.random() < 0.4 or not names:
            return str(r.randrange(size))
        name = r.choice(names)
        return f"({name}{r.choice(['', ' + 1', ' >> 1', ' * 3'])}) % {size}"

    def down(self, text, t, write, outer=True):
        """From a variable to a scalar or vector in it."""
        single = False  # of a matrix in an array, one element at a time is written
        while t[0] != "v":
            if t[0] == "a":
                single = write
                # Written with a variable index is only what is itself a variable, not a member.
                free = not self.switching and (not write or outer)
                text, t = f"{text}[{self.index(t[2]) if free else self.r.randrange(t[2])}]", t[1]
            elif t[0] == "s":
                name, t = self.r.choice(t[2])
                text, outer = f"{text}.{name}", False
            else:
                rows, columns = t[1:]
                if self.r.random() < 0.4:
                    parts = self.r.sample([(a, b) for a in range(rows) for b in range(columns)], 1 if single else self.r.randint(1, 4))
                    return text + "." + "".join(f"_m{a}{b}" for a, b in parts), vec("f", len(parts))
                return f"{text}[{self.r.randrange(rows) if write or self.switching else self.index(rows)}]", vec("f", columns)
        return text, t

    def place(self, kind=None):
        """A scalar or vector to write to, and its type; None if there is none."""
        names = [(n, t) for n, t, w in self.vars if w and not (self.switching and arrays(t))]
        for _ in range(12):
            if not names:
                return None
            text, t = self.down(*self.r.choice(names), True)
            if kind and t[1] != kind:
                continue
            if t[2] > 1 and self.r.random() < 0.4 and "._m" not in text:
                k = self.r.randint(1, t[2])
                return text + "." + "".join(self.r.sample("xyzw"[:t[2]], k)), vec(t[1], k)
            return text, t
        return None

    def value(self, kind, n):
        """Something of a variable, a buffer or a number, of this kind with n parts."""
        r = self.r
        for _ in range(6):
            if self.vars and r.random() < 0.85:
                text, t = self.down(*r.choice(self.vars)[:2], False)
                if t[1] != kind or t[2] < n and t[2] != 1 or "._m" in text and t[2] != n:
                    continue
                if t[2] != n or n > 1 and r.random() < 0.3:
                    text += "." + "".join(r.choice("xyzw"[:t[2]]) for _ in range(n))
                return text
        parts = "." + "".join(r.choice("xyzw") for _ in range(n))
        if kind == "f" and r.random() < 0.5:
            return f"SNAP(f[{self.index(16)}]{parts})"
        if kind in "iu" and r.random() < 0.5:
            return ("" if kind == "i" else word(vec("u", n)).join("()")) + f"n[{self.index(16)}]{parts}"
        return self.number(kind, n)

    def number(self, kind, n):
        r = self.r
        one = {"f": lambda: str(r.choice([0.5, 1.5, 0.25, -2.0, 3.0, -0.75, 10.0, 0.0625, 7.0])), "b": lambda: r.choice(["true", "false"]),
               "i": lambda: str(r.choice([0, 1, 2, -1, 7, -13, 100, 255, -65536, 2147483647])),
               "u": lambda: r.choice(["0u", "1u", "5u", "31u", "0xffu", "0xdeadbeefu", "4294967295u"])}[kind]
        if n == 1:
            return one()
        return f"{word(vec(kind, n))}({', '.join(one() for _ in range(n))})"

    # ---- Expressions ----

    def snapped(self, e):
        return e if (e.whole, e.part) == PLAIN else Float(f"SNAP({e.text})", *PLAIN)

    def fits(self, e):
        return e if e.whole + e.part <= BITS else self.snapped(e)

    def float(self, n, depth):
        """An expression of n floats."""
        r = self.r
        if depth <= 0:
            return Float(self.value("f", n), *PLAIN)
        a, k = self.float(n, depth - 1), r.randrange(21)
        if k < 6:
            b = self.float(n if r.random() < 0.8 else 1, depth - 1)
            if k < 4:
                a, b = (x if max(a.whole, b.whole) + max(a.part, b.part) < BITS else self.snapped(x) for x in (a, b))
                return Float(f"({a.text} {'+-'[k & 1]} {b.text})", max(a.whole, b.whole) + 1, max(a.part, b.part))
            a, b = (x if a.whole + a.part + b.whole + b.part <= BITS else self.snapped(x) for x in (a, b))
            return Float(f"({a.text} * {b.text})", a.whole + b.whole, a.part + b.part)
        if k == 6:
            return Float(f"(-{a.text})".replace("--", "-(-") + ")" * a.text.startswith("-"), a.whole, a.part)
        if k == 7:
            f = r.choice(["floor", "ceil", "round", "trunc"])
            return Float(f"{f}({a.text})", a.whole + 1, 0)
        if k == 8:
            f = r.choice(["frac", "saturate", "sign"])
            return Float(f"{f}({a.text})", 1, a.part)
        if k == 9:
            return Float(f"abs({a.text})", a.whole, a.part)
        if k == 10:
            b = self.float(n, depth - 1)
            return Float(f"{r.choice(['min', 'max'])}({a.text}, {b.text})", max(a.whole, b.whole), max(a.part, b.part))
        if k == 11:
            b = self.float(n, depth - 1)
            return Float(f"({self.bool(r.choice([1, n]), depth - 1)} ? {a.text} : {b.text})", max(a.whole, b.whole), max(a.part, b.part))
        if k == 12:
            a = self.fits(Float(a.text, a.whole, a.part + 2))
            return Float(f"({a.text} {r.choice(['/ 2', '/ 4', '* 0.25', '/ 4.0'])})", a.whole, a.part)
        if k == 13:
            a, b, c = self.snapped(a), self.snapped(self.float(n, 0)), self.snapped(self.float(n, 0))
            return Float(f"{r.choice(['mad', 'lerp'])}({a.text}, {b.text}, {c.text})", 14, 8)
        if k == 14 and n == 1:
            m = r.randint(2, 4)
            return Float(f"dot({self.value('f', m)}, {self.value('f', m)})", 14, 8)
        if k == 15:
            kind = r.choice("iub")
            text = self.whole(kind, n, depth - 1) if kind != "b" else self.bool(n, depth - 1)
            bounded = {"i": f"({text} % 32)", "u": f"({text} & 31)", "b": text}[kind]
            return Float(bounded if r.random() < 0.3 and kind != "b" else f"({word(vec('f', n))}){bounded}", 5, 0) if kind != "b" \
                else Float(f"({word(vec('f', n))}){text}", 0, 0)
        if k == 16:
            return Float(f"({a.text} % {r.choice(['2', '4', '0.5'])})", 2, a.part)
        if k == 17 and n > 1:
            cut = r.randint(1, n - 1)
            b, c = self.float(cut, depth - 1), self.float(n - cut, depth - 1)
            return Float(f"float{n}({b.text}, {c.text})", max(b.whole, c.whole), max(b.part, c.part))
        if k == 18:
            product = self.product(n)
            return Float(product, 14, 8) if product else a
        if k == 19:
            call = self.call(vec("f", n))
            return Float(call, *PLAIN) if call else a
        return Float(f"step({a.text}, {self.float(n, depth - 1).text})", 0, 0)

    def product(self, n):
        """mul with a matrix in sight, giving n floats."""
        found = [(name, t) for name, t, _ in self.vars if t[0] == "m" and n in t[1:]]
        if not found:
            return None
        name, t = self.r.choice(found)
        if t[1] == n:
            return f"mul({name}, {self.value('f', t[2])})"
        return f"mul({self.value('f', t[1])}, {name})"

    def whole(self, kind, n, depth):
        """An expression of n ints or uints, that wrap around."""
        r = self.r
        if depth <= 0:
            return self.value(kind, n)
        a, k = self.whole(kind, n, depth - 1), r.randrange(17)
        other = lambda: self.whole(kind, r.choice([n, n, 1]), depth - 1)
        if k < 6:
            return f"({a} {'+-*&|^'[k]} {other()})"
        if k == 6:
            return f"({a} {r.choice(['/', '%'])} (({other()} & {r.choice([1, 7, 1023])}) + 1))"
        if k == 7:
            return f"({a} {r.choice(['/', '%'])} {r.choice([2, 3, 8, 10, 1000])})"
        if k == 8:
            return f"({a} {r.choice(['<<', '>>'])} {r.choice([r.randrange(32), f'({other()} & 31)'])})"
        if k == 9:
            return f"{r.choice('-~+')}{a}" if a[0] not in "-+" else a
        if k == 10:
            return f"{r.choice(['min', 'max'])}({a}, {self.whole(kind, n, depth - 1)})"
        if k == 11:
            return f"({self.bool(r.choice([1, n]), depth - 1)} ? {a} : {self.whole(kind, n, depth - 1)})"
        if k == 12:
            e = self.float(n, depth - 1)
            return f"({word(vec(kind, n))}){'abs' if kind == 'u' else ''}({e.text})"
        if k == 13:
            return f"({word(vec(kind, n))})({self.bool(n, depth - 1)})"
        if k == 14:
            swap = "iu"[kind == "i"]
            return f"({word(vec(kind, n))})({self.whole(swap, n, depth - 1)})"
        if k == 15 and self.new and kind == "u":
            return f"{r.choice(['countbits', 'reversebits', 'firstbithigh', 'firstbitlow'])}({a})"
        return self.call(vec(kind, n)) or (f"abs({a} | 1)" if kind == "i" else a)

    def bool(self, n, depth):
        r = self.r
        k = r.randrange(9)
        if depth <= 0 or k == 0:
            return self.value("b", n)
        if k < 4:
            kind = r.choice("fiu")
            a, b = (self.float(n, depth - 1).text if kind == "f" else self.whole(kind, n, depth - 1) for _ in "ab")
            return f"({a} {r.choice(['<', '>', '<=', '>=', '==', '!='])} {b})"
        if k < 6:
            return f"({self.bool(n, depth - 1)} {r.choice(['&&', '||'])} {self.bool(n, depth - 1)})"
        if k == 6:
            return f"!{self.bool(n, depth - 1)}"
        if k == 7 and n == 1:
            return f"{r.choice(['any', 'all'])}({self.bool(r.randint(2, 4), depth - 1)})"
        return f"({self.bool(n, depth - 1)} {r.choice(['==', '!='])} {self.bool(n, depth - 1)})"

    def expression(self, t, depth=None):
        """An expression that may be assigned to a scalar or vector of this type, sometimes by conversion."""
        depth = self.r.randint(1, 3) if depth is None else depth
        kind, n = t[1:]
        if n > 1 and self.r.random() < 0.08:
            n = 1  # spread
        if kind == "f":
            return self.snapped(self.float(n, depth)).text
        if kind == "b":
            return self.bool(n, depth) if self.r.random() < 0.9 else self.whole("i", n, depth)
        k = self.r.random()
        if k < 0.08:
            return self.bool(n, depth)
        if k < 0.16:
            return ("abs({})" if kind == "u" else "{}").format(self.float(n, depth).text)
        return self.whole(kind if self.r.random() < 0.85 else self.r.choice("iu"), n, depth)

    def initial(self, t):
        """What a variable of this type begins with."""
        if t[0] == "v":
            return self.expression(t)
        same = [n for n, u, _ in self.vars if u == t]
        if same and self.r.random() < 0.3:
            return self.r.choice(same)
        if t[0] == "s" and self.r.random() < 0.2:
            return f"({t[1]}){self.r.choice(['0', '1', '2.5'])}"
        return "{ " + ", ".join(self.leaves(t)) + " }"

    def leaves(self, t):
        """Values for a list: one for each vector in the type."""
        if t[0] == "v":
            return [f"({word(t)})({self.expression(t, 1)})"]
        if t[0] == "m":
            return [f"(float{t[2]})({self.expression(vec('f', t[2]), 1)})" for _ in range(t[1])]
        if t[0] == "a":
            return [x for _ in range(t[2]) for x in self.leaves(t[1])]
        return [x for _, ft in t[2] for x in self.leaves(ft)]

    # ---- Functions ----

    def argument(self, t, how, used):
        """What to hand to a parameter; places only once in a call."""
        if how == "in":
            if t[0] == "v":
                return self.expression(t, 1)
            same = [n for n, u, _ in self.vars if u == t]
            return self.r.choice(same) if same else None
        same = [n for n, u, w in self.vars if u == t and w and n not in used and n[0] != "s"]
        if not same:
            return None
        used.append(self.r.choice(same))
        return used[-1]

    def call(self, t):
        """A call of a function that gives this type."""
        fits = [f for f in self.functions if f[1] == t]
        if not fits or self.switching or self.calls > 6 or len(self.loops) > 1:
            return None
        name, _, params = self.r.choice(fits)
        used, given = [], []
        for how, u in params:
            given.append(self.argument(u, how, used))
            if given[-1] is None:
                return None
        # A variable that comes back may not stand elsewhere in the same call.
        if any(u in g for u in used for g in given if g != u):
            return None
        self.calls += 1
        return f"{name}({', '.join(given)})"

    def function(self):
        r, outer = self.r, self.vars
        t = self.vector() if r.random() < 0.8 or not self.structs else r.choice(self.structs)
        name, params, words = self.name("g"), [], []
        self.vars = [v for v in outer if v[0][0] == "s"]
        for _ in range(r.randint(1, 4)):
            how, u = r.choice(["in", "in", "in", "out", "inout"]), self.type()
            p = self.name("p")
            params.append((how, u))
            words.append(("" if how == "in" and r.random() < 0.8 else how + " ") + declared(u, p))
            self.vars.append((p, u, True))
        body = []
        for (how, u), (p, _, _) in zip(params, self.vars[-len(params):]):
            if how == "out":
                self.fill(body, p, u)
        self.calls, self.here = 0, []
        body += self.block(r.randint(2, 4), 1, t)
        body.append(f"return {self.result(t)};")
        self.vars, self.calls, self.here = outer, 0, ["i"]
        self.functions.append((name, t, params))
        return [f"{word(t)} {name}({', '.join(words)}) {{", *("    " + x for x in body), "}"]

    def fill(self, body, p, u):
        """Gives a parameter that comes out its first value."""
        if u[0] in "vs":
            body.append(f"{p} = {self.number(*u[1:]) if u[0] == 'v' else f'({u[1]})0'};")
        elif u[0] == "m":
            body.append(f"{p} = {self.r.choice(['0', '1.5'])};")
        else:
            for k in range(u[2]):
                self.fill(body, f"{p}[{k}]", u[1])

    def result(self, t):
        if t[0] == "v":
            e = self.expression(t)
            return f"({word(t)})({e})" if t[1] != "f" else e
        same = [n for n, u, _ in self.vars if u == t]
        return self.r.choice(same) if same else f"({t[1]})1"

    # ---- Statements ----

    def block(self, count, depth, returns=None):
        """Statements that see what is outside; what they declare ends with them."""
        kept, lines = len(self.vars), []
        for _ in range(count):
            lines += self.statement(depth, returns)
        if depth < 3:  # the outermost block's variables go on to the end
            return lines
        del self.vars[kept:]
        return lines

    def inner(self, count, depth, returns):
        kept, lines = len(self.vars), self.block(count, depth, returns)
        del self.vars[kept:]
        return ["    " + x for x in lines]

    def assign(self):
        r = self.r
        if r.random() < 0.15:
            whole = [(n, t) for n, t, w in self.vars if w and t[0] != "v"]
            pairs = [(a, b) for a, t in whole for b, u in whole if t == u and a != b and not (self.switching and arrays(t))]
            if pairs:
                return ["{} = {};".format(*r.choice(pairs))]
        found = self.place()
        if not found:
            return []
        text, t = found
        kind, n = t[1:]
        k = r.random()
        if kind == "f":
            if k < 0.35:
                op, by = r.choice("+-*"), self.snapped(self.float(r.choice([n, 1]), 1)).text
                return [f"{text} {op}= {by};", f"{text} = SNAP({text});"]
        elif kind in "iu" and k < 0.4:
            op = r.choice(["+", "-", "*", "&", "|", "^", "<<", ">>", "/", "%"])
            by = self.whole(kind, r.choice([n, 1]), 1)
            by = f"({by} & 31)" if op in ("<<", ">>") else f"(({by} & 255) + 1)" if op in "/%" else by
            return [f"{text} {op}= {by};"]
        elif kind in "iu" and k < 0.5:
            return [r.choice([f"{text}++;", f"--{text};"])]
        return [f"{text} = {self.expression(t)};"]

    def statement(self, depth, returns):
        r = self.r
        k = r.randrange(20)
        if k < 5:
            t, name = self.type(), self.name()
            line = f"{declared(t, name)} = {self.initial(t)};"
            self.vars.append((name, t, True))
            return [line]
        if k < 12 or depth >= 4:
            return self.assign()
        if k < 15:
            lines = [f"if ({self.bool(1, 2)}) {{", *self.inner(r.randint(1, 3), depth + 1, returns)]
            if returns and r.random() < 0.3:
                lines.append(f"    return {self.result(returns)};")
            if r.random() < 0.5:
                lines += ["} else {", *self.inner(r.randint(1, 2), depth + 1, returns)]
            if any("switch (" in x for x in lines):
                # Were the condition constant, fxc would take a wrong case.
                lines[0] = f"if (({lines[0][4:-3]}) != (n[2].y == 5)) {{"
            return lines + ["}"]
        if k < 17 and len(self.loops) < 2:
            return self.loop(depth, returns)
        if k == 17:
            return self.switch(depth)
        if k == 18:
            return ["{", *self.inner(2, depth + 1, returns), "}"]
        void = [f for f in self.functions]
        if void:
            f = r.choice(void)
            call = self.call(f[1])
            if call and f[1][0] == "s":
                name = self.name()
                self.vars.append((name, f[1], True))
                return [f"{f[1][1]} {name} = {call};"]
            return [f"{call};"] if call else []
        return self.assign()

    def loop(self, depth, returns):
        r, k = self.r, self.name("k")
        fixed = r.random() < 0.6
        times = str(r.randint(1, 5)) if fixed else f"(uint)({self.value('i', 1)} & 3) + 1"
        self.loops.append(k)
        body = self.inner(r.randint(1, 3), depth + 1, returns)
        if r.random() < 0.4:
            body.insert(r.randint(0, len(body)) if all(x[:5].strip() and x[4] != " " and x[4] != "}" for x in body) else 0,
                        f"    if ({self.bool(1, 1)}) {r.choice(['break', 'continue'])};")
        self.loops.pop()
        how = r.choice(["", "[loop] ", "[unroll] " if fixed else ""])
        if r.random() < 0.7:
            return [f"{how}for (uint {k} = 0; {k} < {times}; {k}++) {{", *body, "}"]
        # The step comes first, so that continue does not skip it.
        end = self.name("k")
        return [f"uint {k} = 0, {end} = {times};", f"{how}while ({k} < {end}) {{", f"    {k}++;", *body, "}"]

    def switch(self, depth):
        r = self.r
        cases = r.sample(range(4), r.randint(1, 3)) + ["default"] * (r.random() < 0.7)
        r.shuffle(cases)
        around, self.switching = self.switching, True
        lines = [f"switch ({self.whole(r.choice('iu'), 1, 1)} & 3) {{"]
        for c, after in zip(cases, cases[1:] + ["default"]):
            lines.append("default:" if c == "default" else f"case {c}:")
            if r.random() < 0.2 and "default" not in (c, after):
                continue  # shares what the next one does
            lines += [*self.inner(r.randint(1, 2), depth + 2, None), "    break;"]
        self.switching = around
        # Without it fxc takes a case that is alone for the only way.
        return lines + ["default:", "    break;"] * ("default" not in cases) + ["}"]

    # ---- The whole ----

    def put(self, name, t):
        """Lines that write all of a variable; a 0 without its sign."""
        if t[0] == "a":
            return [x for k in range(t[2]) for x in self.put(f"{name}[{k}]", t[1])]
        if t[0] == "s":
            return [x for fn, ft in t[2] for x in self.put(f"{name}.{fn}", ft)]
        if t[0] == "m":
            return [x for k in range(t[1]) for x in self.put(f"{name}[{k}]", vec("f", t[2]))]
        spread = {1: "xxxx", 2: "xyxy", 3: "xyzz", 4: "xyzw"}[t[2]]
        return [f"{name}.{spread} + 1024" if t[1] == "f" else f"(uint4){name}.{spread}" if t[1] == "b" else f"{name}.{spread}"]

    def shader(self):
        r = self.r
        lines = [f"// stage {self.stage}", f"// models {'5_0' if self.new or self.stage != 'cs' and r.random() < 0.5 else '4_0 5_0'}", "// Made by random.py.",
                 '#include "world.hlsl"', "", HEAD[self.stage], SNAP, ""]
        lines += [self.struct() for _ in range(r.randint(0, 2))]
        for _ in range(r.randint(0, 3)):
            t, name = self.type(), self.name("s")
            lines.append(f"static {declared(t, name)};")
            self.vars.append((name, t, True))
        for _ in range(r.randint(0, 1)):
            n, name = r.randint(3, 8), self.name("w")
            lines.append(f"static const float {name}[{n}] = {{ {', '.join(self.number('f', 1) for _ in range(n))} }};")
            self.vars.append((name, ("a", vec("f", 1), n), False))
        for _ in range(r.randint(0, 3)):
            lines += ["", *self.function()]
        begin, end = MAIN[self.stage]
        body = []
        for name, t, w in self.vars:
            if w:
                self.fill(body, name, t)
        body += self.block(r.randint(5, 12), 1)
        puts = ["i"] + [x for name, t, w in self.vars if w for x in self.put(name, t)]
        body += [f"PUT({k}, {x})" for k, x in enumerate(puts[:63])]
        return "\n".join(lines + ["", begin] + ["    " + x for x in body] + [end]) + "\n"


def main():
    seed, count, folder = sys.argv[1], int(sys.argv[2]), Path(sys.argv[3])
    folder.mkdir(parents=True, exist_ok=True)
    for number in range(count):
        maker = Maker(seed, number)
        (folder / f"{maker.stage}-random-{seed}-{number}.hlsl").write_text(maker.shader(), newline="\n")


if __name__ == "__main__":
    main()
