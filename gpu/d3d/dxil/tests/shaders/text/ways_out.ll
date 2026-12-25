; A loop in a loop, with ways out of both at once, two ways back to the start,
; and ends that share their tail.
; run cs_6_0
; groups 1 1 1
; out u0:1024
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
  %w0.m = shl i32 %i, 2
  %w0.a = add i32 %w0.m, 1024
  %w.r = call %dx.types.ResRet.i32 @dx.op.bufferLoad.i32(i32 68, %dx.types.Handle %T, i32 %w0.a, i32 undef)
  %w = extractvalue %dx.types.ResRet.i32 %w.r, 0
  br label %head
head:
  %n = phi i32 [ 0, %entry ], [ %n1, %even ], [ %n1, %again ]
  %x = phi i32 [ %w, %entry ], [ %x1, %even ], [ %y2, %again ]
  %n1 = add i32 %n, 1
  %small = icmp ult i32 %x, 50
  br i1 %small, label %exit.small, label %body
body:
  %o = and i32 %x, 1
  %odd = icmp ne i32 %o, 0
  br i1 %odd, label %inner, label %even
even:
  %x1 = lshr i32 %x, 1
  %many = icmp ugt i32 %n1, 22
  br i1 %many, label %exit.many, label %head
inner:
  %y = phi i32 [ %x, %body ], [ %y1, %inner.next ]
  %m = phi i32 [ 0, %body ], [ %m1, %inner.next ]
  %m1 = add i32 %m, 1
  %seven = urem i32 %y, 7
  %is = icmp eq i32 %seven, 3
  br i1 %is, label %inner.end, label %inner.next
inner.next:
  %y1 = lshr i32 %y, 2
  %none = icmp eq i32 %y1, 0
  br i1 %none, label %exit.none, label %inner
inner.end:
  %big = icmp ugt i32 %m, 5
  br i1 %big, label %exit.many, label %again
again:
  %y2 = lshr i32 %y, 1
  br label %head
exit.none:
  %v0 = add i32 %m, 4096
  br label %exit
exit.small:
  %v1 = add i32 %x, 8192
  br label %exit
exit.many:
  %v2 = phi i32 [ %x1, %even ], [ %y, %inner.end ]
  br label %exit
exit:
  %v = phi i32 [ %v0, %exit.none ], [ %v1, %exit.small ], [ %v2, %exit.many ]
  %k = phi i32 [ %n, %exit.none ], [ %n, %exit.small ], [ %n1, %exit.many ]
  %at = shl i32 %i, 4
  call void @dx.op.bufferStore.i32(i32 69, %dx.types.Handle %O, i32 %at, i32 undef, i32 %v, i32 %k, i32 %w, i32 undef, i8 7)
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
