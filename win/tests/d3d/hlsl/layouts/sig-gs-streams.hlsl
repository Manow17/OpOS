// profile gs_5_0
// Every stream has registers of its own.
struct A { float a : A; int b : B; };
struct B { float c : C; int d : D; float e : E; float f : F; };
struct V { float a : A; float2 u : U; float4 p : SV_Position; int i : I; float w : W; };

[maxvertexcount(3)]
void main(point V q[1], uint id : SV_PrimitiveID, uint k : SV_GSInstanceID, inout PointStream<A> s, inout PointStream<B> t) {
    A a = { q[0].a, id }; B b = { q[0].w, k, 1, q[0].u.x }; s.Append(a); t.Append(b);
}
