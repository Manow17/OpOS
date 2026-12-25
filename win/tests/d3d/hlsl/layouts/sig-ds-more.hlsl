// profile ds_5_0
// A plain input of a domain shader is a patch constant.
struct K { float e[4] : SV_TessFactor; float i[2] : SV_InsideTessFactor; float x : X; };
struct C { float2 a : A; float b : B; };

[domain("quad")]
float4 main(K k, float y : Y, float2 l : SV_DomainLocation, uint id : SV_PrimitiveID, const OutputPatch<C, 32> c, out float q : Q) : SV_Position {
    q = y; return k.x + k.e[1] + k.i[1] + id + c[31].b + l.x;
}
