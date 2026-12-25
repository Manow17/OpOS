// profile gs_5_0
struct A { float a[2] : A; float2 b : B; };
[instance(5)] [maxvertexcount(7)] void main(triangleadj A a[6], uint k : SV_GSInstanceID, inout TriangleStream<A> s) { for (uint i = 0; i < 6; i++) s.Append(a[(i + k) % 6]); }
