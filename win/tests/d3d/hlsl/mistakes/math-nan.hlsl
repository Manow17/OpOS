// profile ps_5_0
// fxc says nothing to this.
float4 main(float a : A) : SV_Target { return isnan(a) ? 1 : 0; }
