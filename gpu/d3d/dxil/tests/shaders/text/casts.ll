; Bits taken for another type by the operations that exist for it, and the old
; conversions of doubles. One thread a group, as WARP mixes signs of doubles.
; run cs_6_0
; groups 64 1 1
; out u0:2048
target datalayout = "e-m:e-p:32:32-i1:32-i8:32-i16:32-i32:32-i64:64-f16:32-f32:32-f64:64-n8:16:32:64"
target triple = "dxil-ms-dx"

%dx.types.Handle = type { i8* }
%dx.types.ResRet.i32 = type { i32, i32, i32, i32, i32 }
%dx.types.splitdouble = type { i32, i32 }
%raw = type { i32 }
%rw = type { i32 }

define void @main() {
entry:
  %T = call %dx.types.Handle @dx.op.createHandle(i32 57, i8 0, i32 0, i32 0, i1 false)
  %O = call %dx.types.Handle @dx.op.createHandle(i32 57, i8 1, i32 0, i32 0, i1 false)
  %i = call i32 @dx.op.threadId.i32(i32 93, i32 0)
  %at = shl i32 %i, 5
  %w.a = add i32 %at, 1024
  %w.r = call %dx.types.ResRet.i32 @dx.op.bufferLoad.i32(i32 68, %dx.types.Handle %T, i32 %w.a, i32 undef)
  %w = extractvalue %dx.types.ResRet.i32 %w.r, 0
  %lo.m = shl i32 %i, 2
  %lo.a = add i32 %lo.m, 512
  %n.r = call %dx.types.ResRet.i32 @dx.op.bufferLoad.i32(i32 68, %dx.types.Handle %T, i32 %lo.a, i32 undef)
  %n = extractvalue %dx.types.ResRet.i32 %n.r, 0
  %f = call float @dx.op.bitcastI32toF32(i32 126, i32 %n)
  %f2 = fmul float %f, 2.500000e-01
  %r0 = call i32 @dx.op.bitcastF32toI32(i32 127, float %f2)
  %d = fpext float %f to double
  %d1 = fmul double %d, 1.000000e+07
  %r1.f = call float @dx.op.legacyDoubleToFloat(i32 132, double %d1)
  %r1 = bitcast float %r1.f to i32
  %r2 = call i32 @dx.op.legacyDoubleToSInt32(i32 133, double %d1)
  %r3 = call i32 @dx.op.legacyDoubleToUInt32(i32 134, double %d1)
  %l = call i64 @dx.op.bitcastF64toI64(i32 129, double %d1)
  %l1 = add i64 %l, 1
  %e = call double @dx.op.bitcastI64toF64(i32 128, i64 %l1)
  %s = call %dx.types.splitdouble @dx.op.splitDouble.f64(i32 102, double %e)
  %r4 = extractvalue %dx.types.splitdouble %s, 0
  %r5 = extractvalue %dx.types.splitdouble %s, 1
  call void @dx.op.bufferStore.i32(i32 69, %dx.types.Handle %O, i32 %at, i32 undef, i32 %r0, i32 %r1, i32 %r2, i32 %r3, i8 15)
  %at1 = add i32 %at, 16
  call void @dx.op.bufferStore.i32(i32 69, %dx.types.Handle %O, i32 %at1, i32 undef, i32 %r4, i32 %r5, i32 %w, i32 undef, i8 7)
  ret void
}

declare i32 @dx.op.threadId.i32(i32, i32) #0
declare %dx.types.Handle @dx.op.createHandle(i32, i8, i32, i32, i1) #1
declare %dx.types.ResRet.i32 @dx.op.bufferLoad.i32(i32, %dx.types.Handle, i32, i32) #1
declare void @dx.op.bufferStore.i32(i32, %dx.types.Handle, i32, i32, i32, i32, i32, i32, i8) #2
declare float @dx.op.bitcastI32toF32(i32, i32) #0
declare i32 @dx.op.bitcastF32toI32(i32, float) #0
declare double @dx.op.bitcastI64toF64(i32, i64) #0
declare i64 @dx.op.bitcastF64toI64(i32, double) #0
declare float @dx.op.legacyDoubleToFloat(i32, double) #0
declare i32 @dx.op.legacyDoubleToSInt32(i32, double) #0
declare i32 @dx.op.legacyDoubleToUInt32(i32, double) #0
declare %dx.types.splitdouble @dx.op.splitDouble.f64(i32, double) #0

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
!9 = !{i32 0, i64 1048596, i32 4, !10}
!10 = !{i32 1, i32 1, i32 1}
