Buffer<uint> from : register(t0);
RWBuffer<uint> sums : register(u0);
cbuffer Where : register(b0) { uint first, count, to, add; };

[numthreads(1, 1, 1)] void sum() {
    uint all = add;
    for (uint i = 0; i < count; i++) all += from[first + i] * (i + 1);
    sums[to] = all;
}

Texture2D<float4> picture : register(t1);
[numthreads(1, 1, 1)] void texel() { sums[to] = (uint)(picture.Load(int3(first, count, 0)).x * 255 + 0.5); }
