// A library with a shader of each kind that rays call.
// run lib_6_5
// only
struct P { float4 c; }; struct A { float2 b; }; struct D { uint x; };
RaytracingAccelerationStructure S : register(t0); RWTexture2D<float4> O : register(u4);
[shader("raygeneration")] void gen() {
    RayDesc r; r.Origin = float3(DispatchRaysIndex().xy, 0) / DispatchRaysDimensions(); r.Direction = float3(0, 0, 1); r.TMin = 0; r.TMax = 100; P p = {float4(0, 0, 0, 0)}; TraceRay(S, RAY_FLAG_NONE, 0xff, 0, 1, 0, r, p); D d = {1}; CallShader(0, d); O[DispatchRaysIndex().xy] = p.c + d.x;
}
[shader("miss")] void miss(inout P p) { p.c = float4(WorldRayDirection(), RayTMin()); }
[shader("closesthit")] void hit(inout P p, A a) { p.c = float4(a.b, InstanceID() + InstanceIndex() + PrimitiveIndex() + HitKind() + RayFlags() + GeometryIndex(), RayTCurrent()); p.c.xyz += mul(ObjectToWorld3x4(), float4(ObjectRayOrigin(), 1)) + mul(WorldToObject3x4(), float4(WorldRayOrigin() + ObjectRayDirection(), 0)); }
[shader("anyhit")] void any(inout P p, A a) { if (a.b.x > 0.5) IgnoreHit(); if (a.b.y > 0.5) AcceptHitAndEndSearch(); p.c.w += 1; }
[shader("intersection")] void cross() { A a = {float2(0, 1)}; ReportHit(1.0, 3, a); }
[shader("callable")] void call(inout D d) { d.x *= 2; }
