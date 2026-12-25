// profile vs_4_0 vs_5_0
// What types are called.
typedef struct S { uint c; int4 d; } SS;
struct S2 : S { float x; };
typedef float4 F4;
typedef float3x2 M32;
cbuffer Q { SS s[2]; dword e; unsigned int f; float1 g; vector<float, 3> h; matrix<int, 2, 3> i; vector j; matrix k; S2 l; F4 m; M32 n; struct { S inner; } o; F4 p[2]; uint2 q; float r; };
float4 main() : SV_Position { return s[1].c + e + g + h.x + i._m00 + j + k[0] + l.x + l.c + m + n._m21 + o.inner.c + p[1] + r; }
