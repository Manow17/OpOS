; Constants one at a time by the byte. WARP crashes over this.
; run cs_6_0
; groups 1 1 1
; only
target datalayout = "e-m:e-p:32:32-i1:32-i8:32-i16:32-i32:32-i64:64-f16:32-f32:32-f64:64-n8:16:32:64"
target triple = "dxil-ms-dx"

%dx.types.Handle = type { i8* }
%raw = type { i32 }
%rw = type { i32 }
%rows = type { [16 x <4 x float>] }

define void @main() {
entry:
  %T = call %dx.types.Handle @dx.op.createHandle(i32 57, i8 0, i32 0, i32 0, i1 false)
  %O = call %dx.types.Handle @dx.op.createHandle(i32 57, i8 1, i32 0, i32 0, i1 false)
  %i = call i32 @dx.op.threadId.i32(i32 93, i32 0)
  %B = call %dx.types.Handle @dx.op.createHandle(i32 57, i8 2, i32 0, i32 0, i1 false)
  %k = and i32 %i, 31
  %o = shl i32 %k, 2
  %f = call float @dx.op.cbufferLoad.f32(i32 58, %dx.types.Handle %B, i32 %o, i32 4)
  %n = bitcast float %f to i32
  %p = add i32 %o, 128
  %q = call i32 @dx.op.cbufferLoad.i32(i32 58, %dx.types.Handle %B, i32 %p, i32 4)
  %at = shl i32 %i, 4
  call void @dx.op.bufferStore.i32(i32 69, %dx.types.Handle %O, i32 %at, i32 undef, i32 %n, i32 %q, i32 undef, i32 undef, i8 3)
  ret void
}

declare i32 @dx.op.threadId.i32(i32, i32) #0
declare %dx.types.Handle @dx.op.createHandle(i32, i8, i32, i32, i1) #1
declare void @dx.op.bufferStore.i32(i32, %dx.types.Handle, i32, i32, i32, i32, i32, i32, i8) #2
declare float @dx.op.cbufferLoad.f32(i32, %dx.types.Handle, i32, i32) #1
declare i32 @dx.op.cbufferLoad.i32(i32, %dx.types.Handle, i32, i32) #1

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
!3 = !{!4, !5, !12, null}
!4 = !{!6}
!5 = !{!7}
!6 = !{i32 0, %raw* undef, !"", i32 0, i32 0, i32 1, i32 11, i32 0, null}
!7 = !{i32 0, %rw* undef, !"", i32 0, i32 0, i32 1, i32 11, i1 false, i1 false, i1 false, null}
!8 = !{void ()* @main, !"main", null, !3, !9}
!9 = !{i32 0, i64 16, i32 4, !10}
!10 = !{i32 64, i32 1, i32 1}
!12 = !{!13}
!13 = !{i32 0, %rows* undef, !"", i32 0, i32 0, i32 1, i32 256, null}
