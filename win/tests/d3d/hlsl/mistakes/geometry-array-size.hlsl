// profile gs_5_0
struct V { float4 p : SV_Position; };

[maxvertexcount(3)]
void main(triangle V v[2], inout PointStream<V> s) { s.Append(v[0]); }
