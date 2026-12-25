// stage cs
// models 4_0 4_1 5_0 5_1
// Names of functions, variables, members and parameters that are the same.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

float depth(float x) { return x + 1; }
struct T { float depth; float get(float x) { return depth + x; } };
float use(float use_) { float depth = 3; return depth + use_; }
static float level = 2;
float up(float level) { return level * 2; }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; T t = { 5 }; PUT(float4(depth(1), t.depth, t.get(2), use(1))) PUT(up(level))
    float use = 4; PUT(use) { float level = 9; PUT(up(level) + level) } PUT(level)
    for (int level = 0; level < 2; level++) use += level; PUT(use)
    struct T2 { float2 depth; }; T2 u; u.depth = f[i].xy; PUT(u.depth.xyxy)
}
