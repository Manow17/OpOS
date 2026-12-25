// Which samples of a pixel a triangle covers, and to say so oneself.
// run 6_0 -O0
// draw 3 1
// samples 4
// out u0:3072
RWByteAddressBuffer O : register(u0);
float4 vs(uint i : SV_VertexID) : SV_Position { return float4(i == 1 ? 0.83 : -0.91, i == 2 ? -0.77 : 0.89, 0.5, 1); }
float4 ps(float4 p : SV_Position, uint c : SV_Coverage, out uint o : SV_Coverage) : SV_Target {
    uint2 q = p.xy; float2 s = GetRenderTargetSamplePosition(q.x & 3); O.Store4((q.y * 16 + q.x) * 16, uint4(c, GetRenderTargetSampleCount(), asuint(s))); o = c & 5; return 1;
}
