; A loop with two ways in, which no while can say; the validator refuses it.
; run cs_6_0
; groups 1 1 1
; unsigned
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
  %n0 = and i32 %i, 7
  %o = and i32 %i, 8
  %into = icmp ne i32 %o, 0
  br i1 %into, label %one, label %two
one:
  %a = phi i32 [ %i, %entry ], [ %d, %two ]
  %n = phi i32 [ 0, %entry ], [ %m1, %two ]
  %b = mul i32 %a, 3
  %n1 = add i32 %n, 1
  %e = icmp ugt i32 %n1, %n0
  br i1 %e, label %done, label %two
two:
  %c = phi i32 [ 500, %entry ], [ %b, %one ]
  %m = phi i32 [ 0, %entry ], [ %n1, %one ]
  %d = add i32 %c, 11
  %m1 = add i32 %m, 1
  %f = icmp ugt i32 %m1, 9
  br i1 %f, label %done, label %one
done:
  %x = phi i32 [ %b, %one ], [ %d, %two ]
  %k = phi i32 [ %n1, %one ], [ %m1, %two ]
  %at = shl i32 %i, 4
  call void @dx.op.bufferStore.i32(i32 69, %dx.types.Handle %O, i32 %at, i32 undef, i32 %x, i32 %k, i32 undef, i32 undef, i8 3)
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
