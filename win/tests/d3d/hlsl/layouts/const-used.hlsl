// profile ps_5_0
// What is used: whole variables, only by what is left of the code.
cbuffer B { float4 a[2]; float4x4 m; struct { float p; float q; } s; float u; float v; float arr[4]; float w; float4 x; };
static const bool no = false;
float4 main() : SV_Target {
    float dead = w;
    if (no) return x;
    return a[1].x + m[2].y + s.q + arr[2];
}
