// Differences between the threads of a square (6.6).
// Groups of two by two: each is one square, in one wave.
// run cs_6_6
// groups 4 4 1
// out u0:1024
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(2, 2, 1)]
void main(uint2 p : SV_DispatchThreadID) {
    uint i = p.y * 8 + p.x; float f = (int)(T.Load(1024 + i * 4) >> 24);
    O.Store4(i * 16, asuint(float4(ddx_fine(f), ddy_fine(f), ddx_coarse(f), ddy_coarse(f))));
}
