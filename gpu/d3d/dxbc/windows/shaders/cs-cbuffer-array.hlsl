// stage cs
// models 5_1
// Arrays of constant buffers; the same without them for whoever runs this as 5_0.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

#if __SHADER_TARGET_MINOR >= 1
struct Four { int4 v[4]; };
ConstantBuffer<Four> all[3] : register(b0);
int4 get(uint which, uint k) { return all[which].v[k]; }
int4 any_of(uint which, uint k) { return all[NonUniformResourceIndex(which)].v[k]; }
#else
int4 get(uint which, uint k) { return which == 0 ? asint(f[k]) : which == 1 ? n[k] : asint(g[k]); }
int4 any_of(uint which, uint k) { return get(which, k); }
#endif
[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    PUT(get(i % 3, i & 3))
    PUT(get(i % 3, 2))
    PUT(get(1, i >> 2))
    PUT(get(2, 3))
    PUT(any_of((i + 1) % 3, 1).wzyx)
}
