// Raw buffers: one to four words at a time, whole structs, a root descriptor.
// run cs_6_2
// out u0:2048 u20
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);
ByteAddressBuffer R : register(t40); RWByteAddressBuffer W : register(u20);
struct Mix { float a; int2 b; float3 c; };

[numthreads(32, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    Mix m = T.Load<Mix>(512 + i * 24); m.b.y ^= i; uint3 x = T.Load3(1024 + i * 12); uint2 y = R.Load2(i * 16 + 4);
    O.Store<Mix>(i * 64, m); O.Store3(i * 64 + 24, x); O.Store2(i * 64 + 36, y); O.Store(i * 64 + 44, R.Load(i * 12)); O.Store4(i * 64 + 48, W.Load4((i >> 1) * 16 + 512));
    W.Store2(i * 8, y + 1);
}
