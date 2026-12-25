// Halves in words, to floats and from them, with their edges.
// run cs_6_0 -O0
// out u0:1024
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(64, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    const uint h[16] = {0, 0x8000, 0x3c00, 0xbc00, 0x7bff, 0xfbff, 0x7c00, 0xfc00, 0x7e00, 0x0001, 0x83ff, 0x0400, 0x3555, 0x12343c00, 0x7001, 0x8400};
    const uint f[16] = {0x477fe000, 0x477ff000, 0x477fefff, 0x3f801000, 0x3f803000, 0x3f801001, 0x33800000, 0x33000000, 0x33000001, 0x38800000, 0x387fffff, 0xc77ff000, 0x7f800000, 0xff800000, 0x7fc00000, 0x387fe000};
    uint a = i < 16 ? h[i] : T.Load(1024 + i * 4), b = i < 16 ? f[i] : i < 32 ? T.Load((i - 16) * 4 + 64) : T.Load(512 + i * 4);
    O.Store4(i * 16, uint4(asuint(f16tof32(a)), f32tof16(asfloat(b)), asuint(f16tof32(a >> 16)), f32tof16(asfloat(T.Load(3072 + i * 4)))));
}
