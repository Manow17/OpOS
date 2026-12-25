// profile cs_5_0
struct S { float3 x; int y; row_major float3x3 m; double d; bool e; };
struct T { float a; S s[2]; float b; double2 c; };
AppendStructuredBuffer<S> ap; ConsumeStructuredBuffer<S> co; RWStructuredBuffer<T> u; RWStructuredBuffer<uint> k; RWStructuredBuffer<double> d;
[numthreads(1, 2, 3)] void main(uint i : SV_GroupIndex) { ap.Append(co.Consume()); u[i].s[1].x = 1; k[k.DecrementCounter()] = 1; d[i] = u[i].c.y; }
