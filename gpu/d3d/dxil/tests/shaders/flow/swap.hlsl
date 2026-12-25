// Variables that change places in a loop: values that must move all at once.
// run cs_6_0 -O0 | cs_6_6
// out u0:1024
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(64, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint a = i, b = i * 7 + 3, c = 1; uint3 v = uint3(1, 2, 3);
    [loop] do { uint t = a; a = b; b = t; c += a > b; if (c > 5) v = v.yzx; else v.xy = v.yx; } while (++c < T.Load(1024 + i * 4) % 23);
    uint x = 48 + i * 36, y = i * 60 + 24;
    [loop] while (y) { uint t = x % y; x = y; y = t; }
    O.Store4(i * 16, uint4(a, b, v.x << 8 | v.y << 4 | v.z, x));
}
