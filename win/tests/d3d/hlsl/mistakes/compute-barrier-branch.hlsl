// profile cs_5_0
// fxc says nothing to this.
RWBuffer<float> o;

[numthreads(8, 1, 1)]
void main(uint i : SV_GroupIndex) { if (i > 2) GroupMemoryBarrierWithGroupSync(); o[i] = 1; }
