// stage cs
// models 4_0 4_1 5_0 5_1
// D3DCOLORtoUBYTE4 and other old ones.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT(D3DCOLORtoUBYTE4(saturate(f[i]))) PUT(D3DCOLORtoUBYTE4(float4(0, 0.5, 1, 0.25)))
}
