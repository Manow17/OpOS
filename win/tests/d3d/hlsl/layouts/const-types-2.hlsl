// profile cs_5_0
// Buffers of a compute shader, one of them a big table.
struct Light { float3 at; float reach; float3 color; uint kind; };
cbuffer Frame : register(b3) { Light lights[16]; uint count; float2 size; row_major float4x4 view; };
cbuffer Draw { uint first; uint last; };
RWBuffer<float> o;
[numthreads(4, 2, 1)] void main(uint i : SV_DispatchThreadID) { float r = 0; for (uint k = first; k < count; k++) r += lights[k].reach * size.y; o[i] = r + view._m23; }
