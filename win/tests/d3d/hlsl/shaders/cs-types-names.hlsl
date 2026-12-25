// stage cs
// models 4_0 4_1 5_0 5_1
// All the words for types, and their long forms.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

typedef vector<int, 3> I3;
typedef matrix<float, 2, 2> M22;
typedef const float CF;
typedef float A3[3];

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; vector<float, 4> a = f[i]; vector b = a; matrix<float, 3, 2> c = { a, 1, 2 }; matrix d = 1; dword e = i; uint2 g_ = i;
    unsigned int h = 5; I3 k = 7; M22 m = { a }; CF q = 2; A3 r = { 1, 2, 3 }; float1 s = 3; float1x1 t = 4; bool1 u = i; uint1x3 v = i; int4x1 x = i;
    PUT(b) PUT(float4(c[2], c[1])) PUT(d[3]) PUT(uint4(e, g_, h)) PUT(k.xyzz) PUT((float4)m) PUT(float4(q, r[i % 3], s, t)) PUT(uint4(u, v[0]))
    PUT(int4(x[0][0], x[3][0], 0, 0))
}
