// profile cs_5_0
typedef float3 F; struct Base { int a; }; struct S : Base { F f; }; typedef S SS;
StructuredBuffer<F> f; StructuredBuffer<SS> s; RWStructuredBuffer<float2x3> m; RWStructuredBuffer<float> o : register(u4);
[numthreads(1, 1, 1)] void main() { m[0] = f[1].x; o[0] = s[1].f.y + s[1].a; }
