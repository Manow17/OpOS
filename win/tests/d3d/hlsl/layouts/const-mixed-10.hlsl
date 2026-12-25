// profile ps_5_0
// Anything behind anything, as chance has it.
struct S6 { row_major float1x3 m2[2]; bool m3; int m4; float1 m5; };
struct S7 { S6 m1[1]; };
cbuffer B {
    S7 m0;
    float3 m8;
    bool3 m9;
    row_major uint2x4 m10;
    float1x3 m11[2];
    float4 m12[1];
    bool4x3 m13;
    uint m14;
};
float4 main() : SV_Target { return (float)m8.x + (float)m10._m00 + (float)m12[0].x + (float)m14; }
