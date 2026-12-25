// stage cs
// models 4_0 4_1 5_0 5_1
// dot, cross, lerp, mad, dst, distance along an axis, and reflect with a plain normal.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float4 a = f[i], b = f[15 - i]; PUT(float4(dot(a, b), dot(a.xyz, b.xyz), dot(a.xy, b.xy), dot(a.x, b.x)))
    PUT(cross(a.xyz, b.xyz).xyzz + 1) PUT(lerp(a, b, 0.5)) PUT(lerp(a, b, float4(0, 1, 0.25, 2))) PUT(mad(a, b, 1)) PUT(mad(n[i], 3, n[15 - i]))
    PUT(dst(a, b)) PUT(reflect(a.xyz, float3(0, 1, 0)).xyzz) PUT(dot(n[i] & 255, n[15 - i] & 255)) PUT(dot(a, 1)) PUT(dot((uint3)i, uint3(1, 2, 3)))
    PUT(faceforward(a.xyz, b.xyz, float3(1, 0, 1)).xyzz) PUT(lit(a.x, b.y, 1).xyzw * float4(1, 1, 0, 1)) PUT(lerp(a.x, b, a))
    PUT(length(float3(a.x, 0, 0))) PUT(distance(float2(3, 0), float2(0, 4)))
}
