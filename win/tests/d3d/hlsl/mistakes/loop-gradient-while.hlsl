// profile ps_5_0
Texture2D t;
SamplerState s;

float4 main(float2 u : U) : SV_Target {
    float4 r = 0; while (r.x < 5) { r += t.Sample(s, u); u += 1; } return r;
}
