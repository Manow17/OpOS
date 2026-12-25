// stage cs
// models 4_0 4_1 5_0 5_1
// Macros that make functions, structs and loops.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

#define FN(name, type, body) type name(type x) { return body; }
#define EACH(v, n_) for (uint v = 0; v < n_; v++)
#define FIELD(t, name) t name; t get_##name() { return name; }
#define SWAP(t, a, b) { t t_ = a; a = b; b = t_; }
FN(sq, float, x * x) FN(neg, int4, -x) FN(half_, float2, x * 0.5)
struct S { FIELD(float, a) FIELD(int2, b) };

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT(sq(f[i].x)) PUT(neg(n[i])) PUT(half_(f[i].xy).xyxy) S s = { f[i].x, n[i].xy }; PUT(float4(s.get_a(), s.get_b() & 7, 0)) uint t = 0; EACH(j, 3) EACH(k, j + 1) t += j * k; PUT(t) float p = f[i].x, q = f[i].y; if (i & 1) SWAP(float, p, q) PUT(float4(p, q, 0, 0)) }
