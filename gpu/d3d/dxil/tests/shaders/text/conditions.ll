; Conditions as numbers of one bit: combined, compared, chosen, widened.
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
  %x = and i32 %i, 5
  %a = icmp ne i32 %x, 0
  %y = icmp ugt i32 %i, 30
  %b = and i1 %a, %y
  %c = or i1 %a, %y
  %d = xor i1 %a, true
  %e = icmp eq i1 %a, %y
  %f = select i1 %b, i1 %d, i1 %c
  %z0 = zext i1 %b to i32
  %z1 = sext i1 %c to i32
  %z2 = select i1 %f, i32 5, i32 6
  %z3 = uitofp i1 %e to float
  %z4 = sitofp i1 %d to float
  %z5 = fadd float %z3, %z4
  %z6 = bitcast float %z5 to i32
  %z7 = trunc i32 %i to i1
  %z8 = select i1 %z7, i32 %z0, i32 %z2
  %at = shl i32 %i, 4
  call void @dx.op.bufferStore.i32(i32 69, %dx.types.Handle %O, i32 %at, i32 undef, i32 %z8, i32 %z1, i32 %z2, i32 %z6, i8 15)
  ret void
}

declare i32 @dx.op.threadId.i32(i32, i32) #0
declare %dx.types.Handle @dx.op.createHandle(i32, i8, i32, i32, i1) #1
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
