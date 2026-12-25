// profile ps_5_0
// A warning only: dividing ints is slow.
float4 main(nointerpolation int a : A, nointerpolation int b : B) : SV_Target { return a / b; }
