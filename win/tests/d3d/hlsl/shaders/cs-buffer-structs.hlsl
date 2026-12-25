// stage cs
// models 4_0 4_1 5_0 5_1
// Structs in structs in a buffer, taken whole, by member and with an index.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

struct In { float3 a; float b; int c; };
struct Mid { In x[2]; float2 y; float3x2 m; };
struct Out2 { float z; Mid w; };
cbuffer Own : register(b0) { float s; Out2 q; float t; };
float all_(In x) { return x.a.x + x.a.y + x.a.z + x.b; }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT(float4(s, t, q.z, 0)) PUT(float4(q.w.x[0].a, q.w.x[1].b)) PUT(asuint(q.w.x[i & 1].c)) PUT(float4(q.w.y, q.w.m[2]))
    Mid m = q.w; PUT(float4(m.x[i & 1].a, m.y.y)) PUT(all_(q.w.x[1])) PUT(all_(m.x[0]))
    Out2 o2 = q; o2.w.y += 1; o2.w.x[0] = o2.w.x[1]; PUT(float4(o2.w.y, all_(o2.w.x[0]), 0)) PUT(q.w.m[i % 3].xyxy)
}
