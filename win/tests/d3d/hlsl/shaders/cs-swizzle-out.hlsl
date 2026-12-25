// stage cs
// models 4_0 4_1 5_0 5_1
// Parts of vectors handed to parameters that come out.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

void set(out float2 a, float b) { a = float2(b, b + 1); }
void add(inout float3 a) { a += float3(1, 2, 3); }
void turn(inout float a, inout float b) { float t = a; a = b; b = t; }
void whole(inout int2 a) { a *= 3; }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float4 v = f[i]; set(v.wy, v.x); PUT(v)
    add(v.zxw); PUT(v) turn(v.x, v.w); PUT(v) turn(v.y, v.z); PUT(v)
    set(v.xy, v.y); PUT(v) float4 q = f[15 - i] * 4; whole(q.yz); PUT(q)
    turn(v.x, q.w); PUT(v) PUT(q) add(v.wzy); PUT(v) for (uint k = 0; k < 2; k++) turn(v[k], q[3 - k]); PUT(v) PUT(q)
}
