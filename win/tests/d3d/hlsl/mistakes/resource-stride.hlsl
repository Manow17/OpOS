// profile ps_5_0
struct S { float a[600]; }; StructuredBuffer<S> b; float4 main() : SV_Target { return b[0].a[1]; }
