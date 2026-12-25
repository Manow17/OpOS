// profile ps_5_0
// The parts of effect files are passed over.
float4 main() : SV_Target { return 1; } technique T { pass P { PixelShader = compile ps_5_0 main(); } }
