// stage cs
// models 5_0 5_1
// Parts of a typed buffer's elements as values, and whole numbers written from floats.
#include "world.hlsl"

RWBuffer<int> ub : register(u3);
RWByteAddressBuffer o : register(u0);

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    int k = ub[i]; ub[i + 16] = f[i].x * 2; ub[i + 32] = k < 0; uint2 t = tbu[i].wx; o.Store4(i * 16, uint4(k & 0xff, t, tbu[i & 7][i & 3]));
    ub[63 - i] = tb[i].z + tb[i].w;
}
