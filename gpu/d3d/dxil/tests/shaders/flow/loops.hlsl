// Loops in loops, that go on, break off, and leave their function.
// run cs_6_0 -Od | cs_6_6 -O1
// out u0:1024
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);
uint find(uint from, uint what) {
    [loop] for (uint k = 0; k < 8; k++) {
        [loop] for (uint m = from; ; m++) {
            uint w = T.Load(1024 + ((k * 16 + m) & 255) * 4);
            if ((w & 15) == what) return k << 16 | m;
            if (w % 3 == 0) break;
            if (m > from + 9) break;
        }
        if (k == what) return 0xffffffff;
    }
    return from;
}

[numthreads(64, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint sum = 0, steps = 0, k;
    [loop] for (k = 0; k < i; k++) {
        uint w = T.Load(1024 + k * 4);
        if (w & 1) continue;
        [loop] while (w > 1000) { w >>= 3; steps++; if (w == 1234) break; if ((w & 7) == 5) continue; sum += w & 1; }
        if (steps > 90) break;
        sum += w;
    }
    O.Store4(i * 16, uint4(sum, steps, find(i, i & 7), k));
}
