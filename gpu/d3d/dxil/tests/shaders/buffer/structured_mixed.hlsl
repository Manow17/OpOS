// The same buffers seen as structs of members of 16, 32 and 64 bits.
// run cs_6_2 -enable-16bit-types
// out u0:1024 u1
struct In { float16_t2 a; int16_t3 b; uint c; uint64_t d; double e; }; struct Out { uint16_t a; float16_t b; uint c; uint64_t d; };
StructuredBuffer<In> S : register(t1); RWStructuredBuffer<Out> W : register(u1);
RWByteAddressBuffer O : register(u0);

[numthreads(32, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    In s = S[i]; uint lo, hi; asuint(s.e, lo, hi);
    O.Store4(i * 32, uint4((uint)asuint16(s.a.x) | (uint)asuint16(s.a.y) << 16, (int)s.b.x, (int)s.b.z, s.c));
    O.Store4(i * 32 + 16, uint4((uint)s.d, (uint)(s.d >> 32), lo, hi));
    Out o = {(uint16_t)i, (float16_t)0.5, i * 3, W[i + 32].d + 1}; W[i] = o; W[i + 32].b = asfloat16((uint16_t)0x3c00);
}
