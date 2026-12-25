// profile cs_5_0
// fxc says nothing to this.
groupshared float a = 1; RWBuffer<float> o; [numthreads(1, 1, 1)] void main() { o[0] = a; }
