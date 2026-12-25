// profile cs_5_0
// fxc says nothing to this.
RWTexture2D<float4> t; [numthreads(8, 1, 1)] void main(uint2 i : SV_DispatchThreadID) { t[i] = t[i] * 2; }
