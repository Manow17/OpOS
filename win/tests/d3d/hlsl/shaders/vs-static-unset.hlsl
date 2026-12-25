// stage vs
// models 4_0 5_0
// Static variables without a value are 0, also arrays, structures and those of functions.
#include "world.hlsl"

struct Deep { float2 a; int b[3]; bool c; float2x2 m; };
static Deep whole;
static float4 row[3];
static uint counted;

uint next(uint by) {
    static uint own;
    own += by;
    counted++;
    return own;
}

struct Out { float4 p : SV_Position; float4 a : A; nointerpolation uint4 n : N; };

Out main(Vertex v, uint id : SV_VertexID) {
    Out r;
    r.p = row[id % 3] + v.p;
    row[1].y = 2;
    r.a = float4(whole.a, whole.m[1]) + row[(id + 1) % 3] + row[id % 3];
    whole.b[1] += 7;
    r.n = uint4(next(id) + next(3), counted, whole.b[1], whole.c);
    return r;
}
