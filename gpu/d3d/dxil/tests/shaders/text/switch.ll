; A switch of many cases: bodies shared, one that runs into the next, a case
; that goes straight to the end, numbers far apart.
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
  %w = urem i32 %i, 40
  switch i32 %w, label %other [
    i32 0, label %one
    i32 1, label %two
    i32 2, label %one
    i32 3, label %three
    i32 5, label %one
    i32 8, label %two
    i32 13, label %three
    i32 21, label %four
    i32 34, label %four
    i32 39, label %join
    i32 -1, label %one
    i32 1000000, label %two
    i32 24, label %five
    i32 25, label %five
    i32 26, label %five
    i32 27, label %five
    i32 28, label %five
    i32 29, label %five
    i32 30, label %five
    i32 31, label %five
    i32 32, label %five
  ]
one:
  %a = mul i32 %i, 3
  br label %join
two:
  %b = xor i32 %i, 255
  br label %three
three:
  %c = phi i32 [ %b, %two ], [ 7, %entry ], [ 7, %entry ]
  %d = add i32 %c, 1
  br label %join
four:
  %e = icmp ugt i32 %i, 40
  br i1 %e, label %five, label %join
five:
  %f = phi i32 [ 5, %four ], [ 50, %entry ], [ 50, %entry ], [ 50, %entry ], [ 50, %entry ], [ 50, %entry ], [ 50, %entry ], [ 50, %entry ], [ 50, %entry ], [ 50, %entry ]
  br label %join
other:
  br label %join
join:
  %r = phi i32 [ %a, %one ], [ %d, %three ], [ 44, %four ], [ %f, %five ], [ 1000, %other ], [ 39, %entry ]
  %at = shl i32 %i, 4
  call void @dx.op.bufferStore.i32(i32 69, %dx.types.Handle %O, i32 %at, i32 undef, i32 %r, i32 %w, i32 undef, i32 undef, i8 3)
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
