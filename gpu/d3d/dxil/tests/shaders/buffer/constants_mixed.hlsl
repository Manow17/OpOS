// A constant buffer with members of 16 and 64 bits.
// run cs_6_6 -enable-16bit-types
// out u0:512
struct Mix { float16_t3 a; uint16_t b; int64_t c; float16_t d[2]; double e; uint f; };
ConstantBuffer<Mix> B : register(b0); cbuffer B2 : register(b2) { float4 pad[12]; int16_t4 s; uint16_t t[3]; uint64_t2 u; };
RWByteAddressBuffer O : register(u0);

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint lo, hi; asuint(B.e, lo, hi);
    O.Store4(i * 64, uint4(asuint16(B.a[i % 3]), B.b, (uint)B.c, (uint)(B.c >> 32)));
    O.Store4(i * 64 + 16, uint4(asuint16(B.d[i & 1]), lo, hi, B.f));
    O.Store4(i * 64 + 32, uint4((int)s[i & 3], t[i % 3], (uint)u[i & 1], (uint)(u.x >> 32)));
}
