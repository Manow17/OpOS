// Bits that arithmetic must keep or cut, modifiers on whatever takes them,
// loads with swizzles, addresses that are no whole words, indices too large.
icb 0x7f800001 0xffc12345 0x00000001 0x80000001 0x807fffff 0x80000000 0x7f800000 0xff800000
ishl r8.y, vThreadID.x, l(9)
mov r9.x, vThreadID.x
and r9.y, vThreadID.x, l(1)
mov r0.xyzw, icb[r9.y + 0].xyzw
store_raw u0.xyzw, r8.y, r0.xyzw
iadd r8.y, r8.y, l(16)
f16tof32 r1.xyzw, l(0xffff3c00, 0x12340001, 0x00018000, 0xabcd7bff)
store_raw u0.xyzw, r8.y, r1.xyzw
iadd r8.y, r8.y, l(16)
movc r1.xyzw, r0.xyzw, l(1, 2, 3, 4), l(5, 6, 7, 8)
store_raw u0.xyzw, r8.y, r1.xyzw
iadd r8.y, r8.y, l(16)
ftoi r1.xyzw, r0.xyzw
store_raw u0.xyzw, r8.y, r1.xyzw
iadd r8.y, r8.y, l(16)
add_sat r1.xyzw, r0.xyzw, l(0.25)
store_raw u0.xyzw, r8.y, r1.xyzw
iadd r8.y, r8.y, l(16)
ld_raw r1.xyzw, r9.x, t2.xyzw
store_raw u0.xyzw, r8.y, r1.xyzw
iadd r8.y, r8.y, l(16)
ishl r2.x, vThreadID.x, l(4)
ld_raw r1.xyzw, r2.x, t2.wwxz
store_raw u0.xyzw, r8.y, r1.xyzw
iadd r8.y, r8.y, l(16)
iadd r2.x, r2.x, l(964)
ld_raw r1.xzw, r2.x, t2.yzwx
store_raw u0.xyzw, r8.y, r1.xyzw
iadd r8.y, r8.y, l(16)
mov r1.xyzw, cb0[r9.x + 12].xyzw
store_raw u0.xyzw, r8.y, r1.xyzw
iadd r8.y, r8.y, l(16)
ishl r2.y, vThreadID.x, l(2)
and r2.y, r2.y, l(31)
store_raw g0.x, r2.y, vThreadID.x
sync_g_t
ld_raw r1.xyzw, l(0), g0.xyzw
store_raw u0.xyzw, r8.y, r1.xyzw
iadd r8.y, r8.y, l(16)
imad r1.xyzw, -r1.xyzw, l(3), -l(1, 2, 3, 4)
bfi r1.xz, l(32, 0, 5, 0), l(0, 0, 33, 0), r1.xyzw, r1.zwxy
store_raw u0.xyzw, r8.y, r1.xyzw
iadd r8.y, r8.y, l(16)
umad r1.xyzw, r1.xyzw, r1.wzyx, r9.xxxx
swapc r1.xy, r1.zw, r9.yxyx, r1.xyzw, r1.yxwz
store_raw u0.xyzw, r8.y, r1.xyzw
ret
