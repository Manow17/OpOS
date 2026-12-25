// Arrays of a thread's own of 64 bits, of bools and of vectors.
// run cs_6_0 -Od
// out u0:512
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(32, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint64_t a[5]; double d[4]; bool b[6]; float3 v[3]; uint k, lo, hi;
    [loop] for (k = 0; k < 5; k++) a[k] = (uint64_t)T.Load(1024 + (i + k) * 4) << k * 7;
    [loop] for (k = 0; k < 4; k++) d[k ^ (i & 3)] = asdouble(T.Load(1024 + (i + k) * 4), 0x3ff00000 + k);
    [loop] for (k = 0; k < 6; k++) b[(i + k) % 6] = T.Load(1024 + (i * 2 + k) * 4) & 1;
    [loop] for (k = 0; k < 3; k++) v[k] = asfloat(T.Load3(512 + (i + k) * 12));
    v[i % 3].y = 2; a[i % 5] += 5; asuint(d[2], lo, hi);
    O.Store4(i * 16, uint4((uint)a[(i + 1) % 5] ^ (uint)(a[i % 5] >> 32), lo + hi, b[i % 6] | b[2] << 1 | b[(i * 5) % 6] << 2, asuint(v[(i + 1) % 3][i & 1] + v[i % 3].y)));
}
