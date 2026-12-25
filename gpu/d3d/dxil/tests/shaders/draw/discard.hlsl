// Pixels given up: by a branch, by clip, before and after a write; the depth of
// such a pixel stays.
// run 6_0 -Od | 6_6
// draw 3 1
// out target0 depth:512 u0:1024
RWByteAddressBuffer O : register(u0);
float4 vs_at(uint i) { return float4(i == 1 ? 3 : -1, i == 2 ? -3 : 1, 0.5, 1); }
float4 vs(uint i : SV_VertexID) : SV_Position { return vs_at(i); }
float4 ps(float4 p : SV_Position) : SV_Target {
    uint2 q = p.xy; uint at = (q.y * 16 + q.x) * 4, n = 0;
    if ((q.x ^ q.y) % 5 == 0) discard;
    O.Store(at, 1 + q.x); clip(float2(q.x - 2.0, 13.0 - q.y));
    [loop] for (uint k = q.x; k < 40; k += q.y + 1) { n++; if (n > 25) discard; }
    O.Store(at, 100 + n); return float4(q, n, 1);
}
