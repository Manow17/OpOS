; The operations on whole numbers that HLSL has no words for: products of 64
; bits, a quotient with its rest (also by zero), carries, fields of bits (their
; widths and places beyond 31 too).
; run cs_6_0
; groups 1 1 1
; out u0:4096
target datalayout = "e-m:e-p:32:32-i1:32-i8:32-i16:32-i32:32-i64:64-f16:32-f32:32-f64:64-n8:16:32:64"
target triple = "dxil-ms-dx"

%dx.types.Handle = type { i8* }
%dx.types.ResRet.i32 = type { i32, i32, i32, i32, i32 }
%dx.types.twoi32 = type { i32, i32 }
%dx.types.i32c = type { i32, i1 }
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
  %at = shl i32 %i, 6
  %imul = call %dx.types.twoi32 @dx.op.binaryWithTwoOuts.i32(i32 41, i32 %a, i32 %b)
  %imul.0 = extractvalue %dx.types.twoi32 %imul, 0
  %imul.1 = extractvalue %dx.types.twoi32 %imul, 1
  %umul = call %dx.types.twoi32 @dx.op.binaryWithTwoOuts.i32(i32 42, i32 %a, i32 %b)
  %umul.0 = extractvalue %dx.types.twoi32 %umul, 0
  %umul.1 = extractvalue %dx.types.twoi32 %umul, 1
  %udiv = call %dx.types.twoi32 @dx.op.binaryWithTwoOuts.i32(i32 43, i32 %a, i32 %b)
  %udiv.0 = extractvalue %dx.types.twoi32 %udiv, 0
  %udiv.1 = extractvalue %dx.types.twoi32 %udiv, 1
  %addc = call %dx.types.i32c @dx.op.binaryWithCarryOrBorrow.i32(i32 44, i32 %a, i32 %b)
  %addc.0 = extractvalue %dx.types.i32c %addc, 0
  %addc.c = extractvalue %dx.types.i32c %addc, 1
  %addc.1 = zext i1 %addc.c to i32
  %subb = call %dx.types.i32c @dx.op.binaryWithCarryOrBorrow.i32(i32 45, i32 %a, i32 %b)
  %subb.0 = extractvalue %dx.types.i32c %subb, 0
  %subb.c = extractvalue %dx.types.i32c %subb, 1
  %subb.1 = zext i1 %subb.c to i32
  %c = lshr i32 %b, 3
  %ibfe = call i32 @dx.op.tertiary.i32(i32 51, i32 %i, i32 %c, i32 %a)
  %ubfe = call i32 @dx.op.tertiary.i32(i32 52, i32 %i, i32 %c, i32 %a)
  %bfi = call i32 @dx.op.quaternary.i32(i32 53, i32 %i, i32 %c, i32 %a, i32 %b)
  %mad = call i32 @dx.op.tertiary.i32(i32 48, i32 %a, i32 %b, i32 %i)
  call void @dx.op.bufferStore.i32(i32 69, %dx.types.Handle %O, i32 %at, i32 undef, i32 %imul.0, i32 %imul.1, i32 %umul.0, i32 %umul.1, i8 15)
  %at1 = add i32 %at, 16
  call void @dx.op.bufferStore.i32(i32 69, %dx.types.Handle %O, i32 %at1, i32 undef, i32 %udiv.0, i32 %udiv.1, i32 %addc.0, i32 %addc.1, i8 15)
  %at2 = add i32 %at, 32
  call void @dx.op.bufferStore.i32(i32 69, %dx.types.Handle %O, i32 %at2, i32 undef, i32 %subb.0, i32 %subb.1, i32 %ibfe, i32 %ubfe, i8 15)
  %at3 = add i32 %at, 48
  call void @dx.op.bufferStore.i32(i32 69, %dx.types.Handle %O, i32 %at3, i32 undef, i32 %bfi, i32 %mad, i32 %a, i32 %b, i8 15)
  ret void
}

declare i32 @dx.op.threadId.i32(i32, i32) #0
declare %dx.types.Handle @dx.op.createHandle(i32, i8, i32, i32, i1) #1
declare %dx.types.ResRet.i32 @dx.op.bufferLoad.i32(i32, %dx.types.Handle, i32, i32) #1
declare void @dx.op.bufferStore.i32(i32, %dx.types.Handle, i32, i32, i32, i32, i32, i32, i8) #2
declare %dx.types.twoi32 @dx.op.binaryWithTwoOuts.i32(i32, i32, i32) #0
declare %dx.types.i32c @dx.op.binaryWithCarryOrBorrow.i32(i32, i32, i32) #0
declare i32 @dx.op.tertiary.i32(i32, i32, i32, i32) #0
declare i32 @dx.op.quaternary.i32(i32, i32, i32, i32, i32) #0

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
