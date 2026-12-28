// Shaders with something of everything that reflection tells.
interface Light { float4 lit(float4 c); };
class Sun : Light { float4 much; float4 lit(float4 c) { return c * much; } };
class Lamp : Light { float much; float4 lit(float4 c) { return c + much; } };
struct Base { float z; };
struct Derived : Base { float2 y; row_major float3x2 m; };
struct Mixed { Texture2D map; SamplerState how; float g; Texture2D more[3]; };
struct Item { uint3 at; float weight[2]; Derived more; };

cbuffer First : register(b1) { float4 a = {1, 2, 3, 4}; float3x4 turn; int2 list[3]; bool yes; Derived d; Derived ds[2]; };
cbuffer Second { float b; float unused = 5; double wide; uint3 many; };
tbuffer Third { float4 rows[4]; };
Sun sun;
Lamp lamp;
Mixed mixed;
Light light, lights[2];
Texture2D plain;
Texture2DMS<float2, 4> samples;
TextureCubeArray<unorm float4> sky;
SamplerComparisonState compare;
Buffer<int3> numbers;
StructuredBuffer<Item> items;
ByteAddressBuffer raw;
RWStructuredBuffer<Item> counted;
RWTexture3D<float> volume;
RWByteAddressBuffer bytes;
AppendStructuredBuffer<float3> pushed;
ConsumeStructuredBuffer<uint> taken;

float4 classes(float4 c : COLOR) : SV_Target { return light.lit(c) + lights[1].lit(c) * mixed.g + mixed.map.Sample(mixed.how, c.xy) + mixed.more[1].Sample(mixed.how, c.xy) + d.y.xyxy * d.z + ds[1].m[1].xyxy; }

struct Out { float4 c0 : SV_Target0; uint2 c1 : SV_Target3; float z : SV_DepthLessEqual; uint cover : SV_Coverage; };
[earlydepthstencil] Out pixels(float4 p : SV_Position, linear centroid float2 at : Place, nointerpolation int3 n : Number2, uint s : SV_SampleIndex, bool f : SV_IsFrontFace) {
    Out o;
    o.c0 = plain.SampleCmp(compare, at, p.z) + samples.Load(p.xy, s).xyxy + rows[n.x & 3];
    o.c1 = numbers[n.y].xy + (f ? list[1] : 0);
    o.z = yes ? b : 0;
    o.cover = 3;
    return o;
}

[numthreads(8, 4, 2)] void compute(uint3 id : SV_DispatchThreadID, uint3 g : SV_GroupID) {
    Item i = items[id.x];
    i.at += raw.Load3(4 * id.y) + taken.Consume();
    uint n = counted.IncrementCounter();
    counted[n] = i;
    volume[id] = i.weight[id.z & 1] * (float)wide;
    bytes.InterlockedAdd(4, i.at.x, n);
    pushed.Append(i.at * g);
    GroupMemoryBarrierWithGroupSync();
}

struct Point { float4 p : SV_Position; float2 uv : UV; float clip : SV_ClipDistance0; };
struct Other { float2 uv : UV; uint which : SV_RenderTargetArrayIndex; };
[maxvertexcount(6)] [instance(2)] void points(triangle Point p[3], uint n : SV_GSInstanceID, inout PointStream<Point> one, inout PointStream<Other> two) {
    for (int i = 0; i < 3; i++) {
        one.Append(p[i]);
        one.RestartStrip();
    }
    Other o = {p[0].uv, n};
    two.Append(o);
}

struct Patch { float edges[4] : SV_TessFactor; float inside[2] : SV_InsideTessFactor; float3 more : MORE; };
Patch once(InputPatch<Point, 4> p) {
    Patch o = (Patch)b;
    o.edges[1] = p[2].uv.x;
    return o;
}
[domain("quad")] [partitioning("fractional_odd")] [outputtopology("triangle_ccw")] [outputcontrolpoints(4)] [patchconstantfunc("once")] [maxtessfactor(8)]
Point hull(InputPatch<Point, 4> p, uint i : SV_OutputControlPointID) { return p[i]; }
[domain("quad")] float4 domain(Patch c, float2 at : SV_DomainLocation, const OutputPatch<Point, 4> p) : SV_Position { return p[0].p * at.x + c.edges[1] * c.more.xyzz; }
