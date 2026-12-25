// stage cs
// models 5_0
// inexact
// Textures, buffers and samplers inside structs outside of functions: used where they
// are, given to functions, copied, in arrays; and the numbers beside them.
#define NO_WORLD
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);

struct Look { float2 at; Texture2D<float4> t; float level; SamplerState s; };
struct Layers { Texture2DArray<float4> a; Texture3D<float4> d; float3 where; };
struct Both { Look look; float4 more; Layers of; float last; SamplerState other[2]; };
struct Raw { ByteAddressBuffer r; int4 n[2]; };
struct Only { Texture2D<uint4> u; };

cbuffer B0 : register(b0) { Both x : register(t3) : register(s0); };
cbuffer B1 : register(b1) { Raw y[1] : register(t2); };
Only z[1] : register(t8);
static Only copy = { z[0].u };

float4 seen(Look l, float2 by) { return l.t.SampleLevel(l.s, l.at + by, abs(l.level)); }
float4 layers(Layers l, SamplerState s, float k) { return l.a.SampleLevel(s, float3(l.where.xy, k), 0) + l.d.SampleLevel(s, l.where, 0); }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint at = i * 128;
    o.Store4(at, asuint(seen(x.look, i / 8.0 + 0.03)));
    Look mine = x.look;
    mine.at = float2(i & 3, i >> 2) / 4 + 0.03;
    mine.s = x.other[0];
    o.Store4(at + 16, asuint(seen(mine, 0)));
    o.Store4(at + 32, asuint(layers(x.of, x.other[1], i % 3)));
    o.Store4(at + 48, asuint(x.more + x.last));
    o.Store4(at + 64, y[0].r.Load4(i * 16) + y[0].n[i & 1]);
    o.Store4(at + 80, copy.u.Load(int3(i, 1, 0)));
    float4 sum = 0;
    for (uint k = 0; k < 2; k++) sum += x.of.d.SampleLevel(x.other[k], float3(i, k, 1) / 8 + 0.03, 0);
    o.Store4(at + 96, asuint(sum));
    o.Store4(at + 112, y[0].n[(i + 1) & 1]);
}
