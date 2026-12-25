// profile ps_5_0
// fxc says nothing to this.
cbuffer B { RWBuffer<float> b; float a; }; float4 main() : SV_Target { return a; }
