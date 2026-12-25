// profile ps_5_0 ps_5_1
Texture1D<float> a;
Texture1DArray<int2> b;
Texture2D<uint3> c;
Texture2DArray<unorm float4> d;
Texture2DMS<float2, 4> e;
Texture2DMSArray<float4> f;
Texture3D<snorm float> g;
TextureCube h;
TextureCubeArray<float3> i;
SamplerState s;
SamplerComparisonState sc;
sampler s2;

float4 main() : SV_Target {
    return a.Load(0) + b.Load(0).x + c.Load(0).x + d.Load(0) + e.Load(0, 0).x + f.Load(0, 0) + g.Load(0) + h.Sample(s, 0) + i.Sample(s2,
        0).x + h.SampleCmp(sc, 0, 0);
}
