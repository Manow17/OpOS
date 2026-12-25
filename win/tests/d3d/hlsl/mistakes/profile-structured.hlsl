// profile ps_4_0
// fxc says nothing to this.
StructuredBuffer<float4> b; float4 main() : SV_Target { return b[0]; }
