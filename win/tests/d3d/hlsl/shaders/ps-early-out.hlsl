// stage ps
// models 4_0 4_1 5_0 5_1
// Returns in the middle of main, with structs and with values.
#include "world.hlsl"

struct Out { float4 a : SV_Target0; int4 b : SV_Target1; };
Out make(float4 a, int4 b) { Out o; o.a = a; o.b = b; return o; }

Out main(Pixel p) {
    int2 k = p.at.xy; if (k.x == 0) return make(1, 2); for (int j = 0; j < 5; j++) if (j * j == k.x) return make(f[j], j);
    Out o = make(k.xyxy, -k.xxyy); if (k.y > 4) return o; o.b.x = 99; return o;
}
