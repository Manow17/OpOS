// profile ds_5_0
// fxc says nothing to this.
struct V { float4 p : P; };
struct K { float e[3] : SV_TessFactor; float i : SV_InsideTessFactor; };

[domain("tri")]
float4 main(K k, float2 l : SV_DomainLocation, const OutputPatch<V, 3> v) : SV_Position {
    return v[0].p * l.x;
}
