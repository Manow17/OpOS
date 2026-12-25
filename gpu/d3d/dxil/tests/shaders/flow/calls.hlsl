// Functions that stay functions, called from several places, with values that
// go in, out and both; one that calls another.
// run cs_6_0 -Od | cs_6_6
// out u0:1024
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);
[noinline] uint turn(uint x, uint n) { return x << (n & 31) | x >> (32 - n & 31); }
[noinline] float more(float b, uint w) { if (w & 1) return b; return b + (w >> 28); }
[noinline] void step(inout uint a, uint w, out uint odd) { odd = w & 1; if (odd) { a = turn(a, w); return; } a += turn(w, a); }
[noinline] void write(uint at, uint x, uint y, uint z, uint w) { O.Store4(at, uint4(x, y, z, w)); }

[numthreads(64, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint a = i, odd, n = 0; float b = 0.5;
    [loop] for (uint k = 0; k < (i & 7) + 1; k++) { uint w = T.Load(1024 + (i + k) * 4); step(a, w, odd); b = more(b, w); n += odd; }
    step(a, T.Load(2048 + i * 4), odd); write(i * 16, a, asuint(b), n, turn(i, 5) + odd);
}
