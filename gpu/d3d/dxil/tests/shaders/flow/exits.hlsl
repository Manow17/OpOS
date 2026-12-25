// A loop with several ways out, each to other code, and values that live on.
// run cs_6_0 -Od | cs_6_6 -O1
// out u0:1024
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(64, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint x = T.Load(1024 + i * 4), y = i, k = 0, how = 0;
    [loop] while (true) {
        if (x < 100) { how = 1; O.Store(i * 16 + 12, x * 2); break; }
        if (y > 5000) { how = 2; y -= 5000; O.Store(i * 16 + 12, y); break; }
        if (++k == 20) { O.Store4(i * 16, uint4(x, y, k, 0xabc)); return; }
        if (x & 1) { y += x & 1023; x = x * 3 >> 3; } else x >>= 1;
    }
    if (how == 2) x += k; else y ^= k;
    O.Store3(i * 16, uint3(x, y, how << 8 | k));
}
