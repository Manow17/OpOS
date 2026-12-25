// profile gs_5_0
struct V { float4 p : SV_Position; };
struct O { float2 a : A; };

[maxvertexcount(3)]
void main(point V v[1], inout PointStream<O> s) { s.Append(v[0]); }
