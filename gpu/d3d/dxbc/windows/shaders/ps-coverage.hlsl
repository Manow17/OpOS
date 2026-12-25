// stage ps
// models 5_0 5_1
// samples 4
// Which samples are covered, and choosing them.
#include "world.hlsl"

struct Out { uint4 n : SV_Target0; uint mask : SV_Coverage; };
Out main(Pixel p, uint c : SV_Coverage) {
    Out r;
    r.n = uint4(c, countbits(c), 7, 1);
    r.mask = (uint)p.at.x + (uint)p.at.y * 2;
    return r;
}
