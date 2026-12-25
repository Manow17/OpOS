// profile gs_4_0 gs_5_0
struct A { float a : A; float2 b : B; }; struct B { float2 a : C; float d : D; nointerpolation int e : E; };
[maxvertexcount(1)] void main(lineadj A a[4], lineadj B b[4], uint id : SV_PrimitiveID, inout PointStream<A> s) { A x = a[3]; x.a += b[id & 3].d; s.Append(x); }
