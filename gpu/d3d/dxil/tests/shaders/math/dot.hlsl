// Products summed, on whole numbers small enough to be exact in any order.
// run cs_6_1
// out u0:1024
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(64, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    float4 a = (int4)T.Load4(1024 + i * 16) >> 21, b = (int4)T.Load4(2048 + i * 16) >> 22;
    float3 c = cross(a.xyz, b.yzw);
    O.Store4(i * 16, asuint(float4(dot(a.xy, b.xy), dot(a.xyz, b.xyz), dot(a, b), c.x + c.y * 2 - c.z)));
}
