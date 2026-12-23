# Scenes by chance, out of some 6,000 that were compared: first what is left of
# those that once went wrong here, then whole ones.

# ---- Found and made small ----------------------------------------------

scene r11-7
submix z 1 1000 9 0 z=zero
submix s1 1 1000 5 0 t4=tap > z
submix s3 4 1000 5 0 t7=tap > z
!3 chain s1 t19=tap

scene r16-5
submix z 1 1000 9 0 z=zero
submix s0 1 1000 2 0 > z
submix s1 1 1000 2 8 t2=tap > z
!1 chain s0 t6=tap

scene r17-14
submix z 1 1000 9 0 z=zero
submix z4400 1 4400 9 0 z4400=zero
submix z1500 1 1500 9 0 z1500=zero
submix s0 4 1500 3 0 t1=tap > z4400:
submix s2 2 1500 4 0 t4=tap > z
submix s3 3 1000 3 0 e5=echo,off e6=tap,off t7=tap > s2 z1500
!8 chain s0 t15=tap

scene r17-9
submix z 1 1000 9 0 z=zero
submix s0 1 1000 3 0 > z
source v2 s32 3 4410 0 4 e8=sum,1 > s0
!6 chain v2 t16=tap

scene r2-16
submix z 1 1000 9 0 z=zero
submix s0 1 1500 0 8 > z:
source v0 f32 3 1500 0 4 > s0
submit v0 3 noise:55 40
start v0
!1 chain s0

scene r20-14
submix z 1 1000 9 0 z=zero
submix z1100 1 1100 9 0 z1100=zero
submix z1500 1 1500 9 0 z1500=zero
submix s0 2 1100 1 0 > z
submix s1 1 1100 3 0 > z1100
source v0 f32 2 1100 0 4 e5=echo > z1500
submit v0 3 ramp:12582912 7
start v0
!0 routes v0 z1100 s1 s0

scene r24-3
submix z4800 1 4800 9 0 z4800=zero
source v3 s24 2 1000 8 4  > z4800:
filter v3 0 0.5 0.7
submit v3 4 imp:12 10 loop=7,2,255
start v3

scene r24-12
submix z 1 1000 9 0 z=zero
submix s0 1 1000 1 0 > z
submix s1 2 4400 1 0 t4=tap > z
!1 chain s0 t14=tap

scene r26-5
passes 10
submix z 1 1000 9 0 z=zero
submix z1100 1 1100 9 0 z1100=zero
submix s0 6 1100 0 8 t1=tap > z:
submix s1 4 4800 4 0 t2=tap > z1100:
source v0 f32 2 1001 0 4  > z1100 s0:
submit v0 2 const:-1073741824 10 loop=1,6,255
submit v0 3 ramp:12582912 10
start v0
!3 routes v0 s1:
!4 chain s1 t6=tap

scene r28-7
submix z 1 1000 9 0 z=zero
submix s0 1 1000 1 0 > z
submix s3 2 1000 1 0 t8=tap > z
!1 chain s0 t10=tap

scene r31-0
submix z 1 1000 9 0 z=zero
submix s0 1 1000 5 0 > z
!5 chain s0 e10=sum,3

scene r31-7
submix z 1 1000 9 0 z=zero
submix s0 2 1000 4 0 > z
submix s2 6 1000 4 0 t5=tap > z
!0 chain s0 t10=tap

scene r33-12
submix z 1 1000 9 0 z=zero
submix z4400 1 4400 9 0 z4400=zero
submix z3000 1 3000 9 0 z3000=zero
submix s0 1 4400 4 0 > z3000
source v1 f32 2 1000 0 4 e2=echo > s0
submit v1 3 const:536870912 7 loop=2,5,3
start v1
!1 routes v1 z

scene r34-9
submix z4800 1 4800 9 0 z4800=zero
submix s0 4 4400 0 0 t1=tap > z4400
submix s1 2 4800 3 0 t2=tap > z4400
submix s2 1 1000 2 0 t3=tap > z4800
submix s3 3 4800 0 0 t4=tap > z4800 s1
source v0 s32/3 2 2205 0 4 e5=gain e6=echo t7=tap > s2
matrix v4 s2 4 1 1 0.5 1 0.25
submit v0 1 wave:45 10 loop=2,8,255
submit v0 2 imp:1 10 loop=4,2,3
start v0
start v4
!0 chain s2 t12=tap
on buffer+ v4 2 submit v2 11 wave:7 7 loop=1,1,255

scene r11-17
submix z 1 1000 9 0 z=zero
submix s0 1 1000 1 8 > z:
submix s1 1 1000 1 8 t3=tap > z
!2 chain s0 t5=tap

scene r28-5
submix z 1 1000 9 0 z=zero
submix z4800 1 4800 9 0 z4800=zero
submix s0 2 1000 0 8 > z4800:
submix s2 2 1000 0 8 t4=tap > z:
!1 chain s0 t6=tap

scene r36-17
submix z4400 1 4400 9 0 z4400=zero
submix z1500 1 1500 9 0 z1500=zero
submix s0 1 1500 0 0 > z4400
source v3 s24 1 2205 8 4 > z4400:
filter v3 3 0.1 0.7
start v3
!2 routes v3 z1500 s0
!4 submit v3 6 ramp:-33554432 40

scene r40-4
submix z 1 1000 9 0 z=zero
submix z4800 1 4800 9 0 z4800=zero
submix s0 2 4800 0 8 > z:
submix s1 2 3000 0 0 t4=tap > z4800:
!4 chain s0 t8=tap

scene r8-4
submix z 1 1000 9 0 z=zero
submix z1100 1 1100 9 0 z1100=zero
source v1 u8 6 1100 8 4 > z1100
filter v1 2 0.5 1
submit v1 5 imp:30 15 loop=7,3,255 eos
start v1
!4 routes v1 z

scene r9-1
passes 11
submix z 1 1000 9 0 z=zero
submix z4800 1 4800 9 0 z4800=zero
submix z4400 1 4400 9 0 z4400=zero
source v1 s32 3 4800 8 4 t3=tap > z
source v2 u8 6 1000 8 4 e4=gain > z
matrix v0 z4800 1 1 0.3
filter v1 3 0.9 1
matrix v2 z 6 1 0.442 0.7 0.7 1 1.3 0.25
submit v1 6 const:536870912 20 loop=16,4,255
start v1
submit v2 7 noise:96 7 eos
submit v2 8 const:1073741824 7 loop=4,1,255
!0 routes v1 z4400
!2 routes v1 s0
!2 routes v2 z

# ---- Whole ones --------------------------------------------------------

scene r200-3
passes 6
submix z 1 1000 9 0 z=zero
submix s0 2 1000 2 0 e1=tap e2=gain t3=tap > z
submix s1 2 1000 3 0 t4=tap > z
submix s2 3 1000 3 0 e5=gain t6=tap > z
source v0 s32 1 1000 0 4  > z
matrix s2 z 3 1 -1.575 0.432 0.5
matrix v0 z 1 1 -1
submit v0 1 const:536870912 40
submit v0 2 ramp:16777216 10
start v0
!0 param s2 0 0
on buffer- v0 3 submit v0 3 const:1073741824 7 loop=0,7,2 eos
on loop v0 1 exitloop v0

scene r200-4
passes 12
submix z 1 1000 9 0 z=zero
submix s0 3 1000 2 0 t1=tap > z
source v0 s16 4 1000 0 4 e2=echo t3=tap > z s0
source v1 u8 1 1000 0 4 t4=tap > s0 z
source v2 s32 1 1000 0 4 t5=tap > z
matrix v1 s0 1 3 0.5 0.7 0.25
matrix v2 z 1 1 2
start v0
start v1
start v2
@8 submit v1 1 noise:20 3 loop=0,3,2
@4 submit v1 2 imp:20 3
@6 getmatrix s0 z 3 1

scene r201-0
passes 6
submix z 1 1000 9 0 z=zero
submix s0 1 1000 3 0 e1=echo t2=tap > z
submix s1 3 1000 4 0 e3=sum,1 e4=gain t5=tap > z
source v0 s32 1 1000 0 4  > s1
source v1 f32 4 1000 0 4 e6=echo > s0 z s1
matrix s0 z 1 1 0.7
matrix s1 z 1 1 0
matrix v0 s1 1 1 -1
submit v0 1 imp:9 3 loop=0,2,255
submit v0 2 imp:16 20 loop=2,7,1
start v0
submit v1 3 wave:36 3
submit v1 4 noise:22 15 loop=5,1,3
submit v1 5 imp:9 3 play=2,1
start v1
@1 volume s1 1.3 op=3
@1 submit v0 6 noise:6 7 loop=2,5,3 eos
!4 volume v0 0.7 op=2
@0 volume s1 0.3
on buffer+ v1 1 commit 0
!2 channels s1 -1 op=3
@0 stop v1
on buffer+ v0 2 volume v1 1.3 op=2
!0 start v0 op=2

scene r201-1
passes 8
submix z 1 1000 9 0 z=zero
source v0 f32 1 1000 0 4  > z
source v1 s16 4 1000 0 4  > z
source v2 s24 2 1000 0 4 e1=echo t2=tap > z
source v3 u8 2 1000 0 4 t3=tap > z
matrix v3 z 2 1 -1 0
submit v0 1 const:1073741824 10
submit v0 2 ramp:-33554432 7 play=0,3
submit v0 3 noise:20 40
start v0
submit v1 4 imp:30 7
submit v1 5 imp:27 7
submit v1 6 noise:47 7 loop=1,1,1
start v1
submit v2 7 imp:19 15
submit v2 8 const:-1073741824 3 loop=1,2,2
submit v2 9 imp:0 10
start v2
submit v3 10 imp:23 7
start v3
!1 matrix v1 z 4 1 0.3 -0.005 -1.562 0.5
on buffer+ v3 1 channels v2 0 0.5 op=1

scene r202-0
passes 12
submix z 1 1000 9 0 z=zero
submix s0 2 1000 5 0 t1=tap > z
submix s1 2 1000 5 0 e2=sum,1 t3=tap > z
submix s2 1 1000 2 0 t4=tap > s1 z
source v0 s32 1 1000 0 4 t5=tap > s1 z s0
source v1 u8 2 1000 0 4  > s1
source v2 s24 2 1000 0 4  > s0
source v3 s24 1 1000 0 4  > s2 z
matrix s0 z 2 1 0.25 0
matrix v0 s0 1 2 0.25 2
matrix v2 s0 2 2 1.3 2 0.5 -0.993
submit v0 1 imp:21 40
submit v0 2 imp:14 7 loop=3,1,2
start v0
start v2
start v3
!1 volume s1 0.7
!10 channels s1 0.3
!3 getmatrix s0 z 2 1
@5 matrix v1 s1 2 2 0.25 1.3 1.3 0.7
!1 matrix s2 z 1 1 -1.52
!4 matrix v3 z 1 1 1.3
@7 exitloop v2
!3 start v2
@3 volume s2 2 op=2
on buffer+ v1 2 matrix s1 z 1 1 0.7 op=1

scene r202-1
passes 6
submix z 1 1000 9 0 z=zero
submix s0 2 1000 3 0 t1=tap > z
submix s1 2 1000 4 0 t2=tap > z
submix s2 6 1000 2 0 t3=tap > z s1
submix s3 1 1000 2 0 t4=tap > z s0 s1
source v0 s24 3 1000 0 4 e5=gain e6=gain > s2
source v1 s16 1 1000 0 4 e7=gain,off e8=tap > z s1
matrix v1 s1 1 2 1 1
submit v0 1 imp:10 3 loop=1,1,3
submit v0 2 imp:10 40
submit v0 3 noise:26 7 play=1,5
start v0
submit v1 4 const:-1073741824 15 loop=7,5,2 eos
submit v1 5 noise:74 10
submit v1 6 ramp:12582912 20 play=8,3
start v1
on loop v0 3 matrix s3 z 1 1 1
@2 volume v0 0.7
on buffer- v0 1 state v1
!3 volume s1 0.7
on buffer+ v1 2 channels v0 0.5 1.3 -1.514
@5 start v1 op=2
on buffer- v1 4 matrix s0 z 2 1 0 -1.883

scene r203-0
passes 6
submix z 1 1000 9 0 z=zero
source v0 s24 3 1000 0 4 e1=echo e2=tap t3=tap > z
source v1 u8 4 1000 0 4  > z
source v2 u8 1 1000 0 4 e4=sum,4 e5=tap > z
source v3 u8 2 1000 0 4 t6=tap > z
matrix v0 z 3 1 2 0.3 0.7
matrix v3 z 2 1 0.5 1
start v0
submit v1 1 noise:37 10
submit v1 2 noise:5 40
start v2
start v3
@1 submit v2 3 noise:83 3 loop=2,1,1
@1 param v3 0 0.25
@1 param v3 0 1
!4 exitloop v0
on buffer+ v3 1 channels v0 1 1.3 0.25 op=1
@5 submit v2 4 noise:37 40 loop=27,1,1
!5 start v3
!2 volume v1 2

scene r203-3
passes 12
submix z 1 1000 9 0 z=zero
source v0 u8 1 1000 0 4  > z
source v1 s24 3 1000 0 4 t1=tap > z
source v2 u8 6 1000 0 4 e2=sum,1 t3=tap > z
source v3 s32 1 1000 0 4 t4=tap > z
matrix v0 z 1 1 0
matrix v1 z 3 1 0.25 1.3 0.7
matrix v3 z 1 1 2
submit v0 1 const:536870912 15 play=0,4
start v0
submit v1 2 wave:21 3
submit v2 3 const:536870912 3 loop=1,1,1
submit v2 4 ramp:-33554432 40 loop=9,5,3
submit v2 5 noise:42 10 loop=7,2,1
start v3
on loop v0 4 effect v1 0 on
on loop v1 3 volume v2 1
!10 volume v0 0.5 op=3
@2 start v0
on stream- v1 1 stop v2
!11 matrix v1 z 3 1 -1 2 2
@7 effect v3 0 on
on buffer- v0 2 commit 3
@5 submit v3 6 const:-1073741824 3 play=0,3

scene r204-0
passes 9
submix z 1 1000 9 0 z=zero
source v0 u8 1 1000 0 4 t1=tap > z
source v1 s32 4 1000 0 4 e2=tap t3=tap > z
source v2 s16 4 1000 0 4  > z
source v3 s16 1 1000 0 4  > z
source v4 s24 2 1000 0 4 t4=tap > z
matrix v0 z 1 1 1.3
matrix v1 z 4 1 1 2 0.3 0
submit v0 1 const:536870912 40 eos
start v0
submit v1 2 wave:42 7
submit v1 3 const:-1073741824 40
start v1
submit v2 4 const:536870912 10 play=6,2
submit v2 5 wave:43 7 eos
submit v2 6 wave:55 15
submit v3 7 wave:44 10 loop=7,3,3 eos
submit v3 8 imp:16 40 play=18,4
start v3
submit v4 9 const:-1073741824 7
submit v4 10 const:536870912 40 loop=29,6,255
submit v4 11 noise:94 15 play=5,9
start v4
@0 matrix v4 z 2 1 0.25 0
@5 matrix v2 z 4 1 0.5 0.25 2 0
!8 submit v1 12 const:536870912 20 loop=0,17,255

scene r204-1
passes 11
submix z 1 1000 9 0 z=zero
submix s0 2 1000 3 0 e1=tap,off e2=gain t3=tap > z
submix s1 3 1000 5 0 t4=tap > z
submix s2 3 1000 4 0 t5=tap > s1
submix s3 1 1000 4 0 t6=tap > z
source v0 f32 1 1000 0 4 e7=tap e8=sum,2 > s0 s2
matrix s0 z 2 1 0.7 0.3
matrix s2 s1 3 3 -1 0.7 0.25 -1 0.25 0.7 -0.028 1.3 1
matrix v0 s0 2 2 0.7 -1 2 -1
submit v0 1 ramp:-33554432 7
submit v0 2 imp:0 40
start v0
on loop v0 4 exitloop v0
!7 start v0
@9 start v0
on stream- v0 2 start v0
!6 channels v0 1 2

scene r205-1
passes 12
submix z 1 1000 9 0 z=zero
submix s0 2 1000 0 0 e1=echo t2=tap > z
submix s1 2 1000 2 0 t3=tap > z
source v0 f32 1 1000 0 4  > z s0
matrix s0 z 2 1 1 0.25
matrix s1 z 2 1 -1 0.25
matrix v0 z 1 1 0.7
submit v0 1 const:-1073741824 10
start v0
@11 getmatrix v0 z 1 1
on loop v0 4 exitloop v0

scene r205-9
passes 7
submix z 1 1000 9 0 z=zero
submix s0 1 1000 4 0 t1=tap > z
submix s1 6 1000 4 0 t2=tap > z
submix s2 2 1000 1 0 e3=sum,3 e4=sum,1 t5=tap > s1
submix s3 2 1000 0 0 t6=tap > z
source v0 s24 2 1000 0 4 t7=tap > z
source v1 s24 2 1000 0 4  > s1 s2 z
matrix s1 z 6 1 0.7 1 0.5 1.3 0 1.3
matrix s3 z 2 1 -1 -1
matrix v1 z 2 1 0.25 0.5
submit v0 1 imp:16 20
submit v0 2 const:-1073741824 10
submit v0 3 imp:3 7
start v0
submit v1 4 imp:20 7 loop=1,4,2
submit v1 5 wave:12 7 eos
start v1
@6 submit v0 6 wave:9 15
on loop v1 4 volume s0 0 op=2
@4 matrix s2 s1 1 6 0.5 0.7 1.795 1.3 0.3 0 op=2
@3 matrix v0 z 2 1 0.25 0.25 op=1
on buffer+ v1 3 start v1
on stream- v1 4 commit 0
@0 exitloop v1
on voice+ v0 4 volume v1 0.3 op=1
!6 channels v0 0.5 1.3
on voice+ v1 2 stop v1 op=1

scene r206-0
passes 6
submix z 1 1000 9 0 z=zero
source v0 s16 4 1000 0 4  > z
source v1 s16 1 1000 0 4 e1=gain e2=gain,off t3=tap > z
source v2 s32 2 1000 0 4  > z
matrix v0 z 4 1 2 1 0.25 0.25
matrix v1 z 1 1 1
start v0
submit v1 1 ramp:-33554432 10 play=1,3 eos
submit v1 2 ramp:-33554432 3
start v1
submit v2 3 imp:0 3
submit v2 4 imp:29 10 loop=5,2,255
start v2
@2 volume v1 0.5 op=3
!1 flush v1

scene r206-7
passes 11
submix z 1 1000 9 0 z=zero
submix s0 3 1000 0 0 e1=gain t2=tap > z
submix s1 2 1000 2 0 t3=tap > z
source v0 u8 4 1000 0 4  > z
matrix s1 z 2 1 2 1.124
submit v0 1 const:536870912 20
submit v0 2 const:-1073741824 40 loop=30,5,3
start v0
on voice- v0 3 submit v0 3 noise:9 7 play=5,1
!5 start v0

scene r207-0
passes 10
submix z 1 1000 9 0 z=zero
submix s0 4 1000 1 0 t1=tap > z
submix s1 4 1000 1 0 t2=tap > z
submix s2 2 1000 2 0 t3=tap > z
submix s3 3 1000 2 0 e4=sum,2 t5=tap > z
source v0 s32 2 1000 0 4  > s2 s3
matrix s1 z 4 1 2 2 0.7 2
matrix v0 s2 2 2 0.114 1.3 0.25 0.5
start v0
@5 getmatrix v0 s2 2 2
!8 volume s3 -1 op=2
!6 start v0 op=1
@6 submit v0 1 wave:43 20
on buffer+ v0 1 channels s0 0.5 0.25 0.5 0
@5 start v0
!4 matrix v0 s2 2 2 0.3 0.3 -1 0.3

scene r207-1
passes 10
submix z 1 1000 9 0 z=zero
submix s0 2 1000 0 0 t1=tap > z
submix s1 1 1000 3 0 t2=tap > z
submix s2 3 1000 4 0 t3=tap > z
source v0 u8 1 1000 0 4 t4=tap > s0 s1
start v0
on loop v0 3 commit 2
on stream- v0 1 matrix s1 z 1 1 -1
!7 channels s1 -1
on buffer+ v0 1 submit v0 1 wave:33 15 eos
@4 commit 2
@7 effect s2 0 off
@6 volume s2 0
@2 volume v0 1.3
!2 submit v0 2 wave:46 20
@9 matrix s0 z 2 1 1.096 -1

scene r208-1
passes 8
submix z 1 1000 9 0 z=zero
source v0 s32 4 1000 0 4 t1=tap > z
matrix v0 z 4 1 1.3 2 1 0.25
submit v0 1 noise:81 15 eos
submit v0 2 imp:14 20 loop=10,5,255
submit v0 3 wave:24 10
start v0
@6 getmatrix v0 z 4 1
!3 channels v0 2 0.5 -1.329 0.25
@0 submit v0 4 imp:17 20
@7 submit v0 5 ramp:-33554432 7 play=2,1
@7 eos v0
on voice+ v0 1 effect v0 0 on op=1
@5 exitloop v0
@3 effect v0 0 on
@5 state v0
@1 volume v0 1.3

scene r208-4
passes 9
submix z 1 1000 9 0 z=zero
submix s0 1 1000 1 0 t1=tap > z
submix s1 1 1000 0 0 e2=gain e3=gain t4=tap > z s0
submix s2 2 1000 5 0 t5=tap > z
source v0 u8 2 1000 0 4 e6=tap > s0 s1
source v1 u8 1 1000 0 4 e7=echo e8=gain t9=tap > s2 s1
matrix v1 s1 1 1 -0.29
submit v0 1 wave:30 3
submit v1 2 wave:57 40
!7 start v1 op=1
!0 exitloop v1
@0 getmatrix v0 s0 2 1
@3 commit 2
@0 channels v0 2 1
on stream- v1 4 eos v1
@7 channels v0 -1.037 0.25
@3 flush v1

scene r209-3
passes 6
submix z 1 1000 9 0 z=zero
submix s0 3 1000 1 0 t1=tap > z
submix s1 1 1000 4 0 e2=gain,off t3=tap > z
submix s2 4 1000 2 0 e4=tap,off e5=sum,3,off t6=tap > z
submix s3 3 1000 0 0 t7=tap > s2
source v0 u8 3 1000 0 4  > z
source v1 s24 1 1000 0 4 e8=echo e9=tap t10=tap > s0
source v2 u8 1 1000 0 4 t11=tap > s1
matrix s1 z 1 1 0
matrix v0 z 3 1 1 0.3 0.7
matrix v1 s0 1 3 0.3 1.263 1
matrix v2 s1 1 1 0.7
start v0
start v2
on stream- v1 4 matrix s2 z 3 1 1.3 0.5 2
!0 volume s0 1.3
@3 volume s0 0.5
on buffer+ v0 2 state v2
on stream- v0 3 state v2
!5 flush v1
@1 volume s1 0.5
!0 matrix s2 z 3 1 -1 0.3 1.508
@4 param s1 1 0
!1 stop v1

scene r209-8
passes 11
submix z 1 1000 9 0 z=zero
source v0 s32 6 1000 0 4 t1=tap > z
submit v0 1 noise:63 15
submit v0 2 const:536870912 40
start v0
@1 submit v0 3 wave:33 3 loop=1,1,2
@5 start v0
!8 matrix v0 z 6 1 0 0.509 2 1.57 0.25 1.082 op=1
!0 channels v0 1.3 -0.446 1.3 -1 0.5 0.7
on buffer+ v0 1 state v0

scene r210-1
passes 7
submix z 1 1000 9 0 z=zero
source v0 s32 3 1000 0 4 t1=tap > z
source v1 u8 3 1000 0 4 t2=tap > z
source v2 s32 4 1000 0 4 t3=tap > z
source v3 s32 2 1000 0 4  > z
matrix v0 z 3 1 -1 0.25 0
matrix v1 z 3 1 1.921 1.3 0.7
matrix v2 z 4 1 0.5 -0.037 0.5 1
matrix v3 z 2 1 1.3 2
submit v0 1 ramp:12582912 3 loop=0,1,2
submit v0 2 const:536870912 15 loop=5,2,2
submit v1 3 imp:2 7 loop=6,1,1
submit v1 4 const:1073741824 3 play=1,1
submit v1 5 const:536870912 40 loop=39,1,3
start v1
submit v2 6 wave:32 3 loop=0,3,255 eos
submit v2 7 imp:16 7
submit v2 8 ramp:16777216 20 loop=3,17,1 eos
submit v3 9 const:-1073741824 15 loop=10,5,255
submit v3 10 imp:28 10 loop=4,3,255
start v3
on loop v1 4 start v2
on loop v2 3 matrix v0 z 3 1 1.236 -1.041 0.3 op=2
!5 submit v0 11 const:-1073741824 7
on stream- v3 2 effect v0 0 off
@5 start v3
@3 volume v1 -1

scene r210-4
passes 12
submix z 1 1000 9 0 z=zero
source v0 f32 2 1000 0 4  > z
source v1 u8 2 1000 0 4 t1=tap > z
source v2 s16 3 1000 0 4  > z
matrix v0 z 2 1 0 1.3
matrix v1 z 2 1 -1 1
submit v0 1 const:1073741824 15
start v0
submit v2 2 noise:50 3 loop=1,2,2
submit v2 3 ramp:16777216 3
start v2
!2 getmatrix v1 z 2 1
@7 matrix v1 z 2 1 1.3 0.3
@6 channels v0 0 1
@9 getmatrix v2 z 3 1
on voice- v0 1 submit v2 4 imp:8 40 play=25,14
!1 submit v0 5 const:-1073741824 40 loop=21,7,2
!5 matrix v2 z 3 1 0.25 0 -0.268 op=3

scene r211-9
passes 11
submix z 1 1000 9 0 z=zero
submix s0 2 1000 3 0 e1=sum,1 e2=tap t3=tap > z
source v0 s16 6 1000 0 4  > s0 z
source v1 s16 2 1000 0 4 e4=sum,3,off e5=echo t6=tap > s0
matrix v1 s0 3 2 -1.687 2 0 1 1.3 2
submit v0 1 wave:34 3
start v1
on loop v1 3 matrix v0 s0 6 2 0.362 -1 1 0.5 0.3 1.3 0.25 0.5 1.3 0.25 0.3 0.5 op=2
@10 volume s0 0
!8 submit v1 2 const:-1073741824 7
!4 matrix v0 z 6 1 0.7 0.25 2 0.3 -0.69 1
@2 channels v0 0.25 0.7 1.3 1.3 0.25 0.25

scene r211-11
passes 6
submix z 1 1000 9 0 z=zero
submix s0 6 1000 0 0 e1=echo t2=tap > z
submix s1 1 1000 5 0 t3=tap > z
source v0 u8 3 1000 0 4  > s1 s0
source v1 s24 1 1000 0 4 t4=tap > s1 z
matrix s1 z 1 1 2
matrix v1 s1 1 1 2
submit v0 1 noise:73 10
start v0
submit v1 2 wave:29 40
start v1
@5 getmatrix v1 s1 1 1
@5 channels s1 0 op=3

scene r212-1
passes 6
submix z 1 1000 9 0 z=zero
source v0 u8 2 1000 0 4 e1=sum,1 > z
source v1 s24 2 1000 0 4  > z
source v2 f32 3 1000 0 4 e2=echo e3=tap,off t4=tap > z
source v3 s24 1 1000 0 4  > z
matrix v2 z 3 1 2 0.7 0.7
submit v0 1 const:536870912 3
submit v0 2 imp:29 7 play=1,5
start v0
submit v1 3 imp:0 40 play=16,6
submit v1 4 imp:5 15
start v1
submit v2 5 const:1073741824 40
submit v2 6 ramp:-33554432 10 loop=4,1,255
submit v2 7 imp:15 7 eos
submit v3 8 const:-1073741824 20 loop=16,1,255 eos
start v3
@3 getmatrix v1 z 2 1
on buffer+ v2 2 getmatrix v0 z 1 1
@2 getmatrix v3 z 1 1
on voice+ v0 4 submit v0 9 const:1073741824 20
@2 matrix v3 z 1 1 -1
@3 start v2
on stream- v0 3 eos v1

scene r212-7
passes 12
submix z 1 1000 9 0 z=zero
source v0 f32 2 1000 0 4 e1=gain > z
source v1 s24 4 1000 0 4 t2=tap > z
submit v0 1 const:-1073741824 7
submit v0 2 imp:28 3 play=0,2 eos
start v0
submit v1 3 noise:70 3
submit v1 4 wave:28 20
start v1
@4 channels v0 1 0.7
@4 volume v0 -0.296
!11 exitloop v0

scene r213-0
passes 7
submix z 1 1000 9 0 z=zero
submix s0 2 1000 1 0 e1=echo t2=tap > z
submix s1 3 1000 3 0 e3=sum,4 e4=gain t5=tap > z
submix s2 3 1000 5 0 t6=tap > z
source v0 s24 4 1000 0 4 t7=tap > z s2 s1
source v1 s24 2 1000 0 4 t8=tap > s1 s0
source v2 u8 2 1000 0 4  > s0 s1 s2
matrix s0 z 2 1 0.002 -1
matrix v0 s2 4 2 1 0.25 0.3 -1 0 0.7 0.5 0
submit v0 1 noise:8 3 loop=0,2,1 eos
submit v0 2 imp:12 20 play=11,5
start v0
submit v1 3 ramp:-33554432 10 loop=3,6,1
submit v1 4 noise:11 10 play=3,3
submit v2 5 wave:45 3 play=1,1
start v2
on voice+ v1 2 channels s2 0 0.3 2 op=3
@4 effect s0 1 off
@4 state v0
!2 channels v0 2 0.3 -1 -1

scene r213-2
passes 6
submix z 1 1000 9 0 z=zero
submix s0 2 1000 0 0 t1=tap > z
submix s1 3 1000 2 0 t2=tap > z
submix s2 2 1000 2 0 t3=tap > z
submix s3 6 1000 0 0 e4=sum,1,off e5=echo t6=tap > z
source v0 u8 3 1000 0 4  > z s1
matrix s0 z 2 1 1.3 1.3
matrix s2 z 2 1 0 2
matrix s3 z 1 1 0.5
matrix v0 z 3 1 0.5 0.5 1
submit v0 1 ramp:-33554432 7 loop=6,1,2
submit v0 2 noise:13 40
start v0
!5 matrix s3 z 1 1 -1
on voice+ v0 1 matrix s2 z 2 1 1 2 op=1
@3 channels s0 1.145 0 op=3
on stream- v0 4 channels s2 0.7 2

scene r214-3
passes 6
submix z 1 1000 9 0 z=zero
submix s0 3 1000 3 0 t1=tap > z
source v0 u8 1 1000 0 4 t2=tap > z
source v1 s32 6 1000 0 4 t3=tap > z s0
source v2 f32 2 1000 0 4 t4=tap > s0 z
source v3 s16 6 1000 0 4  > z
source v4 s32 6 1000 0 4  > z
matrix s0 z 3 1 0.5 0.7 0
matrix v1 s0 6 3 1.3 0.25 0.5 0.5 0.25 0 0.3 1 2 0.7 -1.29 2 0.3 0.7 1.3 0 0.25 0.5
start v0
submit v1 1 const:1073741824 7 loop=3,4,1
submit v1 2 ramp:-33554432 40
submit v2 3 const:1073741824 3
submit v2 4 ramp:12582912 3 eos
start v2
submit v3 5 wave:37 15
submit v4 6 imp:6 7 loop=3,1,1
submit v4 7 ramp:12582912 10
submit v4 8 ramp:12582912 20 eos
start v4
@1 flush v4
@5 stop v4 tails
@4 matrix v0 z 1 1 0 op=3
on voice+ v2 2 volume v1 0
@4 volume s0 0.25
on buffer- v2 2 matrix v2 z 2 1 0.3 0.25
!1 stop v4

scene r214-9
passes 6
submix z 1 1000 9 0 z=zero
submix s0 2 1000 2 0 t1=tap > z
source v0 u8 1 1000 0 4  > s0
source v1 s32 3 1000 0 4 e2=sum,4 t3=tap > z
source v2 f32 3 1000 0 4  > z s0
source v3 s16 1 1000 0 4 t4=tap > z
source v4 s32 6 1000 0 4 e5=tap t6=tap > s0 z
matrix s0 z 2 1 0.7 2
matrix v0 s0 1 2 0.75 0.3
matrix v3 z 1 1 2
matrix v4 z 6 1 0.7 2 0.5 2 0.7 0.7
start v0
submit v1 1 noise:15 7
start v1
submit v2 2 wave:56 20 play=2,13
start v3
submit v4 3 wave:45 15 loop=12,3,2
submit v4 4 imp:23 10
submit v4 5 const:536870912 3 play=1,2
!3 commit 2
!5 commit 0
@5 matrix v4 z 6 1 0.7 0 0.25 -1.496 -1.005 2
on loop v0 3 matrix v1 z 4 1 0 0.25 2 1 op=1
@5 commit 3

scene r1000-1
passes 7
submix z 1 1000 9 0 z=zero
submix z1500 1 1500 9 0 z1500=zero
submix z2000 1 2000 9 0 z2000=zero
source v0 u8 2 1000 0 4  > z2000
source v1 s16 2 1500 0 4 t1=tap > z1500
source v2 u8 4 1500 0 4 e2=gain,off e3=echo t4=tap > z1500
source v3 u8 3 2000 0 4 e5=sum,4 e6=echo t7=tap > z1500
matrix v0 z2000 2 1 0.5 1.517
matrix v1 z1500 2 1 0.25 2
matrix v3 z1500 4 1 -1 -1 0.25 1.3
submit v0 1 ramp:12582912 20
start v0
submit v1 2 imp:11 7
submit v1 3 imp:26 20
start v1
start v3
!6 stop v3 tails op=3
on loop v1 2 state v1
on voice- v1 1 submit v2 4 noise:69 15 play=6,2
!4 matrix v2 z1500 4 1 0 0.3 0.5 0.5
@4 start v0

scene r1000-6
passes 8
submix z 1 1000 9 0 z=zero
submix s0 2 1000 1 0 e1=gain e2=gain,off t3=tap > z
source v0 s16 2 1000 0 4 e4=sum,3 t5=tap > z s0
matrix s0 z 2 1 0.7 1
matrix v0 z 3 1 2 0 0.25
submit v0 1 noise:42 40 play=21,13
start v0
!3 matrix s0 z 2 1 0.922 0.3
!2 matrix v0 z 3 1 0.5 1.3 0.25 op=3
!7 channels s0 0.3 -1 op=2

scene r1001-5
passes 7
submix z 1 1000 9 0 z=zero
submix z1500 1 1500 9 0 z1500=zero
submix z2000 1 2000 9 0 z2000=zero
submix s0 1 1500 4 8 t1=tap > z2000:
source v0 s24 2 1000 8 4  > z:
filter s0 5 1 1.4
matrix v0 z 2 1 -1 0.3
filter v0 4 0.5 0.7
submit v0 1 const:1073741824 10 play=5,4 eos
submit v0 2 noise:18 10
start v0
@0 matrix v0 z 2 1 1.3 -1
!1 start v0
!6 start v0
@3 matrix v0 z 2 1 0.25 0.5
on voice- v0 3 start v0 op=1
!4 channels v0 1 1 op=1
@1 start v0
@3 matrix s0 z2000 1 1 1.3
on voice- v0 2 submit v0 3 noise:76 15 loop=10,1,255
@2 channels v0 0.3 1.3 op=2

scene r1001-13
passes 6
submix z 1 1000 9 0 z=zero
submix s0 1 1000 2 8 e1=echo t2=tap > z:
source v0 s16 6 1000 8 4 e3=gain e4=sum,3 t5=tap > s0:
source v1 s32 4 1000 8 4  > z s0:
source v2 f32 1 1000 0 4  > z:
source v3 s32 2 1000 0 4 t6=tap > z
filter s0 3 0.9 1
filter v0 5 0.9 1.4
filter v1 4 0.33 1
matrix v2 z 1 1 0.25
matrix v3 z 2 1 0.5 -1
start v0
submit v1 1 noise:55 7
start v1
submit v2 2 const:-1073741824 40
submit v2 3 wave:27 20
start v2
submit v3 4 imp:5 7 eos
submit v3 5 const:1073741824 40 loop=27,11,1
submit v3 6 imp:25 3
start v3
@4 stop v1
@5 matrix v2 z 1 1 0.873

scene r1002-0
passes 10
submix z 1 1000 9 0 z=zero
submix z1500 1 1500 9 0 z1500=zero
submix z2000 1 2000 9 0 z2000=zero
submix s0 2 1500 1 0 e1=tap t2=tap > z
source v0 s24 2 1000 0 4  > z2000
matrix s0 z 2 1 1.3 0.3
start v0
!6 volume v0 1.3
on voice- v0 1 submit v0 1 noise:8 3 eos
on voice- v0 2 submit v0 2 noise:37 7 play=0,3

scene r1002-5
passes 8
submix z 1 1000 9 0 z=zero
submix z1500 1 1500 9 0 z1500=zero
submix z2000 1 2000 9 0 z2000=zero
submix s0 1 1000 2 0 e1=gain e2=echo t3=tap > z1500
submix s1 1 1000 5 0 t4=tap > z2000
submix s2 6 1500 2 0 e5=gain,off t6=tap > z2000
source v0 s24 1 1000 0 4 e7=echo,off e8=tap t9=tap > z2000
matrix s1 z2000 1 1 1.3
submit v0 1 const:-1073741824 20 loop=6,7,255
on buffer- v0 4 volume v0 -1
on voice- v0 3 start v0
@6 volume s2 2
!2 channels v0 1.3
!5 matrix s1 z2000 1 1 0.3 op=3
@6 channels s1 1.3 op=3
@5 effect v0 2 on

scene r1003-2
passes 12
submix z 1 1000 9 0 z=zero
submix z1500 1 1500 9 0 z1500=zero
submix z2000 1 2000 9 0 z2000=zero
submix s0 2 1000 0 8 e1=gain e2=echo t3=tap > z
submix s1 2 1000 1 8 e4=echo t5=tap > z2000
source v0 u8 3 1000 8 4  > z s0 s1
source v1 s24 6 2000 8 4 e6=echo t7=tap > z1500
filter s0 5 0.1 1.4
filter s1 3 0.33 1.4
matrix v0 s0 3 2 2 0.537 2 1 1.3 -1
filter v0 4 0.9 0.7
filter v1 2 0.5 0.7
start v0
submit v1 1 noise:23 40
submit v1 2 const:1073741824 15 loop=8,6,2 eos
!10 flush v1
!7 commit 2
on voice- v1 3 matrix s1 z2000 2 1 0.5 0.25
on voice+ v0 2 start v0

scene r1003-3
passes 7
submix z 1 1000 9 0 z=zero
submix s0 6 1000 0 0 t1=tap > z
submix s1 4 1000 4 0 t2=tap > z
submix s2 1 1000 2 0 e3=sum,2 e4=sum,3 t5=tap > s1
source v0 f32 2 1000 0 4 e6=gain e7=tap t8=tap > z s1 s0
source v1 f32 2 1000 0 4 e9=gain e10=echo > z s1 s0
source v2 s16 1 1000 0 4 e11=gain,off e12=gain > s2
matrix v0 s1 2 4 0.344 0.5 1.514 0.7 0.3 1 0 -1.279
matrix v1 z 2 1 0 1
matrix v2 s2 1 1 0.3
start v0
start v2
!5 commit 3
!3 param v1 0 0.25 op=3
!1 volume v2 2 op=3
!0 commit 1

scene r1004-2
passes 10
submix z 1 1000 9 0 z=zero
submix s0 3 1000 3 0 t1=tap > z
source v0 f32 2 1000 0 4  > z
source v1 s32 3 1000 0 4  > z
source v2 u8 2 1000 0 4  > s0 z
submit v0 1 const:536870912 10 play=9,1
submit v0 2 const:-1073741824 20
start v0
submit v1 3 imp:2 15
start v1
submit v2 4 noise:95 15 loop=8,2,255
!1 flush v0
on voice+ v0 1 channels s0 0.25 2 2 op=1
@0 ratio v2 1
on stream- v0 2 matrix v0 z 2 1 1.3 0.25
@5 matrix v0 z 2 1 -1 1.385
on voice+ v2 4 matrix s0 z 3 1 1 0.5 -1
on loop v0 2 matrix v0 z 2 1 0.7 0.25
!2 volume s0 0.3

scene r1004-3
passes 10
submix z 1 1000 9 0 z=zero
submix z1500 1 1500 9 0 z1500=zero
submix z2000 1 2000 9 0 z2000=zero
submix s0 2 1000 0 0 e1=sum,4 e2=gain t3=tap > z1500
submix s1 6 1000 1 0 t4=tap > z
source v0 s24 2 1000 0 4  > z s1
matrix s1 z 6 1 -1 -1 0.7 0 1.3 0.7
submit v0 1 imp:9 15
on loop v0 1 matrix s0 z1500 4 1 0.25 0 0.25 0.5 op=2
@9 submit v0 2 ramp:-33554432 3 loop=1,1,2
on loop v0 3 volume s1 -1.015
@2 getmatrix s0 z1500 4 1
!8 stop v0
on buffer+ v0 1 channels v0 -1 2
!5 start v0
on stream- v0 3 param s1 0 1
!3 start v0
on buffer- v0 3 stop v0 tails

scene r1005-1
passes 6
submix z 1 1000 9 0 z=zero
source v0 f32 6 1000 8 4  > z:
source v1 s32 2 1000 8 4  > z
source v2 s16 4 1000 8 4 e1=tap t2=tap > z
source v3 s24 2 1000 8 4 e3=echo > z:
matrix v0 z 6 1 0.5 0 2 1.3 -1.743 -1
filter v0 1 0.9 0.7
matrix v1 z 2 1 0.25 0.3
filter v1 4 0.33 1
matrix v2 z 4 1 1.3 1.3 -1 1
filter v2 2 0.9 0.7
filter v3 5 0.9 0.7
submit v0 1 ramp:16777216 20 loop=6,14,255
submit v0 2 wave:37 40 loop=1,26,1
submit v0 3 const:-1073741824 20 loop=10,2,255 eos
start v0
submit v1 4 const:536870912 3 eos
submit v1 5 ramp:16777216 7
submit v1 6 noise:40 15 play=0,5
start v1
submit v2 7 noise:77 7 loop=5,1,255 eos
!5 matrix v0 z 6 1 0.305 -1 0.5 0.7 0.3 -1 op=3
!0 volume v3 2
@1 matrix v0 z 6 1 0.7 -0.515 1.3 0.25 1 0
@5 start v3
!1 submit v3 8 const:536870912 10 play=3,6
on buffer- v0 1 ratio v2 3

scene r1005-2
passes 12
submix z 1 1000 9 0 z=zero
submix z1500 1 1500 9 0 z1500=zero
submix z2000 1 2000 9 0 z2000=zero
source v0 u8 3 1000 0 4  > z
matrix v0 z 3 1 0.5 0.3 0
submit v0 1 imp:20 20
start v0
on loop v0 3 matrix v0 z 3 1 0.25 0 2 op=2
!5 ratio v0 1

scene r1006-1
passes 11
submix z 1 1000 9 0 z=zero
submix s0 2 1000 5 0 e1=sum,2 t2=tap > z:
source v0 f32 6 1000 0 4 t3=tap > s0 z
matrix s0 z 2 1 0 0.7
start v0
@10 submit v0 1 ramp:-33554432 20
on buffer- v0 1 matrix s0 z 2 1 0.5 1
on voice- v0 2 state v0
@8 start v0
@7 volume v0 2
!0 channels v0 0.7 0.5 0.5 0.5 1.3 0.25
on loop v0 4 matrix s0 z 2 1 1.3 2
on voice- v0 1 eos v0
on buffer- v0 3 matrix v0 s0 6 2 1.3 1.3 2 1.3 0.7 0.611 0.7 1.3 1.3 0.7 1 1.3 op=3
on loop v0 2 flush v0

scene r1006-3
passes 7
submix z 1 1000 9 0 z=zero
submix z1500 1 1500 9 0 z1500=zero
submix z2000 1 2000 9 0 z2000=zero
submix s0 6 1500 3 0 e1=sum,2 e2=tap,off t3=tap > z1500
submix s1 6 1500 5 0 e4=echo,off e5=echo t6=tap > z1500
submix s2 2 1000 5 0 t7=tap > z1500
source v0 u8 2 2000 0 4  > s2 z
matrix s0 z1500 2 1 0.5 -1
matrix s1 z1500 6 1 1 0 1.3 0.7 1.188 0
matrix v0 s2 2 2 0.25 0.25 0.316 1.3
submit v0 1 wave:51 3 loop=2,1,1 eos
submit v0 2 wave:26 15
start v0
on buffer- v0 4 start v0
@2 submit v0 3 wave:52 10 loop=2,3,3
@3 start v0
@5 flush v0

scene r1007-4
passes 6
submix z 1 1000 9 0 z=zero
submix s0 2 1000 1 0 e1=echo,off e2=sum,3 t3=tap > z
submix s1 4 1000 5 0 t4=tap > z
source v0 u8 1 1000 0 4 e5=tap e6=echo > s1 s0 z
matrix s1 z 4 1 2 1.3 0.7 0
matrix v0 s0 1 2 0 2
submit v0 1 imp:25 3
start v0
on voice+ v0 4 volume v0 1.371
@4 volume s0 0.25 op=3
!3 param s0 1 -1 op=1
!1 matrix s0 z 3 1 2 0 1.3
!1 channels s1 0.7 0.7 1.073 0 op=3

scene r1007-6
passes 11
submix z 1 1000 9 0 z=zero
submix s0 4 1000 3 0 t1=tap > z
submix s1 1 1000 3 0 t2=tap > z
submix s2 6 1000 4 0 t3=tap > z
source v0 f32 4 1000 0 4 t4=tap > s2 z s1
source v1 f32 1 1000 0 4  > z
matrix s0 z 4 1 1.246 2 0.5 0.3
matrix s1 z 1 1 1
matrix s2 z 6 1 -1 0.3 1.804 2 0.25 0
matrix v0 s1 4 1 0.3 1.3 1 0.5
matrix v1 z 1 1 0.3
submit v0 1 wave:46 20
submit v1 2 wave:6 40
submit v1 3 noise:27 3
start v1
@0 channels s0 1 0.3 0.5 2
@5 volume v0 1.3
@9 matrix s0 z 4 1 0 1 0.5 0.25

scene r1008-1
passes 10
submix z 1 1000 9 0 z=zero
submix z1500 1 1500 9 0 z1500=zero
submix z2000 1 2000 9 0 z2000=zero
submix s0 1 1500 3 0 t1=tap > z2000
submix s1 2 1000 4 0 t2=tap > z
submix s2 4 1500 5 0 t3=tap > z1500
source v0 s32 2 1000 0 4 e4=gain e5=tap > z2000
matrix s2 z1500 4 1 1 1 -1 -1
submit v0 1 imp:13 7 play=3,1
submit v0 2 wave:37 3
submit v0 3 ramp:12582912 7 loop=0,2,2
!3 start v0
@8 volume s2 -1 op=1
@6 volume s2 0 op=2
@3 volume v0 -1
@6 submit v0 4 wave:8 7 play=3,1
!9 start v0
!1 exitloop v0 op=2
@6 volume s1 2
@4 start v0

scene r1008-4
passes 6
submix z 1 1000 9 0 z=zero
submix z1500 1 1500 9 0 z1500=zero
submix z2000 1 2000 9 0 z2000=zero
submix s0 2 1500 0 0 t1=tap > z2000
source v0 s32 1 2000 0 4 e2=gain e3=tap,off t4=tap > z2000
source v1 s32 1 1500 0 4  > z
source v2 s32 2 1000 0 4  > z2000
matrix v1 z 1 1 0.3
matrix v2 z2000 2 1 0 1.3
submit v0 1 const:536870912 10
submit v0 2 ramp:-33554432 3
submit v0 3 wave:51 10 play=0,6 eos
start v0
start v1
start v2
@0 commit 1
@0 ratio v2 1 op=2
on voice+ v0 1 matrix s0 z2000 2 1 -0.391 0.5
!1 channels v1 -0.161
!2 channels s0 0.7 1.3
@2 matrix v0 z2000 1 1 0.7 op=3

scene r1009-0
passes 7
submix z 1 1000 9 0 z=zero
submix s0 6 1000 3 0 t1=tap > z
submix s1 1 1000 0 0 t2=tap > s0 z
submix s2 4 1000 4 0 t3=tap > z
submix s3 1 1000 4 0 e4=gain t5=tap > z
source v0 u8 2 1000 0 4  > s2 s0
source v1 u8 2 1000 0 4  > s1 s2 z
matrix s2 z 4 1 0.25 -1 1.3 -1
matrix s3 z 1 1 2
submit v0 1 imp:24 7
start v0
submit v1 2 noise:17 3
submit v1 3 noise:69 3
!1 ratio v0 2
on buffer- v0 2 submit v0 4 ramp:-33554432 3
!0 state v0
@4 state v1
@2 channels s1 0.3 op=1
@1 matrix s3 z 1 1 0
!4 submit v0 5 imp:10 10 loop=0,5,255
on stream- v0 4 matrix v1 s2 2 4 0 0.3 0.25 1.3 0.5 0.7 0.7 0.7 op=1
@2 submit v1 6 ramp:16777216 15
@6 volume s2 0

scene r1009-1
passes 8
submix z 1 1000 9 0 z=zero
submix s0 3 1000 4 0 t1=tap > z
submix s1 3 1000 1 8 t2=tap > z: s0
submix s2 1 1000 3 0 t3=tap > z: s0
submix s3 3 1000 0 0 t4=tap > s2 s0
source v0 f32 2 1000 8 4  > s1 z:
source v1 s24 1 1000 8 4 t5=tap > s1 s0: z:
filter s1 3 0.9 1
matrix s3 s0 3 3 0.5 0.075 0.7 -1 2 -1 1.3 0.25 1.3
matrix v0 s1 2 3 0.7 2 0.3 -1 0.3 0.3
filter v0 1 0.9 1.4
matrix v1 s0 1 3 0.5 0 1.3
filter v1 2 0.1 1.4
submit v1 1 const:1073741824 40 play=22,14
start v1
on stream- v1 2 volume s3 1.3
on buffer- v1 2 submit v1 2 imp:10 15
@0 commit 3
on voice+ v0 2 exitloop v0
on voice+ v1 2 matrix s2 z 1 1 1
@2 flush v0
@5 state v0
!5 matrix s2 z 1 1 1.3
on stream- v0 2 stop v0 tails op=3

scene r1010-0
passes 11
submix z 1 1000 9 0 z=zero
submix z1500 1 1500 9 0 z1500=zero
submix z2000 1 2000 9 0 z2000=zero
submix s0 2 1500 0 0 t1=tap > z1500
submix s1 6 2000 3 0 e2=echo e3=gain t4=tap > z
submix s2 6 2000 4 0 t5=tap > z1500
submix s3 3 2000 4 0 t6=tap > z2000
source v0 u8 3 1000 0 4  > s2
source v1 s16 1 2000 0 4 t7=tap > z
matrix s1 z 6 1 1.3 2 1 0.3 0 1
start v0
submit v1 1 ramp:16777216 20 play=15,4
submit v1 2 noise:5 10 loop=1,9,1
submit v1 3 const:1073741824 7
start v1
@4 volume s3 0.25 op=2
!2 stop v0
on voice- v0 1 commit 2
!10 submit v1 4 const:536870912 15
@8 getmatrix s2 z1500 6 1
@10 flush v0
@2 matrix s2 z1500 6 1 0.5 -1 0.3 0.5 1.3 0.3
on buffer+ v1 4 matrix v1 z 1 1 0.25 op=1
on voice- v1 4 submit v0 5 const:1073741824 3
on voice- v1 3 ratio v0 1 op=3

scene r1010-4
passes 11
submix z 1 1000 9 0 z=zero
submix z1500 1 1500 9 0 z1500=zero
submix z2000 1 2000 9 0 z2000=zero
submix s0 1 1500 2 8 t1=tap > z1500:
submix s1 6 2000 4 8 t2=tap > z2000
source v0 u8 4 1000 0 4 e3=tap > s1 z2000:
filter s0 3 0.9 0.7
matrix s1 z2000 6 1 0.5 2 0.3 0.3 -1 0.7
filter s1 4 0.1 0.7
submit v0 1 imp:10 20
@2 matrix s1 z2000 6 1 0.765 0.897 0.36 1 -1 1
@6 channels v0 0.25 0 0.7 2
on voice- v0 4 volume s1 1
!1 matrix v0 s1 4 6 0.5 2 0.7 1 0.7 2 0.25 1 0.25 0.558 0.3 1.098 0.25 0 0.25 1.3 0.5 1 -1 2 -0.645 0.5 1.3 0.25
@3 volume s0 0.3
@6 commit 2
on buffer+ v0 4 flush v0

scene r1011-9
passes 10
submix z 1 1000 9 0 z=zero
submix s0 6 1000 4 0 e1=echo t2=tap > z
source v0 s24 2 1000 8 4 e3=sum,1 > s0
source v1 s32 2 1000 8 4  > s0: z
filter v0 3 1 1
matrix v1 s0 2 2 -1 -1 0.7 2
filter v1 4 1 1
submit v0 1 imp:4 15
start v0
start v1
@4 channels s0 0.5 1 0.7 1 2 -1.085
@1 matrix v0 s0 1 6 1 1 0.5 0.5 0.3 1.3
on buffer- v0 2 volume v1 0.7
!7 volume v1 1.3
@4 matrix s0 z 6 1 -0.87 0.3 0 0.5 1.3 0.172

scene r1011-11
passes 6
submix z 1 1000 9 0 z=zero
submix s0 2 1000 2 0 t1=tap > z
submix s1 1 1000 2 0 t2=tap > z
source v0 s32 2 1000 0 4 t3=tap > s0
source v1 u8 1 1000 0 4  > z s0
source v2 s32 2 1000 0 4 e4=sum,2 > s1 z
source v3 f32 6 1000 0 4 e5=sum,2 t6=tap > s0
source v4 s32 3 1000 0 4  > s1
matrix v0 s0 2 2 2 -1 0.7 0.25
matrix v4 s1 3 1 -1 0.3 -1
submit v0 1 wave:9 15 loop=2,9,3
submit v0 2 const:536870912 15
submit v1 3 wave:57 3
submit v1 4 wave:51 15 loop=10,5,255
start v1
start v2
submit v3 5 imp:20 20 loop=18,1,1
start v3
submit v4 6 imp:25 20 play=7,4 eos
start v4
!4 matrix v4 s1 3 1 0.5 0.3 -1
@1 volume s1 1.3
@0 effect v3 1 on
!5 start v1
!3 state v0
on voice- v3 3 state v3
!5 channels v2 -1.337 2
!2 submit v4 7 noise:29 10
on buffer- v1 1 ratio v3 2 op=2

scene r1012-2
passes 6
submix z 1 1000 9 0 z=zero
submix z1500 1 1500 9 0 z1500=zero
submix z2000 1 2000 9 0 z2000=zero
source v0 s32 1 2000 0 4 t1=tap > z2000
source v1 s32 1 2000 0 4 e2=echo e3=sum,1 t4=tap > z
matrix v0 z2000 1 1 -1
matrix v1 z 1 1 0.7
start v0
start v1
!5 matrix v0 z2000 1 1 0.391
@2 volume v0 0.25
!5 submit v1 1 wave:38 10
on stream- v1 2 effect v1 0 on
on stream- v1 4 channels v1 0.3
on voice- v0 3 getmatrix v0 z2000 1 1
on stream- v0 1 matrix v1 z 1 1 0.7

scene r1012-3
passes 6
submix z 1 1000 9 0 z=zero
submix s0 1 1000 2 0 t1=tap > z
source v0 f32 4 1000 0 4 t2=tap > z s0
source v1 s16 6 1000 0 4  > z s0
submit v0 1 noise:99 40 play=5,15
submit v0 2 imp:5 15
submit v0 3 ramp:-33554432 3 loop=2,1,2
start v0
submit v1 4 imp:9 3
submit v1 5 const:536870912 20
start v1
on buffer+ v1 3 start v0
@2 submit v0 6 const:536870912 10
@5 stop v1
on stream- v0 3 volume v1 0.3
on loop v1 4 ratio v1 3
!2 volume s0 1.3
@3 matrix s0 z 1 1 -1.61

scene r1013-0
passes 9
submix z 1 1000 9 0 z=zero
submix z1500 1 1500 9 0 z1500=zero
submix z2000 1 2000 9 0 z2000=zero
submix s0 3 1000 4 0 e1=gain t2=tap > z1500
source v0 s24 4 1500 0 4 t3=tap > z s0
submit v0 1 ramp:-33554432 10 loop=2,7,1
submit v0 2 const:-1073741824 15
submit v0 3 wave:28 10 play=4,3
start v0
@4 volume v0 0.25
!6 start v0
!8 matrix v0 z 4 1 -1 1.3 -1 0
!3 matrix s0 z1500 3 1 1 0.546 0.25
@6 volume v0 0.3
on voice- v0 1 flush v0
!8 submit v0 4 const:536870912 15
on stream- v0 2 start v0

scene r1013-2
passes 7
submix z 1 1000 9 0 z=zero
submix z1500 1 1500 9 0 z1500=zero
submix z2000 1 2000 9 0 z2000=zero
submix s0 1 2000 5 0 t1=tap > z1500
source v0 s32 6 1000 0 4 e2=sum,1 e3=sum,4 > z2000 s0
source v1 s24 2 1500 0 4 t4=tap > z
source v2 s32 2 1500 0 4  > z1500
matrix s0 z1500 1 1 2
matrix v0 s0 4 1 0.5 -0.193 2 0.721
matrix v2 z1500 2 1 -1.117 1.3
start v0
submit v1 1 noise:42 7
submit v1 2 noise:72 7
start v1
submit v2 3 ramp:-33554432 7
start v2
!4 volume s0 0
on voice- v2 1 stop v2
@6 matrix v2 z1500 2 1 0.5 -1
@0 channels s0 1.3
@2 channels v2 1.093 -1.171 op=2
@0 volume v1 0

scene r1014-1
passes 10
submix z 1 1000 9 0 z=zero
submix s0 1 1000 4 8 t1=tap > z
submix s1 1 1000 0 8 t2=tap > z: s0
source v0 s16 4 1000 0 4  > z:
filter s0 5 1 1
matrix s1 z 1 1 0.25
filter s1 5 0.9 1
submit v0 1 const:536870912 7 play=4,2
submit v0 2 wave:29 7
submit v0 3 const:1073741824 40 eos
start v0
@7 start v0 op=1
on stream- v0 4 flush v0
!3 volume s0 0.7
!7 volume v0 0
on voice- v0 2 channels v0 0.3 1.3 2 0.5 op=2

scene r1014-2
passes 6
submix z 1 1000 9 0 z=zero
submix z1500 1 1500 9 0 z1500=zero
submix z2000 1 2000 9 0 z2000=zero
submix s0 1 1500 4 0 t1=tap > z
submix s1 3 1000 3 0 t2=tap > s0 z1500
source v0 f32 3 2000 0 4  > z2000
source v1 u8 2 1500 0 4  > z1500 s0
source v2 s16 2 1000 0 4 t3=tap > s0
matrix s1 z1500 3 1 0.522 1 -1
matrix v1 z1500 2 1 0.5 1.526
submit v0 1 const:536870912 15
submit v0 2 const:1073741824 15
submit v0 3 const:536870912 3
start v0
submit v1 4 wave:41 3
submit v1 5 imp:6 7 play=2,1
submit v1 6 const:536870912 3 play=0,2
start v1
submit v2 7 ramp:12582912 15
submit v2 8 noise:24 40 loop=22,15,1
submit v2 9 const:1073741824 20 loop=7,8,1
start v2
!4 channels v1 2 -0.627
!4 ratio v0 2
@5 channels v1 0.7 1.3
@4 submit v0 10 noise:33 40 eos
@5 matrix v0 z2000 3 1 0.7 0.7 0
!2 submit v0 11 wave:38 10
@2 stop v2

scene r300-0
passes 10
submix z 1 1000 9 0 z=zero
submix s0 3 1000 2 0 t1=tap > z
submix s1 2 1000 3 0 t2=tap > z
submix s2 3 1000 4 0 t3=tap > z
source v0 u8/3 1 1000 0 4 e4=echo t5=tap > s0 s1 s2
source v1 s16/3f 4 1000 0 4 e6=gain t7=tap > s2 s0 s1
source v2 u8 2 2205 0 4  > z
source v3 s16 3 1000 0 4  > s0 s2
source v4 s24/3 1 1000 0 4  > s2 s1 s0
matrix s1 z 2 1 0.3 2
matrix v1 s1 4 2 1.3 0.25 2 0.5 -1 1 0.25 2
matrix v3 s2 3 3 -0.651 0.25 -0.6 2 -0.64 -1 1.3 0.25 0.25
start v0
start v1
start v2
start v3
submit v4 1 noise:48 10 play=5,3
start v4
!1 routes v0 s1 s2
!1 rate v2 1500
!3 routes v0 s0 s2
!5 routes v1 s0 s1 z
@9 param s0 0 0
!1 matrix s1 z 2 1 0.7 1
on loop v1 4 param s1 0 -0.224
@6 matrix s2 z 3 1 0.5 -1 -0.149
!0 submit v3 2 wave:55 15 loop=6,6,1
@2 ratio v3 3
!8 matrix v4 s2 1 2 0.25 -1
@6 submit v1 3 noise:79 3
@7 matrix v3 s2 3 3 -1 2 0 1.3 0 1 1.3 0.3 0
@3 state v3

scene r300-1
passes 10
submix z 1 1000 9 0 z=zero
submix s0 1 1000 0 8 t1=tap > z
submix s1 2 1000 3 0 t2=tap > z:
submix s2 6 1000 1 8 e3=echo t4=tap > s1
submix s3 2 1000 2 8 t5=tap > z
source v0 f32/33 1 1000 0 4 e6=gain e7=tap,off t8=tap > s0 s1: s2
source v1 f32 2 1000 8 4 e9=echo e10=sum,4 t11=tap > s3 s0:
source v2 s16 4 1000 8 4 e12=gain e13=gain > s1
source v3 s32/60f 1 1000 8 4 e14=gain t15=tap > s2 z:
filter s0 2 1 1
matrix s2 s1 6 2 -1 0.5 -1 0.5 0.3 2 1.3 1 1.3 0.25 1 1.3
filter s2 5 0.33 1
filter s3 2 0.33 1.4
matrix v0 s2 1 6 -1 1.3 0.5 0.489 0.5 2
matrix v1 s3 4 2 2 0.5 -1 2 0.25 1.659 2 -1.338
filter v1 0 1 1.4
filter v2 0 0.33 1
filter v3 5 0.33 1
start v0
start v1
submit v2 1 wave:51 7
start v3
!1 destroy s2
!6 source n16 f32 3 1000 0 4 t17=tap > s0 z
!6 submit n16 77 wave:34 60
!6 start n16
!7 routes v0 s1:
@1 stop v0
@1 matrix n16 z 3 1 0.7 1.254 0.5
@8 submit v1 2 imp:13 7 play=5,1
on stream- n16 3 start v2
on voice+ v3 3 flush v1

scene r301-0
passes 9
submix z 1 1000 9 0 z=zero
submix z3000 1 3000 9 0 z3000=zero
submix z4400 1 4400 9 0 z4400=zero
submix s0 3 3000 5 0 e1=gain,off e2=sum,3,off t3=tap > z
source v0 u8/33 2 4400 0 4 e4=tap > z3000
source v1 u8/33 2 8000 0 4 e5=echo,off e6=echo > s0
start v0
submit v1 1 imp:8 3 eos
submit v1 2 wave:20 20 play=7,1
submit v1 3 imp:0 10
start v1
!2 routes s0 z
!5 chain v1 t7=tap
!5 chain v1 t8=tap
!8 commit 2
@5 submit v0 4 wave:37 10 loop=1,9,255

scene r301-1
passes 6
submix z 1 1000 9 0 z=zero
submix z1500 1 1500 9 0 z1500=zero
submix z2000 1 2000 9 0 z2000=zero
submix s0 2 1500 4 0 t1=tap > z1500
source v0 s16/3 1 1000 0 4  > z2000
source v1 s24/60f 4 1500 0 4  > z
source v2 s16 1 8000 0 4 e2=gain t3=tap > z
matrix s0 z1500 2 1 1.3 1.3
matrix v0 z2000 1 1 -1
matrix v1 z 4 1 -0.696 0.5 0.5 2
submit v0 1 imp:15 20 eos
submit v0 2 ramp:12582912 7
start v0
submit v1 3 ramp:12582912 3 play=2,1
submit v2 4 ramp:-33554432 10 loop=7,2,3
start v2
!1 destroy s0
on buffer+ v1 3 volume v0 0.5
!4 matrix s0 z1500 2 1 -1.275 0.7
!5 channels v0 -1
@4 effect s0 0 on
!0 start v2
on voice- v2 4 channels v1 -1 0 1 0.25
@4 stop v2
on loop v2 4 matrix v0 z2000 1 1 0.25

scene r302-0
passes 10
submix z 1 1000 9 0 z=zero
submix z4400 1 4400 9 0 z4400=zero
submix z3000 1 3000 9 0 z3000=zero
submix s0 2 4400 0 0 t1=tap > z
source v0 f32 4 1323 0 4 e2=gain e3=tap > z3000
matrix s0 z 2 1 0.3 -1
start v0
!3 submix n4 3 4400 5 0 t5=tap > z
!4 routes s0 n4 z4400
!6 chain s0 e6=gain e7=echo,off t8=tap
@7 matrix n4 z 3 1 2 0.7 2
!4 volume v0 0.7
@2 submit v0 1 imp:11 40 loop=3,37,255
on buffer- v0 3 submit v0 2 noise:89 3 loop=0,1,255
on loop v0 1 submit v0 3 imp:25 15 loop=5,8,255 eos
@9 matrix n4 z 3 1 0 0 0.3
@2 commit 1
on stream- v0 4 matrix n4 z 3 1 0.25 0.7 2
@4 matrix v0 z3000 4 1 1 -1 1.3 1
!4 volume v0 2

scene r302-3
passes 12
submix z 1 1000 9 0 z=zero
submix s0 1 1000 1 0 t1=tap > z
submix s1 1 1000 2 0 t2=tap > z
source v0 s24 2 1000 0 4 e3=echo > s1 s0 z
source v1 f32/3 3 1000 0 4  > z s1
source v2 s16 1 1000 0 4 t4=tap > z s0 s1
source v3 s32/f 1 1000 0 4 e5=gain,off e6=sum,3 t7=tap > s1 s0
matrix s1 z 1 1 0
matrix v0 s0 2 1 -0.133 -1
matrix v3 s1 3 1 1 0.25 0
start v0
submit v1 1 const:536870912 15
submit v1 2 noise:12 3
submit v1 3 ramp:16777216 7 play=6,1
start v1
submit v2 4 wave:38 3
submit v2 5 ramp:16777216 3
submit v2 6 ramp:16777216 7
start v2
submit v3 7 const:-1073741824 3 loop=1,1,255
submit v3 8 ramp:-33554432 10 eos
!1 chain v1 e8=tap,off t9=tap
!1 submix n10 1 1000 3 0 t11=tap > z
!4 chain s1 e12=echo t13=tap
!5 routes v0 s0 n10
!11 routes n10 z n10 s0
@0 volume s1 1.3
on buffer+ v3 3 channels v0 2 0.7

scene r304-0
passes 7
submix z 1 1000 9 0 z=zero
submix s0 1 1000 0 0 t1=tap > z
submix s1 2 1000 0 0 e2=gain t3=tap > z
submix s2 2 1000 3 0 e4=sum,3,off e5=echo t6=tap > z
source v0 u8 2 1323 0 4 e7=tap t8=tap > s0 z
source v1 s24 1 1000 0 4  > s0
source v2 u8 1 1000 0 4  > s0 s1
source v3 u8/3f 2 1000 0 4  > z s0 s1
source v4 s24/3 2 2205 0 4  > s0 s1
matrix s2 z 3 1 1.638 1.512 0.5
matrix v0 s0 2 1 1.3 0.5
matrix v1 s0 1 1 0.3
matrix v2 s1 1 2 1.135 0
matrix v3 s1 2 2 -0.141 0.5 2 2
submit v0 1 noise:76 10
start v0
submit v1 2 noise:14 3
submit v1 3 imp:10 40 loop=32,6,3
submit v1 4 imp:27 40 play=27,8
start v1
start v2
submit v3 5 ramp:16777216 7
submit v3 6 ramp:16777216 3 play=2,1
submit v3 7 const:536870912 3 loop=0,2,2
start v3
submit v4 8 imp:26 20
start v4
!1 routes v4 s0 s2 z
!3 routes v3 s0
!3 eos v4
@4 start v2
on stream- v4 1 exitloop v4
!3 matrix v1 s0 1 1 0.25
!1 submit v2 9 const:1073741824 7 eos
on voice- v1 1 ratio v4 3

scene r304-1
passes 7
submix z 1 1000 9 0 z=zero
submix z1500 1 1500 9 0 z1500=zero
submix z1100 1 1100 9 0 z1100=zero
submix s0 3 1100 0 0 t1=tap > z1100
source v0 s32 1 1000 0 4 t2=tap > z1500
source v1 s16 4 1500 8 4 e3=echo e4=sum,1 t5=tap > z
source v2 s16/3f 1 1100 0 4 e6=gain,off e7=gain t8=tap > z1500
source v3 s24/4 3 1000 8 4 e9=echo > s0
matrix v1 z 1 1 0.3
filter v1 2 0.9 1
matrix v3 s0 3 3 1 -1.984 1.93 -1.838 -0.862 -0.35 0.7 0.3 0.722
filter v3 0 1 1.4
submit v0 1 wave:43 20
submit v0 2 const:1073741824 10
start v0
submit v1 3 ramp:-33554432 3 play=0,1
start v1
start v2
submit v3 4 noise:26 7 loop=4,1,3
submit v3 5 noise:64 15 loop=1,2,1
submit v3 6 noise:54 3 play=0,2
start v3
!6 routes v2 z1500:
on loop v1 2 eos v3
!5 submit v0 7 wave:33 10
!6 matrix v1 z 1 1 0.25
@2 start v0

scene r305-2
passes 6
submix z 1 1000 9 0 z=zero
submix z3000 1 3000 9 0 z3000=zero
submix z1500 1 1500 9 0 z1500=zero
submix s0 6 3000 2 0 t1=tap > z3000
submix s1 6 3000 2 0 e2=sum,4 e3=tap t4=tap > z3000
submix s2 2 1000 1 0 e5=gain,off t6=tap > z1500
submix s3 2 1000 3 0 t7=tap > z3000
source v0 f32 1 1000 0 4 t8=tap > z1500
source v1 f32/f 3 1000 0 4  > s1 z3000 s0
matrix s2 z1500 2 1 -1.93 0.3
matrix v0 z1500 1 1 0.5
submit v0 1 ramp:-33554432 10 play=5,5
submit v0 2 const:-1073741824 10 loop=8,2,1
submit v0 3 imp:27 20
start v0
start v1
!2 routes s3 z3000
!2 destroy v0
!3 source n12 f32 3 3000 0 4 e13=gain e14=echo,off t15=tap > s3 s2
!3 submit n12 77 const:1073741824 60
!3 start n12
!3 chain v0 t16=tap
!5 chain n12 t17=tap
on loop v1 3 state v1
!2 eos n12
on stream- v0 2 start v1
!4 submit v0 4 wave:57 10
on loop n12 3 volume s3 1
@3 submit n12 5 wave:10 20 loop=13,4,3 eos
on voice- v1 4 exitloop n12
!5 volume n12 2
!5 commit 3

scene r305-4
passes 9
submix z 1 1000 9 0 z=zero
submix z3000 1 3000 9 0 z3000=zero
submix z2000 1 2000 9 0 z2000=zero
submix s0 1 2000 2 0 t1=tap > z
submix s1 4 3000 2 0 t2=tap > z
source v0 u8 2 1323 0 4  > z2000
source v1 s32 6 2205 0 4 e3=tap > z
matrix v1 z 6 1 0.7 0.7 0.7 -1.931 0.7 0.3
submit v0 1 wave:56 7 play=3,1
start v0
submit v1 2 const:-1073741824 15 loop=9,2,2
submit v1 3 wave:12 3
start v1
!1 routes v1 s0
!6 source n4 f32 1 2000 0 4 t5=tap > z
!6 submit n4 77 ramp:12582912 60
!6 start n4
!8 routes v1 s1
@8 commit 2
@1 submit v0 4 ramp:16777216 15 eos
on buffer+ n4 1 matrix s0 z 1 1 2
on buffer- n4 4 stop v0

scene r306-0
passes 9
submix z 1 1000 9 0 z=zero
submix z2000 1 2000 9 0 z2000=zero
submix z1100 1 1100 9 0 z1100=zero
submix s0 4 2000 3 0 e1=tap e2=echo,off t3=tap > z1100
source v0 u8 4 1100 0 4 e4=gain > z1100
source v1 s32 1 2205 0 4  > z1100
source v2 s16/f 4 1100 0 4 e5=echo e6=tap > s0 z2000
source v3 s16 3 2000 0 4  > z
source v4 s16/3 2 2205 0 4  > z
matrix s0 z1100 4 1 0.25 0 1 0.5
matrix v1 z1100 1 1 1
matrix v2 s0 4 4 -1.609 1.3 2 1.3 1 2 0.3 2 2 0.7 1.3 -1 0.7 1 1 1.3
matrix v4 z 2 1 0 1.3
submit v0 1 imp:8 10 play=7,2
submit v0 2 imp:7 7
start v0
submit v1 3 ramp:12582912 15
submit v1 4 noise:90 3
submit v1 5 noise:44 3 eos
start v1
submit v3 6 ramp:-33554432 3 loop=0,3,1
start v3
submit v4 7 const:1073741824 20 play=3,17
!0 routes s0 z
!4 chain s0 t7=tap
!0 channels v2 -1 0 1.3 0.5
@7 submit v1 8 ramp:-33554432 3

scene r306-5
passes 8
submix z 1 1000 9 0 z=zero
submix z4800 1 4800 9 0 z4800=zero
submix z1500 1 1500 9 0 z1500=zero
submix s0 1 4800 2 0 e1=gain,off e2=gain t3=tap > z4800
submix s1 1 1000 3 0 e4=tap t5=tap > z4800
source v0 s32 6 1500 0 4 t6=tap > s1 z
source v1 u8 2 1000 0 4  > z
source v2 s32 2 1500 0 4 t7=tap > z1500
source v3 s24/3 6 4410 0 4 e8=gain > s1 z
matrix s0 z4800 1 1 2
matrix s1 z4800 1 1 -1
matrix v0 s1 6 1 0 1.3 -1 0.25 -1 0.25
start v0
submit v1 1 noise:31 3
submit v1 2 const:536870912 15
submit v1 3 imp:18 10
start v1
start v2
start v3
!2 routes v2 z1500
!6 source n9 f32 3 4800 0 4 e10=sum,1,off e11=sum,2 t12=tap > s1 z
!6 submit n9 77 const:536870912 60
!6 start n9
!7 routes v3 s1 z
@2 matrix v0 s1 6 1 2 0.25 0.388 0.517 0.3 0.7
!3 stop n9
@6 eos v1
@7 submit n9 4 noise:56 40
!1 submit v2 5 const:536870912 20 loop=15,3,255

scene r307-0
passes 11
submix z 1 1000 9 0 z=zero
submix z4800 1 4800 9 0 z4800=zero
submix z1100 1 1100 9 0 z1100=zero
submix s0 1 1100 2 0 e1=echo,off e2=sum,3 t3=tap > z4800
submix s1 4 1000 5 0 t4=tap > z
submix s2 1 1000 4 0 e5=tap e6=echo t7=tap > z4800
source v0 f32 1 1100 0 4  > s2 z
matrix s0 z4800 3 1 0.5 -1 0.25
matrix s1 z 4 1 -1 -1.704 1.3 -1.539
matrix s2 z4800 1 1 0.25
start v0
!1 source n8 f32 2 1100 0 4 t9=tap > z4800
!1 submit n8 77 const:-1073741824 60
!1 start n8
!2 chain s2 e10=gain t11=tap
!5 routes s0 z4800
@6 exitloop n8
!1 start v0
@4 start n8
!4 matrix n8 z4800 2 1 2 1.529

scene r307-4
passes 10
submix z 1 1000 9 0 z=zero
source v0 u8 2 1000 0 4  > z
source v1 u8 1 1000 0 4 t1=tap > z
source v2 f32 2 1000 0 4 t2=tap > z
source v3 f32 2 1323 0 4  > z
source v4 s16 4 1000 0 4 t3=tap > z
matrix v4 z 4 1 1.3 1.3 1 -1
submit v0 1 imp:28 40
start v0
submit v1 2 noise:14 20 play=12,4
submit v1 3 noise:45 10 play=4,3
submit v1 4 imp:20 10 play=2,7
submit v2 5 imp:0 40
submit v3 6 const:536870912 3
submit v3 7 const:1073741824 7
submit v3 8 const:536870912 40
start v3
start v4
!7 chain v3 e4=tap e5=echo t6=tap
@0 commit 3
@2 start v4
@5 start v3
!9 submit v1 9 wave:26 3 play=0,1
!1 eos v4

scene r308-0
passes 7
submix z 1 1000 9 0 z=zero
submix s0 2 1000 4 0 e1=sum,3 t2=tap > z:
submix s1 2 1000 0 0 e3=echo t4=tap > s0: z
source v0 f32 3 2205 0 4 e5=gain e6=sum,3 t7=tap > s1:
source v1 u8 1 1000 8 4 t8=tap > z
source v2 s32/33 2 1000 8 4  > z s0
source v3 u8/4 2 1000 0 4 t9=tap > s0 z s1:
matrix s0 z 3 1 1.3 0.25 0.7
matrix s1 z 2 1 0.7 1
matrix v0 s1 3 1 0.7 0 1
filter v1 4 0.5 1
matrix v2 s0 2 2 1.3 -1 0.7 2
filter v2 4 0.5 1
matrix v3 s1 2 2 -0.712 0.25 2 0
submit v0 1 ramp:12582912 3 play=0,2
submit v0 2 ramp:16777216 7 play=5,1 eos
submit v0 3 wave:49 10 play=4,3
submit v1 4 noise:34 7 play=0,5
submit v1 5 ramp:-33554432 7
start v1
submit v2 6 imp:16 7 eos
start v2
submit v3 7 wave:34 7 eos
submit v3 8 wave:25 10
submit v3 9 imp:24 3
!5 source n10 f32 1 1000 0 4 t11=tap > z
!5 submit n10 77 ramp:-33554432 60
!5 start n10
on stream- v3 3 volume s1 2
!3 flush n10
@4 channels v0 0.7 0.3 2

scene r308-1
passes 8
submix z 1 1000 9 0 z=zero
submix z2000 1 2000 9 0 z2000=zero
submix z3000 1 3000 9 0 z3000=zero
submix s0 2 1000 0 0 t1=tap > z3000
source v0 s32/33 1 3000 0 4  > z3000
source v1 s16 1 3000 0 4  > z3000
source v2 s24 3 2000 0 4  > s0 z
matrix s0 z3000 2 1 -1.818 0.7
matrix v2 z 3 1 0.25 1.179 0.3
submit v0 1 wave:31 15 play=1,1
submit v0 2 const:-1073741824 10 loop=0,2,2
start v0
submit v1 3 ramp:16777216 3
submit v1 4 noise:87 20
submit v1 5 noise:34 10
start v1
submit v2 6 ramp:16777216 7 play=6,1 eos
start v2
!5 chain v2 t2=tap
on buffer- v2 3 start v2
@2 volume v2 0.3
!1 channels s0 1 0.3

scene r309-2
passes 10
submix z 1 1000 9 0 z=zero
submix z2000 1 2000 9 0 z2000=zero
submix z4400 1 4400 9 0 z4400=zero
submix s0 3 4400 5 0 t1=tap > z
source v0 s16 6 4400 8 4  > z2000
source v1 f32 3 4400 0 4 t2=tap > z2000:
source v2 s24/3f 3 1000 0 4 e3=echo > s0: z4400
matrix s0 z 3 1 -0.141 0.7 1
filter v0 0 0.33 0.7
matrix v1 z2000 3 1 0.5 1.497 0.5
start v0
submit v1 1 ramp:-33554432 40 eos
submit v1 2 imp:29 40 loop=15,13,255
submit v1 3 const:-1073741824 20
start v1
submit v2 4 wave:28 20 loop=15,1,255 eos
submit v2 5 imp:24 40 loop=4,18,1 eos
submit v2 6 noise:45 3
start v2
!1 routes v1 z
@6 eos v1
on voice- v2 1 volume s0 1
on voice+ v0 1 matrix v1 z 3 1 0 0.3 1.3
@6 start v1

scene r309-3
passes 8
submix z 1 1000 9 0 z=zero
submix s0 2 1000 4 8 e1=tap e2=sum,1 t3=tap > z:
submix s1 2 1000 4 0 t4=tap > z
source v0 f32 1 1000 8 4 t5=tap > z
source v1 s32 6 1323 8 4 t6=tap > z s1
matrix s0 z 1 1 0.3
filter s0 2 0.9 1
matrix s1 z 2 1 -1.232 0
filter v0 0 1 1
filter v1 1 0.1 1
submit v0 1 wave:28 15
submit v0 2 imp:12 15 loop=13,2,1
start v0
start v1
!5 routes v0 s0:
!5 volume s1 2
!4 volume v0 0.5
@0 start v1
@1 submit v0 3 imp:11 20 loop=4,16,2
on stream- v1 4 matrix v0 s0 1 2 0.5 0.3
on stream- v0 3 matrix v1 s1 6 2 2 -1 0 0 1.3 0.3 0.671 0.25 0.5 0.3 0.25 0.25
@1 stop v1
@2 ratio v1 2
on buffer- v0 2 start v0

scene r310-0
passes 10
submix z 1 1000 9 0 z=zero
submix s0 3 1000 2 0 e1=gain t2=tap > z
source v0 s24 6 1000 0 4  > s0
source v1 s24 2 1000 0 4  > z s0
source v2 f32/3 2 1000 0 4  > z
matrix s0 z 3 1 0.5 0.5 0.5
matrix v0 s0 6 3 1.3 0.3 2 0 -0.585 1 0.526 2 2 0.25 0.7 1.152 2 0.3 0.25 0 0 1.3
submit v0 1 const:-1073741824 15
start v0
submit v1 2 imp:14 40
start v1
submit v2 3 noise:79 10
submit v2 4 ramp:12582912 20 play=4,4
submit v2 5 ramp:-33554432 40 play=11,7
start v2
!0 routes v0 s0 z
!0 routes s0 z
!1 destroy v0
!4 submix n3 1 1000 0 0 t4=tap > z
!5 rate v2 1500
@3 matrix v2 z 2 1 0.25 0.3
on voice- v1 2 start v0

scene r310-1
passes 7
submix z 1 1000 9 0 z=zero
submix z4800 1 4800 9 0 z4800=zero
submix z4400 1 4400 9 0 z4400=zero
submix s0 3 4400 4 0 t1=tap > z
submix s1 1 1000 1 0 t2=tap > z
submix s2 1 4800 2 0 e3=sum,1 e4=tap,off t5=tap > z4800
source v0 s24 1 4800 0 4 e6=gain e7=gain t8=tap > z
source v1 s24 1 1000 0 4  > z s1
matrix s0 z 3 1 0 -1 0
matrix v0 z 1 1 2
start v0
submit v1 1 imp:4 15 play=6,4 eos
submit v1 2 noise:11 10 loop=6,3,3 eos
submit v1 3 const:536870912 7 eos
start v1
!2 routes s1 s0
!4 routes v1 z s1
!4 source n9 f32 3 1000 0 4 t10=tap > s1 z
!4 submit n9 77 imp:25 60
!4 start n9
!5 routes s2 z
on buffer+ v0 1 exitloop v1
on voice- n9 3 channels v1 0.25
on voice+ v0 1 matrix v0 z 1 1 0.5

scene r312-0
passes 11
submix z 1 1000 9 0 z=zero
submix s0 1 1000 2 0 t1=tap > z
source v0 s24/33 1 1001 8 4  > z
source v1 s16 1 1000 8 4  > z:
source v2 s16 3 1000 8 4 t2=tap > s0
matrix s0 z 1 1 -1.565
filter v0 4 0.33 0.7
matrix v1 z 1 1 -1.995
filter v1 0 1 1
matrix v2 s0 3 1 0.3 0.25 1
filter v2 1 0.1 1
submit v0 1 wave:31 7 loop=4,2,1
start v0
submit v1 2 ramp:-33554432 20
submit v1 3 wave:55 20
start v1
submit v2 4 imp:10 10
start v2
!1 destroy v0
!2 routes v1 z s0:
!5 submix n3 3 1000 2 0 t4=tap > z:
!10 chain v1 t5=tap
@9 start v2
on voice+ v0 1 submit v0 5 noise:41 15
on voice- v2 1 start v1

scene r312-1
passes 11
submix z 1 1000 9 0 z=zero
submix s0 4 1000 5 0 t1=tap > z
submix s1 1 1000 4 0 e2=sum,2 e3=sum,4 t4=tap > s0:
submix s2 6 1000 4 8 e5=sum,4 e6=sum,1 t7=tap > s0 z
source v0 s24/4 4 1000 0 4  > s0: z
source v1 s32 4 8000 0 4 t8=tap > s2 s0: z:
matrix s2 z 1 1 -1
filter s2 2 0.33 1
submit v0 1 wave:28 3 loop=1,1,255
submit v0 2 ramp:-33554432 3
submit v0 3 ramp:-33554432 20
start v0
submit v1 4 imp:0 7 play=0,5
submit v1 5 wave:21 20 play=19,1
start v1
!0 destroy s2
!3 submix n9 2 1000 2 0 e10=gain,off e11=echo t12=tap > s1 s2 s0:
!6 routes s1 z s0
!7 chain s0 t13=tap
@10 start v1
!10 volume s2 -1
on loop v0 2 submit v1 6 noise:53 20 eos
on buffer+ v0 3 start v1
on loop v0 2 stop v0 tails
!6 matrix v1 s0 4 4 0.5 1 -1 2 0.622 0.25 -0.877 -1 0 2 0.25 0 0.5 1.3 0.5 1.62
on buffer- v1 1 commit 0

scene r313-0
passes 10
submix z 1 1000 9 0 z=zero
submix s0 1 1000 0 0 t1=tap > z
submix s1 1 1000 0 0 e2=sum,2 e3=tap t4=tap > z
submix s2 3 1000 5 0 t5=tap > z
source v0 s16 1 1000 0 4 t6=tap > s0 s1
source v1 f32/3 1 2205 0 4  > s2 z
matrix s0 z 1 1 0.3
matrix v0 s0 1 1 0
matrix v1 s2 1 3 0.7 0.3 1.3
start v0
submit v1 1 ramp:12582912 40 loop=0,24,2
submit v1 2 wave:40 15 play=4,3
!2 routes v1 s1 s2
!4 submix n7 1 1000 0 0 e8=gain,off t9=tap > s2 z
!5 chain v0 e10=gain t11=tap
@6 exitloop v0
@7 start v0
@5 channels v1 0.25

scene r313-3
passes 6
submix z 1 1000 9 0 z=zero
submix z3000 1 3000 9 0 z3000=zero
submix z4400 1 4400 9 0 z4400=zero
submix s0 2 1000 5 0 e1=sum,1 e2=gain t3=tap > z4400
source v0 s32 6 4400 0 4 e4=sum,2 e5=sum,4,off > z3000
source v1 f32 1 4410 0 4  > z3000
source v2 u8/60f 1 4400 0 4 t6=tap > z3000
matrix s0 z4400 1 1 0.5
matrix v0 z3000 4 1 2 1.714 -1 -0.345
matrix v1 z3000 1 1 0.416
submit v0 1 const:-1073741824 3
start v0
submit v1 2 wave:59 15
start v1
submit v2 3 imp:8 40 loop=20,19,3
submit v2 4 ramp:-33554432 20
!3 routes v0 z3000
!3 chain v1 t8=tap
!4 routes v2 z3000
!4 routes v0 z
!5 submix n9 2 1000 5 0 t10=tap > z4400
on buffer+ v0 3 start v0
!3 flush v0
@0 channels n9 0.3 -1.619
!3 stop v1 tails
!1 submit v1 5 const:536870912 10
@0 matrix n9 z4400 2 1 1.3 0.7

scene r314-0
passes 7
submix z 1 1000 9 0 z=zero
submix s0 2 1000 1 0 t1=tap > z:
submix s1 6 1000 0 8 t2=tap > s0 z
source v0 f32/f 3 1000 0 4 e3=gain > z s0: s1:
source v1 f32 2 1000 8 4 t4=tap > s0 z s1:
source v2 s32 1 8000 0 4 t5=tap > s1: s0 z
source v3 s32 1 2205 0 4 t6=tap > z s1
source v4 u8 1 1000 8 4 t7=tap > s0:
matrix s0 z 2 1 0.25 2
filter s1 1 0.5 1
filter v1 5 0.33 1.4
matrix v2 z 1 1 0.7
filter v4 4 0.1 1.4
submit v1 1 ramp:16777216 40
submit v1 2 imp:27 20
submit v1 3 const:1073741824 10 loop=1,9,3
submit v2 4 const:-1073741824 10
submit v2 5 const:-1073741824 3 eos
submit v2 6 ramp:16777216 40 eos
start v2
submit v3 7 wave:59 3
start v3
submit v4 8 wave:7 20 loop=1,1,2
submit v4 9 ramp:16777216 40
start v4
!1 chain v1 e8=tap t9=tap
!1 destroy v3
!2 destroy s1
!2 routes v3 s1: s0 z
on buffer+ v4 1 matrix v1 z 2 1 -1 0.5
on buffer- v3 4 submit v4 10 noise:10 10
on voice+ v0 4 commit 0
@0 matrix s0 z 2 1 0.7 0.25
@0 matrix s0 z 2 1 0 -1
on loop v1 4 volume v3 2
!0 channels v1 0 2
@0 volume v0 -1

scene r314-1
passes 6
submix z 1 1000 9 0 z=zero
submix z1500 1 1500 9 0 z1500=zero
submix z3000 1 3000 9 0 z3000=zero
submix s0 6 1500 2 0 t1=tap > z1500
submix s1 3 1000 5 0 t2=tap > z
submix s2 1 1000 5 0 e3=sum,3 t4=tap > z
submix s3 1 1500 4 0 e5=gain e6=echo t7=tap > z3000
source v0 s24/3f 3 1000 0 4  > s3 s0
source v1 f32 1 3000 0 4  > s3 z1500 s0
source v2 s32/3f 4 1000 0 4 t8=tap > z3000
matrix s2 z 3 1 0.7 0.7 0.5
matrix s3 z3000 1 1 1
matrix v0 s0 3 1 -1.146 0.25 1
submit v0 1 noise:2 7 play=2,2
submit v0 2 const:1073741824 15
start v0
start v1
submit v2 3 noise:2 15
submit v2 4 wave:59 10 play=1,2
submit v2 5 wave:27 40
start v2
!2 chain v1 t9=tap
on voice- v0 1 start v1
on voice+ v0 4 volume s1 0.7
@3 effect v1 0 on
@4 stop v1 tails
@2 flush v2

scene r315-0
passes 9
submix z 1 1000 9 0 z=zero
submix z1100 1 1100 9 0 z1100=zero
submix z1500 1 1500 9 0 z1500=zero
source v0 u8/3 1 1500 0 4  > z1100
matrix v0 z1100 1 1 0.3
submit v0 1 noise:83 3 eos
submit v0 2 noise:2 7
submit v0 3 wave:58 10
start v0
!0 routes v0 z
!1 destroy v0
!3 routes v0 z1500:
!4 submix n1 1 1500 1 0 e2=sum,3,off e3=echo t4=tap > z1100:
!7 destroy v0
!3 commit 1
on buffer- v0 2 matrix v0 z1500 1 1 1.973
@8 start v0
@3 channels v0 1
!8 ratio v0 2
@8 channels n1 0 0.25 -1
on buffer- v0 3 matrix v0 z1500 1 1 -1

scene r315-1
passes 6
submix z 1 1000 9 0 z=zero
submix z1100 1 1100 9 0 z1100=zero
submix z4400 1 4400 9 0 z4400=zero
submix s0 4 1000 5 0 t1=tap > z1100
source v0 s24/60f 1 1000 0 4 e2=echo > z4400
source v1 f32/3 1 1001 0 4 e3=gain e4=tap t5=tap > s0 z
source v2 u8 2 1000 0 4 e6=tap,off > z
source v3 f32/60f 3 1000 0 4 t7=tap > z4400
source v4 s16/4 3 4400 0 4 t8=tap > s0 z
matrix s0 z1100 4 1 0.5 0.7 0.3 0.7
matrix v1 z 1 1 0.3
matrix v4 z 3 1 1.3 0.25 1.3
submit v0 1 noise:3 3 play=1,1
submit v0 2 noise:47 15 loop=9,3,1
start v0
submit v1 3 ramp:-33554432 7
submit v1 4 wave:33 40
submit v1 5 wave:33 3 loop=1,2,255 eos
submit v2 6 noise:43 7 loop=5,2,1
submit v2 7 wave:48 3
start v2
submit v3 8 imp:20 40
submit v3 9 imp:12 40
start v3
start v4
!0 destroy v0
!0 routes v1 s0 z
!2 routes v1 z4400
!4 source n9 f32 1 4400 0 4 t10=tap > z4400
!4 submit n9 77 const:536870912 60
!4 start n9
@2 stop n9
@3 start v2
@0 submit v4 10 imp:14 15

scene r316-0
passes 6
submix z 1 1000 9 0 z=zero
submix z1500 1 1500 9 0 z1500=zero
submix z1100 1 1100 9 0 z1100=zero
source v0 s16 1 1500 0 4 e1=gain > z
source v1 s24 1 4410 0 4 t2=tap > z1500
matrix v0 z 1 1 0.3
matrix v1 z1500 1 1 1.3
submit v0 1 noise:47 20 loop=1,15,1
submit v0 2 const:1073741824 3 eos
submit v0 3 wave:56 15
start v0
start v1
!1 routes v1 z1500
!2 chain v1 t3=tap
!3 routes v0 z
!3 source n4 f32 3 1500 0 4 t5=tap > z1100
!3 submit n4 77 ramp:12582912 60
!3 start n4
!4 routes n4 z1500
!3 volume v0 2
!4 matrix n4 z1500 3 1 0.7 1.033 0
on voice- n4 3 matrix v1 z1500 1 1 0

scene r316-3
passes 12
submix z 1 1000 9 0 z=zero
submix z4800 1 4800 9 0 z4800=zero
submix z4400 1 4400 9 0 z4400=zero
source v0 s32/3f 6 1000 0 4 t1=tap > z4800
source v1 u8 3 4800 0 4  > z4800
source v2 f32/3 3 1000 0 4 t2=tap > z4800
source v3 s24 4 4400 0 4 e3=echo e4=tap,off > z4400
matrix v1 z4800 3 1 2 0.3 -0.917
matrix v3 z4400 4 1 0.7 0.3 1.129 1
submit v0 1 wave:44 7
submit v0 2 const:1073741824 10 loop=5,1,2
submit v2 3 const:1073741824 10
start v2
submit v3 4 wave:20 3 eos
submit v3 5 const:-1073741824 10 eos
!2 routes v0 z
!9 submix n5 1 4400 4 0 t6=tap > z4400
!10 source n7 f32 3 4400 0 4 t8=tap > z
!10 submit n7 77 const:-1073741824 60
!10 start n7
!9 commit 0
on voice- n7 4 matrix v2 z4800 3 1 -1 0 1
on voice- n7 3 start v2

scene r317-1
passes 9
submix z 1 1000 9 0 z=zero
submix s0 1 1000 0 0 t1=tap > z
submix s1 1 1000 2 0 t2=tap > z
source v0 s16 6 1000 0 4  > s1
source v1 f32 2 1000 0 4 t3=tap > s1 z
matrix v1 s1 2 1 0.3 0.5
submit v0 1 ramp:-33554432 10 play=1,5 eos
submit v0 2 imp:21 7
start v0
submit v1 3 noise:11 20 play=12,3
start v1
!2 destroy v1
!2 channels s1 1.3
@5 matrix s1 z 1 1 0.3
on voice- v1 4 exitloop v1
!4 matrix v0 s1 6 1 0.25 1.3 0.7 0.25 2 2
on stream- v0 4 channels v1 0.5 1
@7 matrix v1 z 2 1 1 1
@5 matrix v1 s1 2 1 0.7 0
!8 volume s1 0.7
on voice- v1 4 volume s1 0.7

scene r317-2
passes 12
submix z 1 1000 9 0 z=zero
submix s0 4 1000 4 0 e1=gain e2=gain t3=tap > z
source v0 f32 6 1000 0 4  > s0 z
source v1 s16 2 1000 0 4 t4=tap > s0 z
matrix s0 z 4 1 0.5 0 0.25 -1
matrix v1 z 2 1 2 0.25
start v0
submit v1 1 const:536870912 7
start v1
!1 routes v1 z
!1 destroy s0
!11 submix n5 2 1000 5 0 e6=tap e7=echo,off t8=tap > z
!0 channels v0 2 0 0.5 0.5 0.25 -1.259
@1 channels s0 -0.275 0.5 0.25 -1
@5 stop v1
@9 flush v0

scene r318-0
passes 11
submix z 1 1000 9 0 z=zero
submix z3000 1 3000 9 0 z3000=zero
submix z4800 1 4800 9 0 z4800=zero
submix s0 6 4800 4 0 e1=echo t2=tap > z3000
source v0 s32 6 3000 0 4  > z
source v1 s16/f 1 8000 0 4 t3=tap > z3000
matrix s0 z3000 6 1 2 1 1 2 1 -1
submit v0 1 noise:85 40
submit v0 2 imp:12 40 loop=7,31,255
start v0
submit v1 3 const:536870912 15
submit v1 4 wave:5 7
start v1
!10 routes v0 z
on voice- v1 1 flush v1
@5 exitloop v0
@7 commit 1
@4 volume v1 0.7
@3 matrix s0 z3000 6 1 0.3 1.3 0.25 0.5 0.25 0.884
!10 matrix v0 z 6 1 0.7 -1 0.25 0.25 0.3 0.7
on stream- v0 1 matrix v0 z 6 1 0 1 0.3 0.3 0.5 -1
on loop v0 4 submit v0 5 imp:26 40 loop=30,7,1
@7 eos v1

scene r318-1
passes 8
submix z 1 1000 9 0 z=zero
submix s0 3 1000 3 0 e1=gain t2=tap > z:
submix s1 2 1000 3 8 t3=tap > z:
submix s2 6 1000 3 0 e4=sum,3 t5=tap > z
source v0 s16/4 2 1000 0 4 e6=sum,3 e7=sum,1,off > s0
source v1 s16 4 1000 0 4  > s2: z
matrix s1 z 2 1 0 0.7
filter s1 0 0.5 1
submit v0 1 wave:50 40 play=21,13
submit v0 2 imp:27 15
start v0
start v1
!1 routes v1 s2 s1
!1 routes s0 z
!7 volume v0 1
!0 start v0
!5 getmatrix s0 z 3 1
on buffer- v1 1 matrix v0 s0 1 3 1 0 0.7
@6 exitloop v1

scene r319-0
passes 7
submix z 1 1000 9 0 z=zero
submix z1500 1 1500 9 0 z1500=zero
submix z4400 1 4400 9 0 z4400=zero
submix s0 3 1000 3 0 t1=tap > z
submix s1 4 1000 2 0 t2=tap > z4400
submix s2 6 1000 5 0 t3=tap > z1500
submix s3 2 1000 3 0 t4=tap > z1500
source v0 s24 2 1500 0 4 t5=tap > s1 s3 s0
source v1 s32 1 1500 0 4 e6=tap > z1500
source v2 u8/3f 4 1000 0 4 e7=echo e8=echo > z4400
matrix s1 z4400 4 1 1 2 0.7 0.7
matrix s2 z1500 6 1 -0.736 2 0.25 1 -1.931 0.7
matrix v0 s0 2 3 1.3 2 2 0.7 2 0
matrix v1 z1500 1 1 0.3
matrix v2 z4400 4 1 0.7 0 0.5 2
submit v0 1 noise:80 10
submit v1 2 wave:55 20 loop=4,11,3 eos
start v1
submit v2 3 imp:23 3 loop=1,2,255
submit v2 4 wave:14 10 loop=5,4,255
submit v2 5 ramp:12582912 3
start v2
!0 routes s3 z
!1 chain s2 t9=tap
!3 routes s2 z4400
!5 routes v2 z1500
@3 channels v1 2
@2 submit v0 6 noise:85 3 loop=2,1,255
!5 matrix s0 z 3 1 1 0.25 0.7
!0 matrix s3 z 2 1 2 0.25

scene r319-2
passes 8
submix z 1 1000 9 0 z=zero
source v0 s16 4 1001 8 4 t1=tap > z:
source v1 s16 4 1000 0 4 t2=tap > z
source v2 s32 1 1000 8 4 e3=echo e4=tap > z:
filter v0 2 0.5 0.7
matrix v2 z 1 1 2
filter v2 1 0.33 0.7
submit v0 1 imp:12 20
submit v0 2 const:-1073741824 20 loop=16,4,1
start v1
submit v2 3 imp:18 20
start v2
!6 routes v1 z:
@2 commit 0
@0 channels v2 0.5

scene r321-2
passes 9
submix z 1 1000 9 0 z=zero
submix s0 2 1000 2 0 t1=tap > z
source v0 s24 1 1000 0 4 e2=gain > s0 z
matrix s0 z 2 1 0.3 2
matrix v0 z 1 1 0.906
submit v0 1 imp:5 10
submit v0 2 wave:7 40 play=22,3
submit v0 3 noise:89 15
start v0
!1 routes v0 s0 z
@8 submit v0 4 ramp:12582912 3
!4 submit v0 5 const:-1073741824 3 loop=0,2,2
!7 matrix v0 z 1 1 2
@4 submit v0 6 ramp:-33554432 15 loop=14,1,1
on loop v0 1 param v0 0 -1.796
@2 commit 3

scene r321-5
passes 7
submix z 1 1000 9 0 z=zero
submix z1500 1 1500 9 0 z1500=zero
submix z3000 1 3000 9 0 z3000=zero
source v0 s24 1 3000 0 4 e1=echo e2=sum,4 t3=tap > z
source v1 f32 3 1500 0 4 t4=tap > z1500
source v2 s32 2 3000 0 4  > z1500
matrix v2 z1500 2 1 1.3 1
submit v0 1 noise:62 40 loop=28,5,255
submit v0 2 ramp:16777216 7 loop=3,1,1
submit v0 3 wave:18 20 loop=14,1,3
start v0
submit v1 4 imp:23 7 loop=0,5,2
submit v2 5 imp:1 40 loop=28,7,2
submit v2 6 const:-1073741824 40 play=31,5 eos
start v2
!0 destroy v0
!3 destroy v2
@0 volume v1 1
!5 state v1
on buffer+ v1 3 matrix v2 z1500 2 1 0.3 0.7
on voice+ v2 2 volume v2 1.3
@1 effect v0 1 on

scene r322-2
passes 7
submix z 1 1000 9 0 z=zero
submix z1500 1 1500 9 0 z1500=zero
submix z3000 1 3000 9 0 z3000=zero
submix s0 1 1500 5 0 t1=tap > z
source v0 s16 3 3000 0 4 e2=tap t3=tap > z1500
matrix s0 z 1 1 2
start v0
!2 chain v0 e4=sum,3 t5=tap
!2 destroy s0
!3 routes s0 z1500
!5 chain s0 e6=tap e7=gain,off t8=tap
!6 routes s0 z1500
!6 commit 0
on stream- v0 4 start v0

scene r322-4
passes 8
submix z 1 1000 9 0 z=zero
submix s0 1 1000 4 0 e1=gain t2=tap > z
submix s1 3 1000 1 0 e3=gain t4=tap > z s0
submix s2 1 1000 1 0 e5=tap,off t6=tap > z
source v0 u8 1 2205 0 4 e7=gain e8=gain t9=tap > s2 z
source v1 u8 1 2205 0 4  > z s2 s0
source v2 u8 1 1000 0 4 e10=echo e11=gain t12=tap > s0
matrix s0 z 1 1 2
matrix s1 z 3 1 0.3 1.3 1
submit v0 1 imp:1 10 loop=9,1,1
submit v0 2 imp:5 10
submit v0 3 ramp:-33554432 3
start v0
submit v1 4 noise:44 20 eos
submit v1 5 imp:21 7
submit v1 6 noise:73 3
start v1
submit v2 7 noise:89 3 loop=2,1,1
submit v2 8 imp:1 40
!1 routes v0 s2 z s0
!1 routes s0 s1 s0 s2
!6 routes s0 z
on loop v1 1 submit v0 9 wave:26 40 play=15,3 eos
@5 stop v2 tails
@5 start v0

scene r324-1
passes 7
submix z 1 1000 9 0 z=zero
submix s0 1 1000 2 0 t1=tap > z
submix s1 1 1000 5 0 t2=tap > z
source v0 f32 1 2205 0 4 t3=tap > z s1 s0
matrix s0 z 1 1 -1
matrix s1 z 1 1 0.3
matrix v0 z 1 1 0.25
submit v0 1 noise:54 20 play=7,3
start v0
!2 submix n4 1 1000 2 0 e5=echo,off e6=echo t7=tap > s1 z
!1 matrix s0 z 1 1 1
on loop v0 4 state v0
on voice- v0 1 volume s1 1.3
on stream- v0 4 start v0
on stream- v0 4 channels v0 0.5
!4 channels v0 0.7
!0 submit v0 2 ramp:-33554432 10

scene r324-4
passes 6
submix z 1 1000 9 0 z=zero
submix s0 4 1000 4 0 t1=tap > z
submix s1 6 1000 4 0 t2=tap > z
submix s2 4 1000 0 0 e3=tap e4=echo t5=tap > s0 z s1
submix s3 3 1000 5 0 t6=tap > z
source v0 u8/60f 1 1000 0 4 e7=tap t8=tap > s2 s0 s3
source v1 u8 1 8000 0 4 e9=sum,2,off e10=gain t11=tap > s3 s0 s2
matrix s2 s0 4 4 1 0.25 0.5 2 2 0.5 0 1 -1 0.25 -1 1.3 0.5 0.5 2 2
matrix s3 z 3 1 0.25 0.5 0.3
start v0
submit v1 1 wave:42 20
start v1
!5 source n12 f32 2 1000 0 4 t13=tap > z s1 s3
!5 submit n12 77 const:-1073741824 60
!5 start n12
@5 getmatrix s0 z 4 1
@2 stop n12 tails
!4 exitloop v1
@1 flush v1

scene r325-0
passes 10
submix z 1 1000 9 0 z=zero
submix z4400 1 4400 9 0 z4400=zero
submix z1500 1 1500 9 0 z1500=zero
source v0 u8/33 2 4410 0 4 e1=tap e2=tap > z
source v1 f32/4 1 1000 0 4 e3=echo,off e4=echo > z
matrix v0 z 2 1 2 0.3
matrix v1 z 1 1 2
submit v0 1 const:536870912 40 loop=8,22,255
submit v0 2 noise:63 3
start v0
start v1
!1 chain v0 t5=tap
@0 channels v1 1
on voice- v1 3 matrix v1 z 1 1 0.5
@2 start v0
!1 start v0
on buffer- v0 1 commit 0
@6 volume v1 0.25
!1 volume v0 0.7

scene r325-2
passes 9
submix z 1 1000 9 0 z=zero
source v0 s32 4 1000 0 4 t1=tap > z:
source v1 s24 4 1000 0 4 e2=sum,1 e3=gain t4=tap > z
source v2 u8 2 1001 0 4 t5=tap > z
submit v0 1 wave:60 10
submit v0 2 imp:27 40 eos
submit v0 3 noise:42 3
start v0
start v1
submit v2 4 wave:21 10 loop=9,1,3
submit v2 5 const:536870912 20
submit v2 6 const:1073741824 40 loop=3,17,255
!3 submix n6 2 1000 1 0 e7=echo e8=echo t9=tap > z
!7 routes v2 n6
!5 volume v0 -1
@4 param v1 2 2

scene r327-0
passes 12
submix z 1 1000 9 0 z=zero
submix s0 6 1000 5 0 e1=gain,off t2=tap > z
submix s1 1 1000 1 0 t3=tap > s0
source v0 s32/33 1 1000 0 4 e4=sum,2 e5=sum,2,off > s0 s1
submit v0 1 ramp:-33554432 15
start v0
!3 submix n6 3 1000 4 0 e7=sum,4,off e8=sum,1 t9=tap > s0
!7 routes s0 z
!8 routes s1 z n6 s0
!11 routes n6 z
!10 eos v0
on voice+ v0 2 eos v0
on stream- v0 1 state v0
