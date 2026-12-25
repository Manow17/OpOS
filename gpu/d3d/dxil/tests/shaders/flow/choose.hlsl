// Switches: shared bodies, the default in the middle, holes, in a loop.
// run cs_6_0 -Od | cs_6_0 | cs_6_6
// out u0:1024
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(64, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint w = T.Load(1024 + i * 4), r = 0, n = 0;
    [call] switch (w & 7) {
    case 0: case 3: r = w * 5; break;
    case 1: r = T.Load(1024 + (w >> 8 & 63) * 4); break;
    default: r = 77; break;
    case 6: if (w & 16) { r = 6; break; } r = 66; break;
    case 5: [loop] for (uint k = 0; k < 9; k++) { if (T.Load(1024 + (i + k) * 4) & 8) break; r += k; } break;
    }
    [loop] for (uint m = 0; m < 12; m++) {
        [branch] switch (T.Load(1024 + (i * 3 + m) * 4) >> 28) {
        case 1: continue;
        case 2: case 4: n += 1; break;
        case 15: O.Store4(i * 16, uint4(r, n, m, 15)); return;
        case 9: n = n * 2 + 1;
        }
        n += 16;
    }
    int s; switch ((int)w >> 29) { case -4: s = 40; break; case -1: s = 10; break; case 2147483647: s = 1; break; default: s = 0; }
    O.Store4(i * 16, uint4(r, n, s, w));
}
