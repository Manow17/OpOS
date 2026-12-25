// stage cs
// models 4_0 4_1 5_0 5_1
// Variables of $Globals placed by register(c).
#define NO_WORLD // whose buffers have the first registers
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

float4 a : register(c2);
float b : register(c0);
float2 c;
float4 d[2] : register(c5);
float3 e;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT(a) PUT(b) PUT(c.xyxy) PUT(d[1]) PUT(d[i & 1]) PUT(e.xyzz)
}
