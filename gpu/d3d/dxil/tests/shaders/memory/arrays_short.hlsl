// Arrays of 16 bits, of a thread's own and of the group's.
// run cs_6_2 -enable-16bit-types -Od
// out u0:512
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);
groupshared uint16_t many[96]; groupshared float16_t3 halves[8];

[numthreads(32, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    int16_t a[7]; float16_t f[4]; uint k;
    [loop] for (k = 0; k < 7; k++) a[(k + i) % 7] = (int16_t)T.Load(1024 + (i + k) * 4);
    [loop] for (k = 0; k < 4; k++) f[k ^ (i & 3)] = (float16_t)(int)(i * 4 + k) * (float16_t)0.25;
    [loop] for (k = 0; k < 3; k++) many[i * 3 + k] = (uint16_t)(i * 1000 + k); if (i < 8) halves[i] = float16_t3(i, 0.5, -(int)i);
    GroupMemoryBarrierWithGroupSync();
    O.Store4(i * 16, uint4((int)a[i % 5], (uint)asuint16(f[1]) | (uint)asuint16(f[i >> 3]) << 16, (uint)many[95 - i * 2] | (uint)many[i] << 16, asuint((float)halves[i & 7][i % 3])));
}
