// A constant buffer: rows and parts of rows, integers, floats, doubles, arrays
// with an index that is not constant, root constants and a root descriptor.
// run cs_6_0 -Od | cs_6_6
// out u0:1024
struct Row { float2 a; float b; float c; };
cbuffer B0 : register(b0) { float4 f; float3 g; float h; Row rows[2]; float list[4]; uint4 small[4]; uint2 w0; uint2 w1; double2 d; uint4 last; };
cbuffer B1 : register(b1) { uint4 c0; float2 c1; int c2; uint c3; };
cbuffer B2 : register(b2) { float4 all[8]; uint4 ints[8]; };
RWByteAddressBuffer O : register(u0);

[numthreads(16, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint at = i * 64, lo, hi; asuint(i >> 3 ? d.y : d.x, lo, hi);
    O.Store4(at, asuint(float4(f[i & 3], g.z, h, rows[i & 1].b)));
    O.Store4(at + 16, uint4(asuint(list[i & 3]), small[i & 3][i >> 2], w0.y + w1.x, i & 1 ? lo : hi));
    O.Store4(at + 32, uint4(c0[i & 3], asuint(c1[i & 1]), c2 >> 4, c3));
    O.Store4(at + 48, uint4(asuint(all[i & 7].w), ints[i & 7].x, ints[small[i & 3].y & 7].z, last.w));
}
