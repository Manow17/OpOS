; Branches that no if and else can say: ends that several ways share.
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
  %a = and i32 %i, 1
  %a1 = icmp ne i32 %a, 0
  %b = and i32 %i, 2
  %b1 = icmp ne i32 %b, 0
  %c = and i32 %i, 12
  %c1 = icmp eq i32 %c, 4
  br i1 %a1, label %left, label %right
left:
  %l = add i32 %i, 100
  br i1 %b1, label %shared, label %tail
right:
  %r = mul i32 %i, 3
  br i1 %c1, label %shared, label %deep
deep:
  %e = add i32 %r, 1
  br i1 %b1, label %tail, label %end
shared:
  %s = phi i32 [ %l, %left ], [ %r, %right ]
  %s1 = xor i32 %s, 64
  br i1 %c1, label %tail, label %end
tail:
  %t = phi i32 [ %l, %left ], [ %e, %deep ], [ %s1, %shared ]
  %t1 = mul i32 %t, 7
  br label %end
end:
  %x = phi i32 [ %e, %deep ], [ %s1, %shared ], [ %t1, %tail ]
  %at = shl i32 %i, 4
  call void @dx.op.bufferStore.i32(i32 69, %dx.types.Handle %O, i32 %at, i32 undef, i32 %x, i32 %i, i32 undef, i32 undef, i8 3)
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
