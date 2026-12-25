// profile gs_5_0
struct V { float4 p : SV_Position; }; [maxvertexcount(3)] void main(point V v[1], PointStream<V> s) { s.Append(v[0]); }
