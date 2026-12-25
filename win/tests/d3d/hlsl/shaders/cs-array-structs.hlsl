// stage cs
// models 4_0 4_1 5_0 5_1
// Arrays in structs in arrays.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

struct In { int a[3]; float2 b; };
struct Out1 { In in_[2]; float c[2][2]; };

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; Out1 q[2]; uint j, k;
    for (j = 0; j < 2; j++) {
        for (k = 0; k < 2; k++) {
            q[j].in_[k].a[0] = j; q[j].in_[k].a[1] = k; q[j].in_[k].a[2] = i; q[j].in_[k].b = f[j * 2 + k].xy; q[j].c[k][0] = j + k; q[j].c[k][1] = i;
        }
    }
    uint x = i & 1, y = (i >> 1) & 1, z = i % 3; PUT(int4(q[x].in_[y].a[z], q[0].in_[x].a[1], q[y].in_[1].a[0], q[1].in_[0].a[z]))
    PUT(float4(q[x].in_[y].b, q[1].in_[1].b)) PUT(float4(q[x].c[y][0], q[y].c[x][x], q[1].c[1][0], 0))
    q[x].in_[y].a[z] = 77; q[y].in_[x].b.y = 78; q[x].c[x][y] = 79; PUT(int4(q[0].in_[0].a[0], q[0].in_[0].a[1], q[0].in_[0].a[2], q[0].in_[1].a[2]))
    PUT(int4(q[1].in_[0].a[0], q[1].in_[1].a[1], q[1].in_[0].a[2], q[1].in_[1].a[2])) PUT(float4(q[0].in_[0].b, q[1].in_[0].b))
    PUT(float4(q[0].in_[1].b, q[1].in_[1].b)) PUT(float4(q[0].c[0][1], q[0].c[0][0], q[1].c[1][0], q[1].c[1][1]))
    q[0] = q[1]; PUT(int4(q[0].in_[0].a[0], q[0].in_[1].a[1], q[0].in_[x].a[z], 0))
    q[1].in_[x] = q[0].in_[1 - x]; PUT(int4(q[1].in_[0].a[1], q[1].in_[1].a[1], q[1].in_[x].a[2], 0))
}
