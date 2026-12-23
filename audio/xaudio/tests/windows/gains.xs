# When volumes, channel volumes and matrices act, and what they come to when
# several are set in one pass or wait in operation sets.

# ---- Volume and matrix in one pass -------------------------------------

scene vol-then-matrix
passes 6
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
source a f32 1 1000 0 2 > u
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
@2 volume u 0.5
@2 matrix a u 1 1 0.25

scene matrix-then-vol
passes 6
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
source a f32 1 1000 0 2 > u
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
@2 matrix a u 1 1 0.25
@2 volume u 0.5

scene from-zero
passes 6
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
source a f32 1 1000 0 2 > u
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
@1 volume u 0
@2 volume u 1
@2 matrix a u 1 1 0.25

scene zero-matrix
passes 6
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
source a f32 1 1000 0 2 > u
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
@2 matrix a u 1 1 0

scene zero-matrix-vol
passes 6
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
source a f32 1 1000 0 2 > u
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
@2 volume u 0.5
@2 matrix a u 1 1 0

scene from-zero-0
passes 6
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
source a f32 1 1000 0 2 > u
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
@1 volume u 0
@2 volume u 1
@2 matrix a u 1 1 0

scene src-vol
passes 6
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
source a f32 1 1000 0 2 > u
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
@2 volume a 0.5
@2 matrix a u 1 1 0.25

scene src-vol-zero
passes 6
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
source a f32 1 1000 0 2 > u
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
@1 volume a 0
@2 volume a 1
@2 matrix a u 1 1 0.25

scene while-zero
passes 6
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
source a f32 1 1000 0 2 > u
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
@1 volume u 0
@2 matrix a u 1 1 0.25
@3 volume u 1

scene while-src-zero
passes 6
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
source a f32 1 1000 0 2 > u
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
@1 volume a 0
@2 matrix a u 1 1 0.25
@3 volume a 1

scene src-zero-start
passes 6
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
source a f32 1 1000 0 2 > u
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
volume a 0
@2 matrix a u 1 1 0.25
@3 volume a 1

scene same-volume
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
@2 volume u 1
@2 matrix a u 1 1 0.25

scene other-voice
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
@2 volume b 0.5
@2 matrix a u 1 1 0.25

scene other-receiver
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
@2 volume w 0.5
@2 matrix a u 1 1 0.25

scene two-matrices
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
@2 matrix a u 1 1 0.5
@2 matrix a u 1 1 0.25

scene later-volume
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
@2 volume u 0.5
@2 matrix a u 1 1 0.25
@4 volume u 1

scene later-src-volume
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
@2 volume u 0.5
@2 matrix a u 1 1 0.25
@4 volume a 0.5

scene later-matrix
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
@2 volume u 0.5
@2 matrix a u 1 1 0.25
@4 matrix a u 1 1 0.125

scene levels-first
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
@2 channels a 0.5
@2 matrix a u 1 1 0.25

scene levels-last
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
@2 matrix a u 1 1 0.25
@2 channels a 0.5

scene vol-mat-vol
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
@2 volume u 0.5
@2 matrix a u 1 1 0.25
@2 volume a 0.5

scene vol-mat-mat
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
@2 volume u 0.5
@2 matrix a u 1 1 0.25
@2 matrix a u 1 1 0.125

scene vol-mat-samevol
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
@2 volume u 0.5
@2 matrix a u 1 1 0.25
@4 volume u 0.5

scene vol-vol
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
@2 volume u 0.5
@2 volume a 0.25

scene opset
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
@2 volume u 0.5 op=3
@2 matrix a u 1 1 0.25 op=3
@2 commit 3

scene stopped
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
!2 volume u 0.5
!2 matrix a u 1 1 0.25

scene before
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
volume u 0.5
matrix a u 1 1 0.25

scene in-pass
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
on voice+ a 3 volume u 0.5
on voice- a 3 matrix a u 1 1 0.25

scene getter
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
@2 volume u 0.5
@2 matrix a u 1 1 0.25
!4 getmatrix a u 1 1

scene null-dest-other-send
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
@2 volume w 0.5
@2 matrix a w 1 1 0.25
@2 matrix a u 1 1 0.25

# ---- From inside a pass ------------------------------------------------

scene in-vol
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 a=tap > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
start b
on voice+ a 3 volume u 0.5

scene in-vol-late
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 a=tap > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
start b
on voice- a 3 volume u 0.5

scene in-srcvol
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 a=tap > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
start b
on voice+ a 3 volume a 0.5

scene in-matrix
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 a=tap > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
start b
on voice- a 3 matrix a u 1 1 0.25

scene in-matrix-early
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 a=tap > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
start b
on voice+ a 3 matrix a u 1 1 0.25

scene in-both-early
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 a=tap > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
start b
on voice+ a 3 volume u 0.5
on voice+ a 3 matrix a u 1 1 0.25

scene in-both-late
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 a=tap > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
start b
on voice- a 3 volume u 0.5
on voice- a 3 matrix a u 1 1 0.25

scene in-mat-vol
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 a=tap > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
start b
on voice+ a 3 matrix a u 1 1 0.25
on voice- a 3 volume u 0.5

scene in-other-voice
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 a=tap > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
start b
on voice+ b 3 volume u 0.5
on voice- b 3 matrix a u 1 1 0.25

scene in-levels
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 a=tap > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
start b
on voice+ a 3 channels a 0.5

scene in-op
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 a=tap > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
start b
on voice+ a 3 volume u 0.5 op=1
on voice- a 3 matrix a u 1 1 0.25 op=1
on voice- a 3 commit 1

scene in-w
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 a=tap > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
start b
on voice+ a 3 volume w 0.5
on voice- a 3 matrix a u 1 1 0.25

scene in-param-ratio
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 a=tap > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
start b
on voice+ a 3 volume u 0.5
on voice- a 3 ratio a 1.5

# ---- Operation sets ----------------------------------------------------

scene pending-volume-is-in-a-matrix
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 a=tap > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
start b
@2 volume u 0.5 op=1
@3 matrix a u 1 1 0.25
@5 commit 1

scene pending-matrix-is-in-a-volume
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 a=tap > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
start b
@2 matrix a u 1 1 0.25 op=1
@3 volume u 0.5
@5 commit 1

scene pending-volume-is-in-channels
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 a=tap > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
start b
@2 volume a 0.5 op=1
@3 channels a 0.5
@5 commit 1

scene pending-channels-are-in-a-volume
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 a=tap > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
start b
@2 channels a 0.5 op=1
@3 volume a 0.5
@5 commit 1

scene pending-receiver-is-in-a-volume
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 a=tap > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
start b
@2 volume u 0.5 op=1
@3 volume a 0.5
@5 commit 1

scene two-sets-out-of-order
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 a=tap > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
start b
@2 volume u 0.5 op=1
@2 volume u 0.25 op=2
@3 commit 2
@4 commit 1

scene both-volumes-in-a-pass
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 a=tap > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
start b
on voice+ a 3 volume u 0.5
on voice- a 3 volume a 0.5

scene pending-volume-set-again
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 a=tap > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
start b
@2 volume u 0.5 op=1
@3 volume u 0.5
@5 commit 1

scene pending-volume-taken-back
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 a=tap > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
start b
@2 volume u 0.5 op=1
@3 volume u 1
@5 commit 1

scene volume-then-committed-matrix
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 a=tap > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
start b
@2 volume u 0.5
@2 matrix a u 1 1 0.25 op=1
@2 commit 1

scene pending-matrix-volume-commit
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 a=tap > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
start b
@2 matrix a u 1 1 0.25 op=1
@2 volume u 0.5
@2 commit 1

scene pending-matrix-commit-volume
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 a=tap > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
start b
@2 matrix a u 1 1 0.25 op=1
@2 commit 1
@2 volume u 0.5

scene committed-volume-then-matrix
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 a=tap > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
start b
@2 volume u 0.5 op=1
@2 commit 1
@2 matrix a u 1 1 0.25

scene two-volumes-in-two-sets
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 a=tap > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
start b
@2 volume a 0.5 op=1
@2 volume u 0.5 op=2
@3 commit 1
@5 commit 2

scene matrix-and-volume-in-two-sets
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 a=tap > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
start b
@2 matrix a u 1 1 0.25 op=1
@2 volume u 0.5 op=2
@3 commit 1
@5 commit 2

scene volume-and-matrix-in-two-sets
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 a=tap > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
start b
@2 matrix a u 1 1 0.25 op=1
@2 volume u 0.5 op=2
@3 commit 2
@5 commit 1

scene two-matrices-in-two-sets
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 a=tap > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
start b
@2 matrix a u 1 1 0.25 op=1
@2 matrix a u 1 1 0.5 op=2
@3 commit 1
@5 commit 2

scene pending-volume-new-routes
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 a=tap > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
start b
!1 volume a 0.5 op=1
!2 routes a u
@5 commit 1

scene pending-receiver-new-routes
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 a=tap > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
start b
!1 volume u 0.5 op=1
!2 routes a u
@5 commit 1

scene pending-receiver-new-source
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 a=tap > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
start b
!1 volume u 0.5 op=1
!2 source n f32 1 1000 0 2 > u
!2 submit n 1 const:1073741824 100
!2 stop a
!2 start n
@5 commit 1

scene pending-volume-matrix-stopped
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 a=tap > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
start b
!1 volume u 0.5 op=1
!2 matrix a u 1 1 0.25
@5 commit 1

scene pending-receiver-volume-stopped
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 a=tap > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
start b
!1 volume u 0.5 op=1
!2 volume a 0.5
@5 commit 1

scene pending-matrix-volume-stopped
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 a=tap > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
start b
!1 matrix a u 1 1 0.25 op=1
!2 volume a 0.5
@5 commit 1

# ---- What new routes and chains forget ---------------------------------

scene new-routes-drop-a-pending-volume
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 a=tap > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
start b
!1 volume a 0.5 op=1
!2 routes a u
!2 volume a 0.25
@5 commit 1

scene new-routes-drop-a-pending-receiver
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 a=tap > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
start b
!1 volume u 0.5 op=1
!2 routes a u
!2 volume u 0.25
@5 commit 1

scene new-source-keeps-its-gains
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 a=tap > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
start b
!1 volume u 0.5 op=1
!2 source n f32 1 1000 0 2 > u
!2 submit n 1 const:1073741824 100
!2 stop a
!2 start n
!3 volume u 0.25
@5 commit 1

scene new-routes-have-what-was-set
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 a=tap > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
start b
!1 volume u 0.5 op=1
!1 volume u 0.25
!2 routes a u
@5 commit 1

scene other-routes-keep-what-waits
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 a=tap > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
start b
!1 volume u 0.5 op=1
!2 routes b s
!2 volume u 0.25
@5 commit 1

scene a-new-chain-drops-a-pending-volume
passes 7
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix w 1 1000 1 0 w=zero > s
source a f32 1 1000 0 2 a=tap > u w
source b f32 1 1000 0 2 > s
submit a 1 const:1073741824 100
start a
start b
!1 volume a 0.5 op=1
!2 chain a
!2 volume a 0.25
@5 commit 1

# ---- Settings that change nothing --------------------------------------

scene same-matrix
passes 6
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
source a f32 1 1000 0 2 > u
submit a 1 const:1073741824 100
start a
@2 volume u 0.5 op=1
@3 matrix a u 1 1 1

scene same-matrix-after
passes 6
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
source a f32 1 1000 0 2 > u
submit a 1 const:1073741824 100
start a
@2 volume u 0.5
@2 matrix a u 1 1 1
@3 matrix a u 1 1 1

scene pending-zero-hides-channels
passes 5
submix z 1 1000 9 0 z=tap y=zero
source a f32 1 1000 0 4 > z
submit a 1 const:1073741824 100
start a
@1 volume a 0 op=2
@2 channels a 0.5

scene pending-zero-hides-channels-resampled
passes 5
submix z 1 1000 9 0 z=tap y=zero
source a f32 1 1500 0 4 > z
submit a 1 const:1073741824 100
start a
@1 volume a 0 op=2
@2 channels a 0.5

scene pending-zero-hides-channels-filtered
passes 5
submix z 1 1000 9 0 z=tap y=zero
submix s0 1 1000 0 0 > z
source a f32 1 1000 0 4 > s0: z
submit a 1 const:1073741824 100
start a
@1 volume a 0 op=2
@2 channels a 0.5

scene pending-zero-from-a-callback
passes 5
submix z 1 1000 9 0 z=tap y=zero
submix s0 1 1000 0 0 > z
source a f32 1 1000 0 4 > s0 z
submit a 1 const:1073741824 100
start a
on buffer+ a 1 volume a 0 op=2
@2 channels a 0.5

scene v0-channels
passes 8
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix t 1 1000 0 0 > u
source a f32 1 1000 0 2 > u
submit a 1 const:1073741824 100
start a
@1 volume a 0 op=2
@2 channels a 0.5
@4 commit 2

scene v0-channels-later
passes 8
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix t 1 1000 0 0 > u
source a f32 1 1000 0 2 > u
submit a 1 const:1073741824 100
start a
@1 volume a 0 op=2
@2 channels a 0.5
@4 volume a 1

scene v0-matrix
passes 8
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix t 1 1000 0 0 > u
source a f32 1 1000 0 2 > u
submit a 1 const:1073741824 100
start a
@1 volume a 0 op=2
@2 matrix a u 1 1 0.5
@4 volume a 1

scene w0-channels
passes 8
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix t 1 1000 0 0 > u
source a f32 1 1000 0 2 > u
submit a 1 const:1073741824 100
start a
@1 volume u 0 op=2
@2 channels a 0.5
@4 volume u 1

scene w0-matrix
passes 8
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix t 1 1000 0 0 > u
source a f32 1 1000 0 2 > u
submit a 1 const:1073741824 100
start a
@1 volume u 0 op=2
@2 matrix a u 1 1 0.5
@4 volume u 1

scene w0-volume
passes 8
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix t 1 1000 0 0 > u
source a f32 1 1000 0 2 > u
submit a 1 const:1073741824 100
start a
@1 volume u 0 op=2
@2 volume a 0.5
@4 volume u 1

scene v0-wvolume
passes 8
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix t 1 1000 0 0 > u
source a f32 1 1000 0 2 > u
submit a 1 const:1073741824 100
start a
@1 volume a 0 op=2
@2 volume u 0.5
@4 volume a 1

scene c0-volume
passes 8
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix t 1 1000 0 0 > u
source a f32 1 1000 0 2 > u
submit a 1 const:1073741824 100
start a
@1 channels a 0 op=2
@2 volume a 0.5
@4 channels a 1

scene c0-matrix
passes 8
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix t 1 1000 0 0 > u
source a f32 1 1000 0 2 > u
submit a 1 const:1073741824 100
start a
@1 channels a 0 op=2
@2 matrix a u 1 1 0.5
@4 channels a 1

scene m0-volume
passes 8
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix t 1 1000 0 0 > u
source a f32 1 1000 0 2 > u
submit a 1 const:1073741824 100
start a
@1 matrix a u 1 1 0 op=2
@2 volume a 0.5
@4 matrix a u 1 1 1

scene m0-channels
passes 8
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix t 1 1000 0 0 > u
source a f32 1 1000 0 2 > u
submit a 1 const:1073741824 100
start a
@1 matrix a u 1 1 0 op=2
@2 channels a 0.5
@4 matrix a u 1 1 1

scene sub-w0
passes 8
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix t 1 1000 0 0 > u
source a f32 1 1000 0 2 > t
submit a 1 const:1073741824 100
start a
@1 volume t 0 op=2
@2 channels t 0.5
@4 volume t 1

scene sub-w0-matrix
passes 8
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix t 1 1000 0 0 > u
source a f32 1 1000 0 2 > t
submit a 1 const:1073741824 100
start a
@1 volume t 0 op=2
@2 matrix t u 1 1 0.5
@4 volume t 1

scene v0-channels-op
passes 8
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix t 1 1000 0 0 > u
source a f32 1 1000 0 2 > u
submit a 1 const:1073741824 100
start a
@1 volume a 0 op=2
@2 channels a 0.5 op=3
@3 commit 3
@4 volume a 1 op=4
@5 commit 4
@6 commit 2

scene real0
passes 8
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix t 1 1000 0 0 > u
source a f32 1 1000 0 2 > u
submit a 1 const:1073741824 100
start a
@1 volume a 0
@2 channels a 0.5
@4 volume a 1

scene v-0
passes 8
submix s 1 1000 2 0 s=zero
submix u 1 1000 1 0 u=tap > s
submix t 1 1000 0 0 > u
source a f32 1 1000 0 2 > u
submit a 1 const:1073741824 100
start a
@1 volume a -0 op=2
@2 channels a 0.5
@4 volume a 1
