// Loops whose end cannot be seen from outside: a walk through a list, and one
// that ends in the middle, after its first half ran once more.
// run cs_6_4
// out u0:1024
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);
uint next(uint x) { return (x * 5 + 3) & 63; }

[numthreads(64, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint x = i, n = 0, last;
    [loop] for (;;) { last = x; x = next(x); n++; if (x == i) break; if (n > 40 && (x & 3) == 1) break; }
    uint h = 0, k = i;
    [loop] for (;;) { h = h * 31 + k; if (h % 7 == 3) break; k += 1; h ^= T.Load(1024 + (k & 63) * 4); [branch] if (k > i + 30) { h = 0; break; } }
    O.Store4(i * 16, uint4(last, n, h, k));
}
