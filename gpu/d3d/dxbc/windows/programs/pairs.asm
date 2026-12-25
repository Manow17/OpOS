// Results in two registers, and doubles in odd halves with every swizzle.
icb 1 2 3 4 5 6 7 8
ishl r8.y, vThreadID.x, l(9)
mov r9.x, vThreadID.x
mov r0.xyzw, cb1[r9.x].xyzw
mov r1.xyzw, cb1[r9.x + 3].wzyx
imul r2.xyzw, r3.xyzw, r0.xyzw, r1.xyzw
store_raw u0.xyzw, r8.y, r2.xyzw
iadd r8.y, r8.y, l(16)
store_raw u0.xyzw, r8.y, r3.xyzw
iadd r8.y, r8.y, l(16)
umul r2.xz, r2.yw, r0.xyzw, r1.yyzz
store_raw u0.xyzw, r8.y, r2.xyzw
iadd r8.y, r8.y, l(16)
mov r2.xyzw, r0.xyzw
udiv r2.xyzw, r3.xyzw, r2.wzyx, r1.xyzw
store_raw u0.xyzw, r8.y, r2.xyzw
iadd r8.y, r8.y, l(16)
store_raw u0.xyzw, r8.y, r3.xyzw
iadd r8.y, r8.y, l(16)
uaddc r2.xyzw, r3.xyzw, r0.xyzw, r1.xyzw
store_raw u0.xyzw, r8.y, r2.xyzw
iadd r8.y, r8.y, l(16)
store_raw u0.xyzw, r8.y, r3.xyzw
iadd r8.y, r8.y, l(16)
usubb r2.xyzw, r3.xyzw, r0.xyzw, r1.xyzw
store_raw u0.xyzw, r8.y, r2.xyzw
iadd r8.y, r8.y, l(16)
store_raw u0.xyzw, r8.y, r3.xyzw
iadd r8.y, r8.y, l(16)
// Doubles: which half of a source goes with which half of the result?
ftod r4.xyzw, cb0[r9.x].xyxx
ftod r5.xyzw, cb0[r9.x + 4].xyxx
mov r2.xyzw, l(0, 0, 0, 0)
dadd r2.zw, r4.xyzw, r5.xyzw
store_raw u0.xyzw, r8.y, r2.xyzw
iadd r8.y, r8.y, l(16)
ftod r2.zw, cb0[r9.x].xyzw
store_raw u0.xyzw, r8.y, r2.xyzw
iadd r8.y, r8.y, l(16)
and r6.xyzw, r9.xxxx, l(1, 2, 4, 1)
dmovc r2.zw, r6.xyzw, r4.xyzw, r5.xyzw
store_raw u0.xyzw, r8.y, r2.xyzw
iadd r8.y, r8.y, l(16)
dmovc r2.xyzw, r6.zyxw, r4.xyzw, r5.xyzw
store_raw u0.xyzw, r8.y, r2.xyzw
iadd r8.y, r8.y, l(16)
mov r2.xyzw, l(0, 0, 0, 0)
dlt r2.w, r4.xyzw, r5.xyzw
dtof r2.y, r4.xyzw
store_raw u0.xyzw, r8.y, r2.xyzw
iadd r8.y, r8.y, l(16)
dtof r2.xw, r4.xyzw
dge r2.yz, r4.xyzw, r5.zwxy
store_raw u0.xyzw, r8.y, r2.xyzw
iadd r8.y, r8.y, l(16)
dmul_sat r2.zw, -r4.xyzw, |r5.xyzw|
mov r2.xy, icb[r9.x + 0].xyzw
store_raw u0.xyzw, r8.y, r2.xyzw
ret
