// A compute shader that follows a ray itself (6.5), asking all there is to ask.
// run cs_6_5
// only
RaytracingAccelerationStructure S : register(t0); RWByteAddressBuffer O : register(u0);

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    RayDesc r = {float3(i, 0, 0), 0.01, float3(0, 0, 1), 100}; RayQuery<RAY_FLAG_CULL_NON_OPAQUE> q; q.TraceRayInline(S, RAY_FLAG_NONE, 0xff, r); float4 f = 0; uint n = 0;
    while (q.Proceed()) {
        if (q.CandidateType() == CANDIDATE_NON_OPAQUE_TRIANGLE) { f.xy += q.CandidateTriangleBarycentrics(); f.z += q.CandidateTriangleRayT(); n += q.CandidateTriangleFrontFace(); q.CommitNonOpaqueTriangleHit(); }
        else { n += q.CandidateProceduralPrimitiveNonOpaque(); q.CommitProceduralPrimitiveHit(5); }
        n += q.CandidateInstanceIndex() + q.CandidateInstanceID() + q.CandidateGeometryIndex() + q.CandidatePrimitiveIndex() + q.CandidateInstanceContributionToHitGroupIndex(); f.xyz += q.CandidateObjectRayOrigin() + q.CandidateObjectRayDirection() + mul(q.CandidateObjectToWorld3x4(), f) + mul(q.CandidateWorldToObject3x4(), f); if (n > 100) q.Abort();
    }
    if (q.CommittedStatus() == COMMITTED_TRIANGLE_HIT) { f.xy += q.CommittedTriangleBarycentrics(); n += q.CommittedTriangleFrontFace(); }
    n += q.CommittedInstanceIndex() + q.CommittedInstanceID() + q.CommittedGeometryIndex() + q.CommittedPrimitiveIndex() + q.CommittedInstanceContributionToHitGroupIndex() + q.RayFlags(); f.w += q.CommittedRayT() + q.RayTMin();
    f.xyz += q.CommittedObjectRayOrigin() + q.CommittedObjectRayDirection() + mul(q.CommittedObjectToWorld3x4(), f) + mul(q.CommittedWorldToObject3x4(), f) + q.WorldRayOrigin() + q.WorldRayDirection(); O.Store4(i * 32, asuint(f)); O.Store(i * 32 + 16, n);
}
