// A loop written out by the compiler, sixty times, with a branch in it.
// run cs_6_0 -O1
// out u0:256
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(16, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint4 s = uint4(i, 1, 2, 3);
    [unroll] for (uint k = 0; k < 60; k++) { s = s.yzwx * 5 + k; s.x ^= s.y >> 3; if (k % 9 == 4) [branch] if (s.x & 1) s.z += T.Load(1024 + (s.w & 63) * 4); }
    O.Store4(i * 16, s);
}
