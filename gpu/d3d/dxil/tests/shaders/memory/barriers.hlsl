// Each kind of barrier, on a buffer that all threads see at once.
// run cs_6_0
// groups 2 1 1
// out u0:256 u5
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);
globallycoherent RWByteAddressBuffer G : register(u20); globallycoherent RWTexture2D<uint> X : register(u5);
groupshared uint sum;

[numthreads(16, 1, 1)]
void main(uint g : SV_GroupID, uint i : SV_GroupIndex, uint d : SV_DispatchThreadID) {
    if (i == 0) sum = 0; G.Store(d * 4, d * d); X[uint2(i & 7, g * 2 + (i >> 3))] = d;
    AllMemoryBarrierWithGroupSync();
    uint a = G.Load((d ^ 1) * 4), b = X[uint2((i & 7) ^ 7, g * 2 + (i >> 3))]; InterlockedAdd(sum, a);
    GroupMemoryBarrier(); DeviceMemoryBarrier(); AllMemoryBarrier(); GroupMemoryBarrierWithGroupSync();
    uint c = sum; DeviceMemoryBarrierWithGroupSync();
    O.Store2(d * 8, uint2(a << 16 | b, c));
}
