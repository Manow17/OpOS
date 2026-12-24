// What every shader here may use. Each is written by hand after the one of
// the same name in gpu/scenes/shaders, and says the same in Microsoft's
// language. shaders/src/code.rs has the rules for registers.
cbuffer Root : register(b0) { uint4 root_[20]; };
cbuffer Extra : register(b1) {
    uint4 swizzles[4]; // of the views 0 to 3
    uint4 turned; // a bit for each viewport from far to near
};
uint word(uint n) { return root_[n / 4][n % 4]; }
float real(uint n) { return asfloat(word(n)); }
float4 reals(uint n) { return float4(real(n), real(n + 1), real(n + 2), real(n + 3)); }
// `n` bits of `a` from bit `from` on, as 0 to 1.
float bits(uint a, uint from, uint n) { return float(a >> from & (1u << n) - 1) / float((1u << n) - 1); }
// Direct3D 11's views have no swizzle: 0 to 3 a channel, 4 zero, 5 one.
float4 swizzled(uint view, float4 v) {
    float o[6] = {v.x, v.y, v.z, v.w, 0, 1};
    uint4 s = swizzles[view];
    return float4(o[s.x], o[s.y], o[s.z], o[s.w]);
}
uint4 swizzled_u(uint view, uint4 v) {
    uint o[6] = {v.x, v.y, v.z, v.w, 0, 1};
    uint4 s = swizzles[view];
    return uint4(o[s.x], o[s.y], o[s.z], o[s.w]);
}
struct Uv { float4 at : SV_Position; float2 uv : A; };
struct Color { float4 at : SV_Position; float4 c : A; };
struct Layered { float4 at : SV_Position; float2 uv : A; uint n : SV_RenderTargetArrayIndex; };
struct Ported { float4 at : SV_Position; float2 uv : A; uint n : SV_ViewportArrayIndex; };
struct Ways {
    float4 at : SV_Position;
    nointerpolation float2 flat_ : A;
    linear float2 smooth : B;
    noperspective float2 plain : C;
    centroid linear float2 centre : D;
    centroid noperspective float2 plain_centre : E;
    sample linear float2 each : F;
    sample noperspective float2 plain_each : G;
};
int2 pixel(float4 at) { return int2(at.xy) - int2(word(4), word(5)); }
SamplerState sampler0 : register(s0);
SamplerComparisonState comparing : register(s0);
