// profile ps_5_0
// fxc says nothing to this.
Texture2D t;
SamplerState s;

float4 main(float2 u : U, nointerpolation uint n : N) : SV_Target {
    float4 r = 0; [loop] for (uint i = 0; i < n; i++) r += t.Sample(s, u * i); return r;
}
