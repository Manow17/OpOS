// stage cs
// models 4_0 4_1 5_0 5_1
// Methods with overloads, with defaults, with names that hide.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

struct C {
    int v; int get() { return v; } int get(int by) { return v * by; } int get(float2 by) { return by.x + v; }
    void set(int v_, int w = 3) { v = v_ + w; } int outer(int v) { return v; } int same(C other) { return v == other.v; }
    static int twice(int x) { return x * 2; }
};
struct Stack { int a[8]; int top; void push(int x) { a[top++] = x; } int pop() { return a[--top]; } bool empty() { return top == 0; } };

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; C c; c.v = i; PUT(int4(c.get(), c.get(3), c.get(f[i].xy), c.outer(9)))
    c.set(5); PUT(int4(c.v, c.get(), c.get(2), 0)) C d = c; d.set(1, 1); PUT(int4(d.v, c.same(d), d.same(d), C::twice(i)))
    Stack s = (Stack)0; for (uint k = 0; k < (i & 7) + 1; k++) s.push(n[i].x + k); int sum = 0; [loop] while (!s.empty()) sum = sum * 3 + s.pop();
    PUT(int4(sum, s.top, s.empty(), s.a[0]))
}
