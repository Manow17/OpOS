// Waves of which only some threads take part, by branches and by loops that
// each leaves at its own time.
// Groups of four threads: they lie in one wave, whatever its size from 4 on,
// as lanes 0 to 3, and no other thread with them.
// run cs_6_0 -Od | cs_6_6
// groups 16 1 1
// out u0:1024
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(4, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint w = T.Load(1024 + i * 4), a = 0, b = 0, n = 0;
    [branch] if (w & 1) a = WaveActiveSum(i) << 8 | WaveActiveCountBits(true); else a = WaveReadLaneFirst(i) | WavePrefixCountBits(true) << 16;
    [loop] while (true) { n++; uint all = WaveActiveCountBits(true); b = b * 5 + all; if (n > (w >> 8 & 7)) break; }
    uint done = 0; [loop] for (;;) { uint first = WaveReadLaneFirst(w >> 30); done += 1; [branch] if (first == w >> 30) { done = done << 8 | WaveActiveBallot(true).x; break; } }
    O.Store4(i * 16, uint4(a, b, WaveActiveSum(n), done));
}
