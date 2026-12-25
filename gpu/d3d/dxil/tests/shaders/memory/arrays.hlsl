// Arrays of a thread's own, written and read by numbers known only at run time.
// run cs_6_0 -Od | cs_6_6
// out u0:1024
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);
struct Thing { float2 a; int b[3]; };

[numthreads(64, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    float f[8]; int n[4][3]; Thing t[4]; uint k;
    [loop] for (k = 0; k < 8; k++) f[k ^ (i & 7)] = asfloat(T.Load(512 + (i + k) * 4));
    [loop] for (k = 0; k < 12; k++) n[k / 3][k % 3] = 0;
    [loop] for (k = 0; k < 20; k++) { uint w = T.Load(1024 + (i + k) * 4); n[w & 3][(w >> 8) % 3] += w >> 20; }
    [loop] for (k = 0; k < 4; k++) { t[k].a = float2(k, i); t[k].b[0] = k * i; t[k].b[1] = i; t[k].b[2] = -1; }
    t[i & 3].b[i % 3] = 1000; t[(i >> 2) & 3].a.y = 0.5;
    O.Store4(i * 16, uint4(asuint(f[3]) ^ asuint(f[i >> 3]), n[i & 3][i % 3], t[i >> 4].b[(i + 1) % 3], asuint(t[i & 3].a.x + t[i & 3].a.y)));
}
