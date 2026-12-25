// profile ps_5_0
// fxc says nothing to this.
float4 main(float a : A) : SV_Target { return a; } float4 main(float2 a : A) : SV_Target { return a.x; }
