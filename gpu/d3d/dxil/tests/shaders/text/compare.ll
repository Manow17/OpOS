; Fourteen comparisons of floats, a bit each, all of whole numbers, and
; IsNormal.
; run cs_6_0
; groups 2 1 1
; out u0:2048
target datalayout = "e-m:e-p:32:32-i1:32-i8:32-i16:32-i32:32-i64:64-f16:32-f32:32-f64:64-n8:16:32:64"
target triple = "dxil-ms-dx"

%dx.types.Handle = type { i8* }
%dx.types.ResRet.i32 = type { i32, i32, i32, i32, i32 }
%raw = type { i32 }
%rw = type { i32 }

define void @main() {
entry:
  %T = call %dx.types.Handle @dx.op.createHandle(i32 57, i8 0, i32 0, i32 0, i1 false)
  %O = call %dx.types.Handle @dx.op.createHandle(i32 57, i8 1, i32 0, i32 0, i1 false)
  %i = call i32 @dx.op.threadId.i32(i32 93, i32 0)
  %j = and i32 %i, 31
  %am = shl i32 %j, 2
  %a.r = call %dx.types.ResRet.i32 @dx.op.bufferLoad.i32(i32 68, %dx.types.Handle %T, i32 %am, i32 undef)
  %a = extractvalue %dx.types.ResRet.i32 %a.r, 0
  %b1 = mul i32 %i, 11
  %b2 = lshr i32 %i, 5
  %b3 = mul i32 %b2, 5
  %b4 = add i32 %b1, %b3
  %b5 = and i32 %b4, 31
  %bm = shl i32 %b5, 2
  %b.r = call %dx.types.ResRet.i32 @dx.op.bufferLoad.i32(i32 68, %dx.types.Handle %T, i32 %bm, i32 undef)
  %b = extractvalue %dx.types.ResRet.i32 %b.r, 0
  %a.e = and i32 %a, 2139095040
  %a.d = icmp eq i32 %a.e, 0
  %a.z = and i32 %a, -2147483648
  %a.n = select i1 %a.d, i32 %a.z, i32 %a
  %a.f = bitcast i32 %a.n to float
  %b.e = and i32 %b, 2139095040
  %b.d = icmp eq i32 %b.e, 0
  %b.z = and i32 %b, -2147483648
  %b.n = select i1 %b.d, i32 %b.z, i32 %b
  %b.f = bitcast i32 %b.n to float
  %c0 = fcmp oeq float %a.f, %b.f
  %z0 = zext i1 %c0 to i32
  %h0 = shl i32 %z0, 0
  %o0 = or i32 0, %h0
  %c1 = fcmp ogt float %a.f, %b.f
  %z1 = zext i1 %c1 to i32
  %h1 = shl i32 %z1, 1
  %o1 = or i32 %o0, %h1
  %c2 = fcmp oge float %a.f, %b.f
  %z2 = zext i1 %c2 to i32
  %h2 = shl i32 %z2, 2
  %o2 = or i32 %o1, %h2
  %c3 = fcmp olt float %a.f, %b.f
  %z3 = zext i1 %c3 to i32
  %h3 = shl i32 %z3, 3
  %o3 = or i32 %o2, %h3
  %c4 = fcmp ole float %a.f, %b.f
  %z4 = zext i1 %c4 to i32
  %h4 = shl i32 %z4, 4
  %o4 = or i32 %o3, %h4
  %c5 = fcmp one float %a.f, %b.f
  %z5 = zext i1 %c5 to i32
  %h5 = shl i32 %z5, 5
  %o5 = or i32 %o4, %h5
  %c6 = fcmp ord float %a.f, %b.f
  %z6 = zext i1 %c6 to i32
  %h6 = shl i32 %z6, 6
  %o6 = or i32 %o5, %h6
  %c7 = fcmp uno float %a.f, %b.f
  %z7 = zext i1 %c7 to i32
  %h7 = shl i32 %z7, 7
  %o7 = or i32 %o6, %h7
  %c8 = fcmp ueq float %a.f, %b.f
  %z8 = zext i1 %c8 to i32
  %h8 = shl i32 %z8, 8
  %o8 = or i32 %o7, %h8
  %c9 = fcmp ugt float %a.f, %b.f
  %z9 = zext i1 %c9 to i32
  %h9 = shl i32 %z9, 9
  %o9 = or i32 %o8, %h9
  %c10 = fcmp uge float %a.f, %b.f
  %z10 = zext i1 %c10 to i32
  %h10 = shl i32 %z10, 10
  %o10 = or i32 %o9, %h10
  %c11 = fcmp ult float %a.f, %b.f
  %z11 = zext i1 %c11 to i32
  %h11 = shl i32 %z11, 11
  %o11 = or i32 %o10, %h11
  %c12 = fcmp ule float %a.f, %b.f
  %z12 = zext i1 %c12 to i32
  %h12 = shl i32 %z12, 12
  %o12 = or i32 %o11, %h12
  %c13 = fcmp une float %a.f, %b.f
  %z13 = zext i1 %c13 to i32
  %h13 = shl i32 %z13, 13
  %o13 = or i32 %o12, %h13
  %ic0 = icmp eq i32 %a, %b
  %iz0 = zext i1 %ic0 to i32
  %ih0 = shl i32 %iz0, 0
  %io0 = or i32 0, %ih0
  %ic1 = icmp ne i32 %a, %b
  %iz1 = zext i1 %ic1 to i32
  %ih1 = shl i32 %iz1, 1
  %io1 = or i32 %io0, %ih1
  %ic2 = icmp ugt i32 %a, %b
  %iz2 = zext i1 %ic2 to i32
  %ih2 = shl i32 %iz2, 2
  %io2 = or i32 %io1, %ih2
  %ic3 = icmp uge i32 %a, %b
  %iz3 = zext i1 %ic3 to i32
  %ih3 = shl i32 %iz3, 3
  %io3 = or i32 %io2, %ih3
  %ic4 = icmp ult i32 %a, %b
  %iz4 = zext i1 %ic4 to i32
  %ih4 = shl i32 %iz4, 4
  %io4 = or i32 %io3, %ih4
  %ic5 = icmp ule i32 %a, %b
  %iz5 = zext i1 %ic5 to i32
  %ih5 = shl i32 %iz5, 5
  %io5 = or i32 %io4, %ih5
  %ic6 = icmp sgt i32 %a, %b
  %iz6 = zext i1 %ic6 to i32
  %ih6 = shl i32 %iz6, 6
  %io6 = or i32 %io5, %ih6
  %ic7 = icmp sge i32 %a, %b
  %iz7 = zext i1 %ic7 to i32
  %ih7 = shl i32 %iz7, 7
  %io7 = or i32 %io6, %ih7
  %ic8 = icmp slt i32 %a, %b
  %iz8 = zext i1 %ic8 to i32
  %ih8 = shl i32 %iz8, 8
  %io8 = or i32 %io7, %ih8
  %ic9 = icmp sle i32 %a, %b
  %iz9 = zext i1 %ic9 to i32
  %ih9 = shl i32 %iz9, 9
  %io9 = or i32 %io8, %ih9
  %n0 = call i1 @dx.op.isSpecialFloat.f32(i32 11, float %a.f)
  %n1 = sext i1 %n0 to i32
  %at = shl i32 %i, 4
  call void @dx.op.bufferStore.i32(i32 69, %dx.types.Handle %O, i32 %at, i32 undef, i32 %o13, i32 %io9, i32 %n1, i32 %a, i8 15)
  ret void
}

declare i32 @dx.op.threadId.i32(i32, i32) #0
declare %dx.types.Handle @dx.op.createHandle(i32, i8, i32, i32, i1) #1
declare %dx.types.ResRet.i32 @dx.op.bufferLoad.i32(i32, %dx.types.Handle, i32, i32) #1
declare void @dx.op.bufferStore.i32(i32, %dx.types.Handle, i32, i32, i32, i32, i32, i32, i8) #2
declare i1 @dx.op.isSpecialFloat.f32(i32, float) #0

attributes #0 = { nounwind readnone }
attributes #1 = { nounwind readonly }
attributes #2 = { nounwind }

!dx.version = !{!0}
!dx.valver = !{!1}
!dx.shaderModel = !{!2}
!dx.resources = !{!3}
!dx.entryPoints = !{!8}
!0 = !{i32 1, i32 0}
!1 = !{i32 1, i32 8}
!2 = !{!"cs", i32 6, i32 0}
!3 = !{!4, !5, null, null}
!4 = !{!6}
!5 = !{!7}
!6 = !{i32 0, %raw* undef, !"", i32 0, i32 0, i32 1, i32 11, i32 0, null}
!7 = !{i32 0, %rw* undef, !"", i32 0, i32 0, i32 1, i32 11, i1 false, i1 false, i1 false, null}
!8 = !{void ()* @main, !"main", null, !3, !9}
!9 = !{i32 0, i64 16, i32 4, !10}
!10 = !{i32 64, i32 1, i32 1}
