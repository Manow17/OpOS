// A pixel shader that notes which parts of a texture it would have needed.
// run 6_5
// only
// draw 3 1
Texture2D<float4> B : register(t7); SamplerState S : register(s0); FeedbackTexture2D<SAMPLER_FEEDBACK_MIN_MIP> F : register(u12); FeedbackTexture2DArray<SAMPLER_FEEDBACK_MIP_REGION_USED> G : register(u13); Texture2DArray<float4> BA : register(t8);
float4 vs(uint i : SV_VertexID) : SV_Position { return float4(i == 1 ? 3 : -1, i == 2 ? -3 : 1, 0.5, 1); }
float4 ps(float4 p : SV_Position) : SV_Target { float2 u = p.xy / 16; F.WriteSamplerFeedback(B, S, u); F.WriteSamplerFeedbackBias(B, S, u, 1); F.WriteSamplerFeedbackLevel(B, S, u, 2); G.WriteSamplerFeedbackGrad(BA, S, float3(u, 1), 0.5, 0.25); return 0; }
