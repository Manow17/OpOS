// Branches in branches, with values that differ by the way taken.
// run cs_6_0 -Od | cs_6_6
// out u0:1024
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(64, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint w = T.Load(1024 + i * 4), a = 1, b = 0; float f = 0;
    [branch] if (w & 1) {
        a = w >> 4;
        [branch] if (w & 2) { b = a * 3; f = asfloat(T.Load(512 + (a & 63) * 4)); } else if (w & 4) b = 7;
    } else {
        [branch] if (i > 40) { O.Store4(i * 16, uint4(9, i, w, 1)); return; }
        [flatten] if (w & 8) { a += 5; b ^= a; }
        f = -1;
    }
    if (b == 7 && T.Load(1024 + (a & 255) * 4) > 0x80000000 || i == 3) a = ~a;
    O.Store4(i * 16, uint4(a, b, asuint(f), i));
}
