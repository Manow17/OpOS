// profile ps_4_0
// fxc says nothing to this.
float4 main(nointerpolation uint a : A) : SV_Target { return countbits(a); }
