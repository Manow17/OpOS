// What HLSL makes of several instructions: lengths, mirrors, blends.
// run cs_6_2
// about 1e-5
// out u0:1280
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(20, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    float3 a = asfloat(T.Load3(3072 + i * 12)) + 0.1, b = asfloat(T.Load3(3500 + i * 12)) + 0.1, n = normalize(b); float t = asfloat(T.Load(3900 + i * 4));
    O.Store4(i * 64, asuint(float4(normalize(a), length(a))));
    O.Store4(i * 64 + 16, asuint(float4(reflect(a, n), distance(a, b))));
    O.Store4(i * 64 + 32, asuint(float4(refract(normalize(a), n, 0.7), smoothstep(0.2, 0.8, t))));
    O.Store4(i * 64 + 48, asuint(float4(lerp(a.x, b.x, t), dot(faceforward(a, n, b), 1), lit(a.x, b.x, 4).z, dst(a.xyzz, b.xyzz).y + degrees(t) + radians(t) + step(0.5, t))));
}
