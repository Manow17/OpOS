// profile cs_5_0
// Nothing is rounded up in a structured buffer.
struct A { float a; float3 b; float2 c[3]; float d; };
struct B { A a; float1x3 m; row_major float3x2 n; A c[2]; min16float2 e; min16int f; };
StructuredBuffer<B> s; RWStructuredBuffer<A> u;
[numthreads(1, 1, 1)] void main(uint i : SV_GroupIndex) { A a = s[i].c[1]; a.d += s[i].m._m02 + s[i].n._m21 + s[i].f; u[i] = a; }
