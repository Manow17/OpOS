// profile ps_5_0
min16float a = 3.5;
min16int b = -2;
min16uint c = 7;
float d = 1e-3;
float e = 0x10;
int f = -7 / 2;
uint g = 1u << 31;
float h = 3 / 2;
float i = 3 / 2.0;
bool j = 0.25;
int k = true;
float2 l = 5;
float3x3 m = 1;
struct S { int a; float2 b[2]; bool c; } s = { 1, 2, 3, 4, 5, 6 };
float n = 2.5e10f;
float o = .5;
float p = 1.#INF;
int3 q = int3(1, 2, 3) * 2;

float4 main() : SV_Target {
    return a + b + c + d + e + f + g + h + i + j + k + l.y + m._m11 + s.b[1].x + n + o + q.z;
}
