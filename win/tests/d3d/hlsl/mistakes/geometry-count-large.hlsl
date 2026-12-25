// profile gs_5_0
struct V { float4 p : SV_Position; };

[maxvertexcount(1025)]
void main(point V v[1], inout PointStream<V> s) { s.Append(v[0]); }
