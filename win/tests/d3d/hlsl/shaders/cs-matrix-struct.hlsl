// stage cs
// models 4_0 4_1 5_0 5_1
// Matrices in structs, in arrays, and in both.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

struct Bone { row_major float3x4 m; int id; };
struct Rig { Bone b[2]; float4x4 all; float2x2 small[3]; };

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; Rig r = (Rig)0; r.b[1].m[2] = f[i]; r.b[0].m._m00_m11_m22 = f[i].xyz; r.all[1] = f[15 - i]; r.all._m02_m12_m22_m32 = f[i];
    r.small[2][1] = f[i].zw; r.small[0] = (float2x2)f[i]; r.b[0].id = i; PUT(r.b[1].m[2]) PUT(r.b[0].m[0]) PUT(r.b[1].m[1]) PUT(r.all[0])
    PUT(r.all[i & 3]) PUT((float4)r.small[0]) PUT((float4)r.small[i % 3] + 1) PUT((float4)r.small[2])
    Rig s = r; s.b[0] = s.b[1]; PUT(s.b[0].m[2]) PUT(mul(s.b[i & 1].m, float4(1, 2, 3, 4)).xyzz + 1) PUT(int4(s.b[0].id, r.b[0].id, 0, 0))
    r.small[1] = (float2x2)s.all; PUT((float4)r.small[1])
    Bone t[2] = r.b; t[i & 1].m[1].zy = 4; t[i & 1].m._m20 = i; PUT(t[0].m[1]) PUT(t[1].m[1]) PUT(t[1].m[2])
}
