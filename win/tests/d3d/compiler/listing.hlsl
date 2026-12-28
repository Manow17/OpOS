// A little of everything a listing writes in its own way: numbers that may be
// anything, exact ones, large ones, and lines inside lines.
cbuffer Numbers : register(b2) {
    float4 a = {1, -2.5, 1e20, 0};
    int4 b = {1, -2, 10000, 0x7fffffff};
    struct { float2 c; struct { int d[2]; } e; } f;
    float unread;
};
Texture2D t : register(t3);
SamplerState s;
RWByteAddressBuffer o : register(u4);
static const float4 table[3] = {{1, 0.5, 0, -1}, {0, 0, 1e-3, 7}, {asfloat(9999), asfloat(10001), asfloat(0x7fc00000), 3}};
struct Out { float4 x : SV_Target0; int4 y : SV_Target1; float z : SV_Depth; };

Out shader(float4 at : SV_Position, uint n : Number, min16float m : Least) {
    Out r;
    r.x = t.Sample(s, at.xy * float2(0.125, -1e6)) + table[n & 3] + m;
    r.y = b * int4(9999, 10000, 10001, -10001) + f.e.d[n & 1];
    r.z = f.c.x;
    precise float p = a.x * a.y + a.z;
    [branch] switch (n) {
    case 1: r.x.y = p; break;
    case 70000:
        [loop] for (uint i = 0; i < n; i++) { if (o.Load(4 * i) == 5) break; o.Store(4 * i, 3 + i); }
        break;
    default: r.y = int4(1, 0x3f800000, -1, 0x80000000); r.x = float4(0, 2, 1e-5, 0); break;
    }
    return r;
}
