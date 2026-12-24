RWTexture2DArray<float4> to_f : register(u0);
RWTexture2DArray<uint4> to_u : register(u0);
RWTexture2DArray<int4> to_s : register(u0);
[numthreads(8, 8, 1)] void c_fill(uint3 at : SV_DispatchThreadID) {
    float low = real(4), high = real(5);
    to_f[at] = float4(at.xy * 0.0625, at.x * -0.0625 + 1, 1) * (high - low) + low;
}
[numthreads(8, 8, 1)] void c_fill_i(uint3 at : SV_DispatchThreadID) {
    uint first = word(6), step = word(7);
    to_u[at] = uint4(at.x * step + first, at.y * step + first, first - (at.x + at.y) * step, at.x ^ at.y);
}
// The same for formats with a sign, which want a type of their own.
[numthreads(8, 8, 1)] void c_fill_i_s(uint3 at : SV_DispatchThreadID) {
    uint first = word(6), step = word(7);
    to_s[at] = int4(at.x * step + first, at.y * step + first, first - (at.x + at.y) * step, at.x ^ at.y);
}
RWTexture3D<float4> to_volume : register(u0);
[numthreads(4, 4, 4)] void c_fill_volume(uint3 at : SV_DispatchThreadID) { to_volume[at] = float4(at * 0.125, 1); }
RWTexture1DArray<float4> to_line : register(u0);
[numthreads(8, 1, 1)] void c_fill_line(uint3 at : SV_DispatchThreadID) { to_line[at.xy] = float4(at * 0.125, 1); }
RWBuffer<float4> to_texels : register(u0);
[numthreads(16, 1, 1)] void c_texels(uint at : SV_DispatchThreadID) {
    to_texels[at] = float4(at / 256.0, (at & 15) * 0.0625, 1 - at / 256.0, 1);
}

[numthreads(4, 2, 2)] void c_numbers(uint3 at : SV_DispatchThreadID, uint3 g : SV_GroupID, uint3 l : SV_GroupThreadID) {
    float3 a = float3(bits(l.x, 0, 2), bits(l.y, 0, 1), bits(l.z, 0, 1)), b = float3(bits(g.x, 0, 1), bits(g.y, 0, 1), bits(g.z, 0, 1));
    to_f[uint3(at.x, at.z * 4 + at.y, 0)] = float4((a + b) * 0.5, 1);
}

groupshared uint left[64];
[numthreads(8, 8, 1)] void c_mirror(uint3 at : SV_DispatchThreadID, uint3 g : SV_GroupID, uint n : SV_GroupIndex) {
    left[n] = n * n + g.y * 4 + g.x;
    GroupMemoryBarrierWithGroupSync();
    uint v = left[63 - n];
    to_f[uint3(at.xy, 0)] = float4(bits(v, 0, 4), bits(v, 4, 4), bits(v, 8, 4), 1);
}

RWByteAddressBuffer bytes0 : register(u0);
RWByteAddressBuffer bytes1 : register(u1);
RWByteAddressBuffer there : register(u48);
#define EVERY(OP, ID) \
    OP(0, InterlockedAdd, ID * 0x01010101) OP(1, InterlockedAnd, ~(ID * 0x01010101)) OP(2, InterlockedOr, ID * 0x01010101) \
    OP(3, InterlockedXor, ID * 0x01010101) OP(4, InterlockedMin, int(ID) - 32) OP(5, InterlockedMax, int(ID) - 32) \
    OP(6, InterlockedMin, ID * 0x01010101) OP(7, InterlockedMax, ID * 0x01010101)
[numthreads(8, 8, 1)] void c_atomics(uint n : SV_GroupIndex) {
    uint old;
#define BOTH(k, op, v) bytes0.op(k * 4, v); there.op(k * 4, v);
    EVERY(BOTH, n)
    bytes0.InterlockedExchange(32, 0x00C0FFEE, old);
    there.InterlockedExchange(32, 0x00C0FFEE, old);
    bytes0.InterlockedCompareExchange(36, 0, 0x12345678, old);
    there.InterlockedCompareExchange(36, 0, 0x12345678, old);
}
groupshared uint sum[10];
groupshared int sum_s[10];
[numthreads(8, 8, 1)] void c_atomics_shared(uint n : SV_GroupIndex) {
    uint old, k;
    if (n < 10) {
        sum[n] = n == 1 || n == 6 ? 0xffffffff : 0;
        sum_s[n] = 0;
    }
    GroupMemoryBarrierWithGroupSync();
    InterlockedAdd(sum[0], n * 0x01010101);
    InterlockedAnd(sum[1], ~(n * 0x01010101));
    InterlockedOr(sum[2], n * 0x01010101);
    InterlockedXor(sum[3], n * 0x01010101);
    InterlockedMin(sum_s[4], int(n) - 32);
    InterlockedMax(sum_s[5], int(n) - 32);
    InterlockedMin(sum[6], n * 0x01010101);
    InterlockedMax(sum[7], n * 0x01010101);
    InterlockedExchange(sum[8], 0x00C0FFEE, old);
    InterlockedCompareExchange(sum[9], 0, 0x12345678, old);
    GroupMemoryBarrierWithGroupSync();
    if (n == 0)
        for (k = 0; k < 10; k++) bytes0.Store(k * 4, k == 4 || k == 5 ? uint(sum_s[k]) : sum[k]);
}
RWTexture2D<uint> dots : register(u0);
// One view at a time sees a texture, and this one has no signs.
void least(uint2 at, int v, bool most) {
    uint had = dots[at], old;
    for (uint n = 0; n < 64; n++) { // no more threads could be before this one
        int to = most ? max(int(had), v) : min(int(had), v);
        InterlockedCompareExchange(dots[at], had, uint(to), old);
        if (old == had) return;
        had = old;
    }
}
[numthreads(64, 1, 1)] void c_atomics_texel(uint n : SV_GroupIndex) {
    uint old, y = word(4);
    InterlockedAdd(dots[uint2(0, y)], n * 0x01010101);
    InterlockedAnd(dots[uint2(1, y)], ~(n * 0x01010101));
    InterlockedOr(dots[uint2(2, y)], n * 0x01010101);
    InterlockedXor(dots[uint2(3, y)], n * 0x01010101);
    least(uint2(4, y), int(n) - 32, false);
    least(uint2(5, y), int(n) - 32, true);
    InterlockedMin(dots[uint2(6, y)], n * 0x01010101);
    InterlockedMax(dots[uint2(7, y)], n * 0x01010101);
    InterlockedExchange(dots[uint2(8, y)], 0x00C0FFEE, old);
    InterlockedCompareExchange(dots[uint2(9, y)], 0, 0x12345678, old);
}

RWStructuredBuffer<uint> pile : register(u0);
[numthreads(8, 1, 1)] void c_push() { pile[pile.IncrementCounter()] = word(4); }
[numthreads(8, 1, 1)] void c_pop() { pile[pile.DecrementCounter()] = word(4); }

struct Six { uint v[6]; };
StructuredBuffer<Six> sixes : register(t0);
[numthreads(8, 1, 1)] void c_structures(uint x : SV_DispatchThreadID) {
    Six s = sixes[x];
    for (uint k = 0; k < 6; k++) bytes1.Store(x * 24 + k * 4, s.v[5 - k]);
}

ByteAddressBuffer read_ : register(t108);
RWByteAddressBuffer wrote : register(u50);
[numthreads(64, 1, 1)] void c_addresses(uint x : SV_GroupIndex) {
    wrote.Store(x * 4, read_.Load(x * 4) + x);
    DeviceMemoryBarrier();
}

[numthreads(16, 1, 1)] void c_draws(uint x : SV_GroupIndex) {
    if (x < word(4)) bytes0.Store4(x * 16, uint4(4, 1, 0, x));
    if (x == 0) bytes0.Store(256, word(4));
}
[numthreads(64, 1, 1)] void c_edges(uint x : SV_GroupIndex) {
    bytes1.Store(x * 4, bytes0.Load(x * 4 + 128) + 0x00010101);
    bytes0.Store(x * 4 + 256, 0x00010101);
}

Texture2D<float4> large : register(t0);
RWTexture2DArray<unorm float4> small_ : register(u1);
[numthreads(8, 8, 1)] void c_sample(uint3 at : SV_DispatchThreadID) {
    small_[uint3(at.xy, 0)] = large.SampleLevel(sampler0, at.xy / 32.0 + 1 / 64.0, real(4));
}
