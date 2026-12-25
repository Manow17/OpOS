// Parts of vectors and matrices by numbers known only at run time.
// run cs_6_3 -Od
// out u0:1024
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(64, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint4 v = T.Load4(1024 + i * 16); float3x4 m = 0; bool4 b = v > 0x80000000;
    v[i & 3] = i; v[v.x & 3] += 5; m[i % 3][i & 3] = 7; m[(i + 1) % 3] = asfloat(T.Load4(512 + i * 4)); b[i & 3] = !b[(i + 1) & 3];
    float s = 0; [loop] for (uint k = 0; k < 4; k++) if (b[k]) s += m[k % 3][k];
    O.Store4(i * 16, uint4(v[(i >> 2) & 3], v.x ^ v.y ^ v.z ^ v.w, asuint(s), asuint(m[2][i & 3])));
}
