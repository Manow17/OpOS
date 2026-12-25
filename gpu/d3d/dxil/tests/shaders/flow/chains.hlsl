// Conditions made of conditions, chosen values, and conditions kept.
// run cs_6_6 -HV 2021 -O0
// out u0:1024
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);
bool dear(uint k) { bool r = false; [loop] for (uint n = 0; n < (k & 7); n++) r = r != (T.Load(1024 + (k + n & 255) * 4) > 0x7fffffff); return r; }

[numthreads(64, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint w = T.Load(1024 + i * 4); bool a = w & 1, b = w & 2, c = (int)w < 0; uint r = 0;
    [branch] if (a && dear(w >> 3)) r |= 1;
    [branch] if (b || !dear(w >> 5)) r |= 2;
    [branch] if ((a != c) && (b || c) && !(a && b && c)) r |= 4;
    bool3 v = bool3(a, b, c); r |= any(v) << 3 | all(v) << 4;
    uint x = a ? b ? i : w : c ? i * 2 : 5; float y = c ? 1.5 : a ? -2.5 : 0;
    O.Store4(i * 16, uint4(r, x, asuint(y), a ? w >> 4 : ~w));
}
