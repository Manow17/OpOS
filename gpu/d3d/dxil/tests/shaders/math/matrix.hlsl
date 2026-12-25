// Matrices of whole numbers: products, turned, by rows and by columns, one
// element by numbers, the determinant. The second variant reads M by rows.
// run cs_6_0 -Od | cs_6_0 -Zpr -O1
// out u0:512
cbuffer B : register(b0) { float4 pad[8]; int4x4 M; };
RWByteAddressBuffer O : register(u0);

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    float4x4 m = (float4x4)M; float4x3 n = mul(m, (float4x3)transpose(m)); float4 v = float4(i, 1, 2, 3);
    m[i & 3][1] += 5; m._m02_m13 = float2(i, -1);
    O.Store4(i * 64, asuint(mul(m, v))); O.Store4(i * 64 + 16, asuint(mul(v, m)));
    O.Store4(i * 64 + 32, asuint(float4(n[i & 3], n[i >> 1][i % 3])));
    O.Store4(i * 64 + 48, asuint(float4(determinant(float3x3(m[0].xyz, m[1].xyz, m[2].xyz)), m[i & 3][i >> 1], m[3][i & 3], (float)M[i & 3][i >> 1])));
}
