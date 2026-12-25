// Waves of numbers of 64 bits.
// Groups of four threads: they lie in one wave, whatever its size from 4 on,
// as lanes 0 to 3, and no other thread with them.
// run cs_6_0
// groups 8 1 1
// out u0:2048
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);
void put(uint at, uint64_t v) { O.Store2(at, uint2((uint)v, (uint)(v >> 32))); }

[numthreads(4, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint64_t w = (uint64_t)T.Load(1024 + i * 4) << 32 | T.Load(1280 + i * 4); uint at = i * 64, lo, hi;
    put(at, WaveActiveSum(w)); put(at + 8, WaveActiveMin((int64_t)w)); put(at + 16, WaveActiveMax(w)); put(at + 24, WaveActiveBitXor(w)); put(at + 32, WavePrefixSum(w)); put(at + 40, WaveReadLaneAt(w, 1));
    double d = asdouble(0, 0x3ff00000 + (i << 18)); asuint(WaveActiveSum(d), lo, hi); O.Store2(at + 48, uint2(lo, hi)); asuint(WaveActiveMax(d) + WavePrefixSum(d), lo, hi); O.Store2(at + 56, uint2(lo, hi));
}
