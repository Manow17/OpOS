// profile ps_5_0
// What has registers, what has none, and what must be last.
float4 main(float a : A, uint ic : SV_Coverage, uint k : SV_PrimitiveID, nointerpolation float2 b : B, uint vp : SV_ViewportArrayIndex, uint rt : SV_RenderTargetArrayIndex, int c : C, bool f : SV_IsFrontFace, uint s : SV_SampleIndex) : SV_Target {
    return ic + a + k + b.y + vp + rt + c + f + s;
}
