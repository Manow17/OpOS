// Floats to whole numbers, where they fit, and whole numbers to floats.
// run cs_6_0 -O0
// out u0:2048
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(64, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    float a = asfloat(T.Load(512 + i * 4)) * (i & 1 ? 1 : 16000000); uint w = i < 24 ? T.Load(256 + i * 4) : T.Load(1024 + i * 4);
    O.Store4(i * 32, uint4((int)a, (uint)abs(a), asuint((float)w), asuint((float)(int)w)));
    O.Store4(i * 32 + 16, uint4((int)(a * 0.0001), (bool)w, asuint((float)(w > 77)), asuint((float)(int)(w << 8) / 256)));
}
