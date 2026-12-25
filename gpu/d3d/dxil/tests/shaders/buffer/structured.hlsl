// Buffers of structs, whole and in parts, with a member by number.
// run cs_6_0 -Od | cs_6_6
// out u0:1024 u1
struct In { float4 a; uint b[4]; }; struct Out { float2 a; uint2 b; };
StructuredBuffer<In> S : register(t1); RWStructuredBuffer<Out> W : register(u1);
RWByteAddressBuffer O : register(u0);

[numthreads(32, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    In s = S[i * 2]; Out o = W[i]; uint n; 
    O.Store4(i * 32, uint4(asuint(s.a.yz), s.b[i & 3], S[63 - i].b[(i >> 2) & 3]));
    O.Store4(i * 32 + 16, uint4(asuint(o.a.x), o.b.y, asuint(S.Load(i).a[i & 3]), W[i].b.x));
    o.a = s.a.xw; o.b.x = i; W[i] = o; W[32 + i].b.y = 1000 + i; W[32 + i].a.x = 0.25 * i;
}
