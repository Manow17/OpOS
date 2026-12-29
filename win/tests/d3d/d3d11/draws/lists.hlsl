#include "drawing.hlsli"

RWByteAddressBuffer sum : register(u0);
[numthreads(1, 1, 1)] void bump() { sum.Store(0, sum.Load(0) * 3 + 1); }
