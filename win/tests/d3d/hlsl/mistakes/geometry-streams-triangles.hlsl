// profile gs_5_0
struct V { float4 p : SV_Position; };

[maxvertexcount(3)]
void main(point V v[1], inout TriangleStream<V> s, inout TriangleStream<V> t) {
    s.Append(v[0]); t.Append(v[0]);
}
