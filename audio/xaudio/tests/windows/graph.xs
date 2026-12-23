# The order of voices, callbacks and effects, silence, what is refused, routes and
# chains that change while the engine runs.

# ---- Order and callbacks -----------------------------------------------

scene volume-ramp
passes 6
submix s 1 1000 0 0 t=zero
source a f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
@1 volume a 0.5
@3 volume a 0
@4 volume a 1

scene volume-before-start
passes 3
submix s 1 1000 0 0 t=zero
source a f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
volume a 0.5
start a

scene matrix-ramp
passes 5
submix s 1 1000 0 0 t=zero
source a f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
@1 matrix a s 1 1 0.5
@3 channels a 0.5

scene submix-volume
passes 5
submix s 1 1000 1 0 t=zero
submix u 1 1000 0 0 pre=tap > s
source a f32 1 1000 0 2 fx=tap > u
submit a 1 const:1073741824 100
start a
@1 volume u 0.5
@3 volume a 0.5

scene order
passes 3
submix s 1 1000 5 0 s=zero
submix u 1 1000 0 0 u=tap > s
submix v 1 1000 0 0 v=tap > s
submix w 1 1000 3 0 w=tap > s
source a f32 1 1000 0 2 a=tap > u
source b f32 1 1000 0 2 b=tap > v w
source c f32 1 1000 0 2 c=tap > s
submit a 1 const:1073741824 25
submit b 1 const:1073741824 25
submit c 1 const:1073741824 25
start b
start a
@1 start c

scene stops
passes 12
submix s 1 1000 0 0 t=zero
source a f32 1 1000 0 2 e=echo > s
submit a 1 ramp:16777216 100
start a
@2 stop a
@4 start a
@6 stop a tails
@8 stop a
@9 start a
@10 stop a

scene underrun-effects
passes 8
submix s 1 1000 1 0 t=zero
submix u 1 1000 0 0 ue=echo > s
source a f32 1 1000 0 2 e=echo > u
submit a 1 ramp:16777216 15
start a
@5 submit a 2 ramp:16777216 5 eos

scene submix-volume-more
passes 4
submix s 1 1000 2 0 s=zero
submix s2 1 2000 2 0 s2=zero
submix u 1 1000 1 8 u=tap > s
submix w 1 1000 1 0 w=tap > s2
source a f32 1 1000 0 2 > u w
submit a 1 imp:3,1073741824 100
start a
volume u 0.5
channels u 0.5
@1 volume u 0

scene zero-gain
passes 4
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
source a f32 1 1000 0 2 a=tap > u
submit a 1 const:1073741824 100
start a
volume a 0
@1 volume a 1
@1 volume u 0
@2 volume u 1
@2 matrix a u 1 1 0
@3 matrix a u 1 1 1
@3 matrix u s 1 1 0

scene off-effects
passes 5
submix s 1 1000 2 0 s=zero
source a f32 1 1000 0 2 a=tap e=echo b=tap > s
submit a 1 ramp:16777216 15
start a
@1 effect a 1 off
@3 effect a 1 on

scene ratio-in-flight
passes 6
submix s 1 1000 2 0 s=zero
submix u 1 2000 2 0 u=zero
source a f32 1 1000 0 2 a=tap > s
source b f32 1 1000 0 2 b=tap > u
submit a 1 ramp:16777216 100
submit b 1 ramp:16777216 100
start a
start b
@2 ratio a 1.5
@4 ratio a 1

scene start-before-submit
passes 6
submix s 1 1000 2 0 s=zero
source a f32 1 1000 0 2 a=tap > s
start a
@2 submit a 1 ramp:16777216 5
@4 submit a 2 ramp:16777216 5

scene engine-restart
passes 5
submix s 1 1000 2 0 s=zero
source a f32 1 1000 0 2 a=tap > s
submit a 1 ramp:16777216 100
start a
!2 volume a 0.5
!3 state a

scene null-dest
passes 0
submix s 1 1000 2 0
submix s2 1 1000 2 0
source a f32 1 1000 0 2 > s
source b f32 1 1000 0 2 > s s2
source c f32 1 1000 0 2 >
source d f32 1 1000 0 2
note one
matrix a - 1 1 1
matrix b - 1 1 1
matrix c - 1 1 1
matrix d - 1 2 1 1
note other
matrix a s2 1 1 1
volume a 1 op=5
routes a s2
commit 5
note values
volume a 16777218
channels a 16777218
matrix a s2 1 1 16777218
matrix a s2 1 1 nan
matrix a s2 1 1 inf
channels a inf
channels a -16777218
volume a -16777218
routes b s:
matrix b s 1 1 1
sendfilter b s 0 1 1
sendfilter b - 0 1 1
filter b 0 1 1

scene pending-survives
passes 2
submix s 1 1000 2 0 s=zero
submix s2 1 1000 2 0 s2=zero
source a f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
volume a 0.5 op=5
routes a s s2
commit 5

scene stop-start-same
passes 8
submix s 1 1000 2 0 s=zero
source a f32 1 1000 0 2 a=echo > s
submit a 1 ramp:16777216 100
start a
@1 stop a
@1 start a
@2 start a
@2 stop a
@4 stop a tails
@6 start a

scene master-order
passes 2
master 2 1000 m=tap
submix s 2 1000 0 0 s=tap
submix s2 1 1000 9 0 s2=tap
source a f32 1 1000 0 2 > s
source b f32 1 1000 0 2 > s2
submit a 1 const:1073741824 100
submit b 1 const:536870912 100
start a
start b
volume s 0.5
volume master 0.00000095367431640625

scene stop-with-delay
passes 5
submix s 1 1000 2 0 s=zero
submix t 1 1000 1 0 t=echo > s
source a f32 1 1000 0 2 a=tap > t
submit a 1 ramp:16777216 100
start a
@1 stop a

# ---- Settings in callbacks and operation sets --------------------------

scene callbacks-set
passes 8
submix s 1 1000 0 0 t=zero
source a f32 1 1000 0 2 fa=gain > s
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
submit b 1 const:536870912 5 
submit b 2 const:536870912 100 
start b
@1 start a
on voice+ a 2 volume a 0.5
on voice- a 3 volume a 0.25
on voice+ a 4 stop a
@5 start a
on voice+ a 5 volume b 0
on voice+ b 7 volume a 1
on voice- b 8 param a 0 0.5

scene opsets
passes 8
submix s 1 1000 0 0 t=zero
source a f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a op=1
volume a 0.5 op=1
state a
commit 1
@1 volume a 0.25 op=1
@1 volume a 0.75 op=2
@2 commit 2
@3 commit 1
@4 volume a 0.5 op=3
@4 volume a 0.125 
@4 volume a 1 op=4
@5 commit 0
@6 commit 9
@6 commit 0xffffffff
@6 volume a 1 op=0xffffffff
on voice- a 8 commit 4
@7 volume a 0.375 op=4

scene opsets-in-callback
passes 5
submix s 1 1000 0 0 t=zero
source a f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
on voice+ a 2 volume a 0.5 op=1
on voice+ a 2 commit 1
@2 volume a 0.25 op=1
@2 commit 1
@2 volume a 0.75 op=1
@3 commit 1

scene effect-off
passes 6
submix s 2 1000 0 0 t=zero
source a f32 1 1000 0 2 x=gain,2,off y=tap > s
submit a 1 const:1073741824 100
start a
@1 effect a 0 on
@2 effect a 0 off op=1
@3 commit 1
@4 effect a 7 on
@4 param a 0 0.5
@5 effect a 0 on

scene no-sends
passes 5
submix s 1 1000 0 0 t=zero
source a f32 1 1000 0 2 x=tap >
submit a 1 ramp:16777216 100
start a
@2 routes a s
@3 routes a
@4 state a

scene channel-volumes
passes 4
submix s 2 1000 1 0 t=zero
submix u 1 1000 0 0 ut=sum,2 > s
source a f32 2 1000 0 2 x=sum,1 > u
submit a 1 const:1073741824 100
start a
@1 channels a 0.5
@1 channels a 0.5 0.25
@2 channels u 0.5
@2 channels u 0.5 0.25
getmatrix a u 1 1
getmatrix a u 2 1
getmatrix u s 2 2
getmatrix u s 1 2

# ---- Refusals and routes -----------------------------------------------

scene params
passes 5
submix s 1 1000 1 0 t=zero
source a f32 1 1000 0 2 x=gain > s
submit a 1 const:1073741824 100
start a
param a 0 0.5
param a 0 0.25 op=1
note pre
commit 1
note post
on voice+ a 2 param a 0 0.125
on voice+ a 2 param a 0 1 op=2
on voice+ a 2 param a 0 2
on voice- a 2 commit 2
@2 note two
@3 param a 0 0.5
@3 param a 0 0.75

scene refused
passes 0
submix s 1 1000 1 0
submix t 1 1000 1 0
submix u 1 1000 0 0 > s
note create
submix bad1 1 1050 0 0
submix bad2 1 999 0 0
submix bad3 65 1000 0 0
submix bad4 0 1000 0 0
submix bad5 1 200100 0 0
submix hi 1 200000 0 0
submix bad6 1 1000 1 0 > t
submix bad7 1 1000 2 0 > t
submix bad8 1 1000 0 0 > s s
submix bad9 1 1000 0 0 x=tap,65
submix bad10 1 1000 0 4 
submix bad11 1 2000 0 0 > s
submix bad12 1 1000 0 0 > s hi
note source
source c f32 1 1000 0 2 > s hi
source d f32 1 1050 0 2 > s
source e f32 1 999 0 2 > s
source f f32 1 200000 0 1024 > s
source g f32 1 200001 0 1 > s
source h f32 1 1000 0 1025 > s
source i f32 1 1000 0 0.00001 > s
source j f64 1 1000 0 1 > s
source k s12 1 1000 0 1 > s
source l f32 1 1000 1 1 > s
source m f32 1 1000 2 1 > s
source n f32 1 1000 0x10 1 > s
source q f32 1 1000 8 1 > s
note routes
routes u u
routes u s:
routes u master
routes q u u
routes q default
note volumes
volume q 16777216
volume q -16777216
volume q 16777217
volume q nan
volume q inf
channels q 16777217
channels q 1 1
channels q nan
matrix q master 1 2 1 16777217
matrix q master 2 2 1 1 1 1
matrix q - 1 2 1 1
matrix q u 1 1 1
param q 0 1
effect q 0 on
sendfilter q master 0 1 1
sendfilter q - 0 1 1
start q
note destroy
routes u s
destroy s
routes u s

scene refused-2
passes 0
submix s 1 1000 1 0
submix t 1 1000 1 0
submix u 1 1000 0 0 > s
note create
submix bad1 1 1050 0 0
submix bad2 1 999 0 0
submix bad3 65 1000 0 0
submix bad4 0 1000 0 0
submix bad5 1 200100 0 0
submix hi 1 200000 0 0
submix bad6 1 1000 1 0 > t
submix bad7 1 1000 2 0 > t
submix bad8 1 1000 0 0 > s s
submix bad9 1 1000 0 0 x=tap,65
submix bad10 1 1000 0 4 
submix bad11 1 2000 0 0 > s
submix bad12 1 1000 0 0 > s hi
note source
source c f32 1 1000 0 2 > s hi
source d f32 1 1050 0 2 > s
source e f32 1 999 0 2 > s
source f f32 1 200000 0 1024 > s
source g f32 1 200001 0 1 > s
source h f32 1 1000 0 1025 > s
source i f32 1 1000 0 0.00001 > s
source j f64 1 1000 0 1 > s
source k s12 1 1000 0 1 > s
source l f32 1 1000 1 1 > s
source m f32 1 1000 2 1 > s
source n f32 1 1000 0x10 1 > s
source q f32 1 1000 8 1 > s
note routes
routes u u
routes u s:
routes u master
routes q u u
routes q default
note volumes
volume q 16777216
volume q -16777216
volume q 16777217
volume q nan
volume q inf
channels q 16777217
channels q 1 1
channels q nan
matrix q master 1 2 1 16777217
matrix q master 2 2 1 1 1 1
matrix q - 1 2 1 1
matrix q u 1 1 1
param q 0 1
effect q 0 on
sendfilter q master 0 1 1
sendfilter q - 0 1 1
start q
note destroy
routes u s
destroy s
routes u s

scene routes-running
passes 9
submix s 1 1000 1 0 t=zero
submix u 1 1000 1 0 u=zero
source a f32 1 1000 0 2 > s
source b f32 1 1000 0 2 >
submit a 1 const:1073741824 100
submit b 1 const:1073741824 100
start a
start b
matrix a s 1 1 0.5
routes b s
@1 routes a u
@2 routes a s u
@3 routes a u s
@4 routes a s
on voice+ a 6 routes a u
on voice- a 7 routes a
@7 routes a default

scene order-of-same
passes 5
submix s 1 1000 1 0 t=zero
source a f32 1 1000 0 2 g=gain > s
submit a 1 const:1073741824 100
start a
@1 volume a 0.5 op=1
@1 commit 1
@1 volume a 0.125
@2 volume a 0.75
@2 volume a 1 op=1
@2 commit 1
@3 param a 0 0.5 op=1
@3 commit 1
@3 param a 0 0.125

scene volume-now-after-commit-before-start
passes 2
submix s 1 1000 1 0 t=zero
source a f32 1 1000 0 2 g=gain > s
submit a 1 const:1073741824 100
start a
volume a 0.5 op=1
commit 1
volume a 0.125
stop a op=2

scene create-running
passes 6
submix s 1 1000 1 0 t=zero
source a f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
@1 source b f32 1 1000 0 2 > s
@1 submit b 1 const:1073741824 100
@1 start b
@2 submix u 1 1000 0 0 u=tap > s
!2 submix v 1 1000 0 0 v=tap > s
!2 source c f32 1 1000 0 2 > v
!2 submit c 1 const:1073741824 100
!2 start c
!3 destroy a
!4 destroy v
!4 destroy c
!4 destroy v

scene big
passes 0
submix s 1 1000 1 0
submix u 1 1000 1 0 > s
note a
volume u 16777218
channels u 16777218
matrix u s 1 1 16777218
matrix u s 1 1 nan
matrix u s 1 1 inf
channels u inf
channels u -16777218

scene odd-rate
passes 5
master 1 48000 m=tap
submix s 1 1050 0 0 t=tap
source a f32 1 1050 0 2 > s
source b f32 1 1000 0 2 > s
submit a 1 ramp:1048576 1000
submit b 1 const:0 1000
start a
start b

scene odd-rate2
passes 5
submix s 1 1001 0 0 t=zero
submix s2 1 1099 0 0 t2=zero

scene rate-of-sends
passes 9
submix s 1 1000 2 0 s=zero
submix s2 1 2000 2 0 s2=zero
source a f32 1 3000 0 2 a=tap > s
submit a 1 ramp:1677721 1000
start a
!1 routes a s2
!2 routes a
!3 routes a s2
!4 routes a master
!5 routes a s

scene rate-of-sends-plain
passes 9
submix s 1 1000 2 0 s=zero
submix s2 1 2000 2 0 s2=zero
source a f32 1 3000 0 2 > s
submit a 1 ramp:1677721 1000
start a
!1 routes a s2
!2 routes a
!3 routes a s2
!5 routes a s

scene rate-before
passes 3
submix s 1 1000 2 0 s=zero
submix s2 1 2000 2 0 s2=zero
source a f32 1 3000 0 2 a=tap > 
source b f32 1 3000 0 2 b=tap > s
source c f32 1 3000 0 2 c=tap
routes b s2
routes a s2
routes c s2
submit a 1 ramp:1677721 1000
submit b 1 ramp:1677721 1000
submit c 1 ramp:1677721 1000
start a
start b
start c

scene submix-rate-of-sends
passes 8
submix s 1 1000 2 0 s=zero
submix s2 1 2000 2 0 s2=zero
submix u 1 1000 0 0 u=tap > s
source a f32 1 1000 0 2 > u
submit a 1 ramp:16777216 1000
start a
!1 routes u s2
!3 routes u
!4 routes u s

# ---- New chains --------------------------------------------------------

scene source-order
passes 6
submix z 1 1000 9 0 z=zero
submix z2 1 1000 9 0 y=zero
source v f32 1 1000 0 4 c=tap > z
source w f32 1 1000 0 4 d=tap > z
source x f32 1 1000 0 4 e=tap > z
start v
start w
start x
!1 chain v h=tap
!2 routes w z z2
!3 chain w

scene submix-order
passes 6
submix z 1 1000 9 0 z=zero
submix z2 1 1000 9 0 y=zero
submix v 1 1000 2 0 c=tap > z
submix w 1 1000 2 0 d=tap > z
submix x 1 1000 2 0 e=tap > z
submix u 1 1000 3 0 f=tap > z
!1 chain v h=tap
!2 routes w z z2
!3 chain w
