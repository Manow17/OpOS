; Registers of a thread by number, as code made from the old bytecode has them.
; run cs_6_0
; groups 1 1 1
; out u0:1024
target datalayout = "e-m:e-p:32:32-i1:32-i8:32-i16:32-i32:32-i64:64-f16:32-f32:32-f64:64-n8:16:32:64"
target triple = "dxil-ms-dx"

%dx.types.Handle = type { i8* }
%raw = type { i32 }
%rw = type { i32 }

define void @main() {
entry:
  %T = call %dx.types.Handle @dx.op.createHandle(i32 57, i8 0, i32 0, i32 0, i1 false)
  %O = call %dx.types.Handle @dx.op.createHandle(i32 57, i8 1, i32 0, i32 0, i1 false)
  %i = call i32 @dx.op.threadId.i32(i32 93, i32 0)
  %x = and i32 %i, 7
  %k0 = mul i32 %i, 3
  %r0 = add i32 %x, 0
  %s0 = and i32 %r0, 7
  call void @dx.op.tempRegStore.i32(i32 1, i32 %s0, i32 %k0)
  %k1 = mul i32 %i, 10
  %r1 = add i32 %x, 1
  %s1 = and i32 %r1, 7
  call void @dx.op.tempRegStore.i32(i32 1, i32 %s1, i32 %k1)
  %k2 = mul i32 %i, 17
  %r2 = add i32 %x, 2
  %s2 = and i32 %r2, 7
  call void @dx.op.tempRegStore.i32(i32 1, i32 %s2, i32 %k2)
  %k3 = mul i32 %i, 24
  %r3 = add i32 %x, 3
  %s3 = and i32 %r3, 7
  call void @dx.op.tempRegStore.i32(i32 1, i32 %s3, i32 %k3)
  %k4 = mul i32 %i, 31
  %r4 = add i32 %x, 4
  %s4 = and i32 %r4, 7
  call void @dx.op.tempRegStore.i32(i32 1, i32 %s4, i32 %k4)
  %k5 = mul i32 %i, 38
  %r5 = add i32 %x, 5
  %s5 = and i32 %r5, 7
  call void @dx.op.tempRegStore.i32(i32 1, i32 %s5, i32 %k5)
  %k6 = mul i32 %i, 45
  %r6 = add i32 %x, 6
  %s6 = and i32 %r6, 7
  call void @dx.op.tempRegStore.i32(i32 1, i32 %s6, i32 %k6)
  %k7 = mul i32 %i, 52
  %r7 = add i32 %x, 7
  %s7 = and i32 %r7, 7
  call void @dx.op.tempRegStore.i32(i32 1, i32 %s7, i32 %k7)
  %f = uitofp i32 %i to float
  call void @dx.op.tempRegStore.f32(i32 1, i32 9, float %f)
  %g = call float @dx.op.tempRegLoad.f32(i32 0, i32 9)
  %h = fmul float %g, 5.000000e-01
  %n = bitcast float %h to i32
  call void @dx.op.tempRegStore.i32(i32 1, i32 3, i32 -5)
  %l0 = call i32 @dx.op.tempRegLoad.i32(i32 0, i32 0)
  %l3 = call i32 @dx.op.tempRegLoad.i32(i32 0, i32 3)
  %y = lshr i32 %i, 3
  %l = call i32 @dx.op.tempRegLoad.i32(i32 0, i32 %y)
  %at = shl i32 %i, 4
  call void @dx.op.bufferStore.i32(i32 69, %dx.types.Handle %O, i32 %at, i32 undef, i32 %l0, i32 %l3, i32 %l, i32 %n, i8 15)
  ret void
}

declare i32 @dx.op.threadId.i32(i32, i32) #0
declare %dx.types.Handle @dx.op.createHandle(i32, i8, i32, i32, i1) #1
declare void @dx.op.bufferStore.i32(i32, %dx.types.Handle, i32, i32, i32, i32, i32, i32, i8) #2
declare i32 @dx.op.tempRegLoad.i32(i32, i32) #1
declare void @dx.op.tempRegStore.i32(i32, i32, i32) #2
declare float @dx.op.tempRegLoad.f32(i32, i32) #1
declare void @dx.op.tempRegStore.f32(i32, i32, float) #2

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
