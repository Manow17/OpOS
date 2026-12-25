; Quotients and rests of the edges in pairs, and the rest of floats that are
; whole numbers.
; run cs_6_0
; groups 2 1 1
; out u0:4096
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
  %b.1 = mul i32 %i, 5
  %b.2 = udiv i32 %i, 24
  %b.3 = mul i32 %b.2, 3
  %b.4 = add i32 %b.1, %b.3
  %a.k = urem i32 %i, 24
  %a.m = shl i32 %a.k, 2
  %a.a = add i32 %a.m, 256
  %a.r = call %dx.types.ResRet.i32 @dx.op.bufferLoad.i32(i32 68, %dx.types.Handle %T, i32 %a.a, i32 undef)
  %a = extractvalue %dx.types.ResRet.i32 %a.r, 0
  %b.k = urem i32 %b.4, 24
  %b.m = shl i32 %b.k, 2
  %b.a = add i32 %b.m, 256
  %b.r = call %dx.types.ResRet.i32 @dx.op.bufferLoad.i32(i32 68, %dx.types.Handle %T, i32 %b.a, i32 undef)
  %b = extractvalue %dx.types.ResRet.i32 %b.r, 0
  %z = icmp eq i32 %b, 0
  %d = select i1 %z, i32 3, i32 %b
  %m0 = icmp eq i32 %a, -2147483648
  %m1 = icmp eq i32 %d, -1
  %m = and i1 %m0, %m1
  %s = select i1 %m, i32 7, i32 %d
  %q0 = udiv i32 %a, %d
  %q1 = urem i32 %a, %d
  %q2 = sdiv i32 %a, %s
  %q3 = srem i32 %a, %s
  %at = shl i32 %i, 5
  call void @dx.op.bufferStore.i32(i32 69, %dx.types.Handle %O, i32 %at, i32 undef, i32 %q0, i32 %q1, i32 %q2, i32 %q3, i8 15)
  %fa = and i32 %i, 127
  %fb = shl i32 %fa, 2
  %fc = add i32 %fb, 1024
  %fw.r = call %dx.types.ResRet.i32 @dx.op.bufferLoad.i32(i32 68, %dx.types.Handle %T, i32 %fc, i32 undef)
  %fw = extractvalue %dx.types.ResRet.i32 %fw.r, 0
  %fs = ashr i32 %fw, 20
  %ff = sitofp i32 %fs to float
  %fk = and i32 %i, 7
  %fl = add i32 %fk, 3
  %fg = uitofp i32 %fl to float
  %fr = frem float %ff, %fg
  %fi = fptosi float %fr to i32
  %fn = fsub float -0.000000e+00, %fr
  %fo = bitcast float %fn to i32
  %at1 = add i32 %at, 16
  call void @dx.op.bufferStore.i32(i32 69, %dx.types.Handle %O, i32 %at1, i32 undef, i32 %fi, i32 %fo, i32 %fs, i32 %fl, i8 15)
  ret void
}

declare i32 @dx.op.threadId.i32(i32, i32) #0
declare %dx.types.Handle @dx.op.createHandle(i32, i8, i32, i32, i1) #1
declare %dx.types.ResRet.i32 @dx.op.bufferLoad.i32(i32, %dx.types.Handle, i32, i32) #1
declare void @dx.op.bufferStore.i32(i32, %dx.types.Handle, i32, i32, i32, i32, i32, i32, i8) #2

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
