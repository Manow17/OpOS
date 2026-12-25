// stage cs
// models 4_0 4_1 5_0 5_1
// Intrinsics of constants, which the compiler works out itself.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT(float4(floor(-1.5), ceil(1.25), round(2.5), trunc(-1.75))) PUT(float4(abs(-3), sign(-2), min(1, 2), max(1.5, 2)))
    PUT(float4(saturate(2), clamp(5, 1, 3), lerp(1, 3, 0.5), step(1, 2))) PUT(dot(float3(1, 2, 3), 2))
    PUT(cross(float3(1, 0, 0), float3(0, 1, 0)).xyzz) PUT(mul(float2x2(1, 2, 3, 4), float2(1, 1)).xyxy)
    PUT(uint4(asuint(1.0), asint(-2.0), 7 / 2, 7 % 4)) PUT(float4(sqrt(16), pow(2, 3), exp2(3), log2(8)))
    PUT(uint4(any(float2(0, 1)), all(float2(0, 1)), isnan(1.0), isinf(1.0))) PUT(float4(frac(1.25), fmod(5.5, 2), degrees(0), sin(0)))
    PUT(transpose(float2x2(1, 2, 3, 4))[0].xyxy) PUT(determinant(float2x2(1, 2, 3, 4))) PUT(uint4(-7 / 2, -7 % 2, 1 << 5, -16 >> 2))
    PUT(length(float2(3, 4)))
}
