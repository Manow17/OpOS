// profile vs_5_0
// The value first, then the parameters that come out.
struct O { float a : A; float b : B; };
O main(out float c : C, inout float d : D, out float4 p : SV_Position, float e : E, uint i : SV_InstanceID) { O o; o.a = e; o.b = i; c = 1; d += 1; p = 0; return o; }
