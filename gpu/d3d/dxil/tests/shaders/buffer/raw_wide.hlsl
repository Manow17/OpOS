// Raw buffers in 64 bits.
// run cs_6_3
// out u0:2048
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(32, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint64_t a = T.Load<uint64_t>(1024 + i * 8); int64_t2 b = T.Load<int64_t2>(1024 + i * 16); double c = T.Load<double>(2048 + i * 8); uint64_t3 d = T.Load<uint64_t3>(1024 + i * 24);
    O.Store<uint64_t>(i * 64, a); O.Store<int64_t2>(i * 64 + 8, b.yx); O.Store<double>(i * 64 + 24, c); O.Store<uint64_t3>(i * 64 + 32, d); O.Store<uint64_t>(i * 64 + 56, a + d.z);
}
