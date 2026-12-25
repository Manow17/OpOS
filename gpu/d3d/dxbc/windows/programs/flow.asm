// Flow that Microsoft's compiler never writes: cases without a break (they end at
// the next label), calls under a condition, leaving loops from inside switches.
mov r8.x, vThreadID.x
ishl r8.y, vThreadID.x, l(6)
mov r0.xyzw, l(0, 0, 0, 0)
switch vThreadID.x
  case l(0)
    iadd r0.x, r0.x, l(1)
  case l(1)
    iadd r0.x, r0.x, l(10)
    ieq r1.x, vThreadID.x, l(0)
    breakc_nz r1.x
    iadd r0.y, r0.y, l(5)
  default
    iadd r0.x, r0.x, l(100)
  case l(3)
  case l(12)
    iadd r0.x, r0.x, l(1000)
    break
  case l(4)
    mov r0.w, l(9)
    break
endswitch
// Endless loops inside each other; the inner switch goes on with the outer loop.
mov r2.x, l(0)
loop
  iadd r2.x, r2.x, l(1)
  uge r2.y, r2.x, l(6)
  breakc_nz r2.y
  switch r2.x
    case l(2)
      iadd r0.z, r0.z, l(1)
      continue
    case l(3)
      loop
        iadd r0.z, r0.z, l(16)
        ult r2.z, r0.z, vThreadID.x
        continuec_nz r2.z
        break
      endloop
      break
    case l(4)
      ieq r2.z, vThreadID.x, l(5)
      continuec_nz r2.z
      retc_z l(1)
    default
      iadd r0.z, r0.z, l(256)
  endswitch
  iadd r0.z, r0.z, l(4096)
endloop
and r3.x, vThreadID.x, l(1)
callc_nz r3.x, label0
callc_z r3.x, label1
call label2
store_raw u0.xyzw, r8.y, r0.xyzw
iadd r8.y, r8.y, l(16)
store_raw u0.xyzw, r8.y, r2.xyzw
ieq r3.x, vThreadID.x, l(7)
retc_nz r3.x
iadd r8.y, r8.y, l(16)
store_raw u0.x, r8.y, l(77)
ret
label label0
iadd r0.w, r0.w, l(1)
loop
  ige r3.y, r0.w, l(7)
  retc_nz r3.y
  iadd r0.w, r0.w, l(2)
  if_nz r3.x
    ieq r3.z, r0.w, l(5)
    retc_nz r3.z
  endif
endloop
iadd r0.w, r0.w, l(1000)
ret
label label1
call label0
iadd r0.w, r0.w, l(100)
ret
label label2
if_nz r3.x
  iadd r0.w, r0.w, l(0x10000)
  ret
else
  switch r0.w
    case l(107)
      iadd r0.w, r0.w, l(0x20000)
      ret
    default
      nop
  endswitch
  iadd r0.w, r0.w, l(0x40000)
endif
iadd r0.w, r0.w, l(0x80000)
ret
