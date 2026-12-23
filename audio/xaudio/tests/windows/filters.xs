# Voice filters and send filters: what each kind does, when new parameters act,
# where in a voice the filters sit, and when they forget.
# Kinds: 0 low-pass, 1 band-pass, 2 high-pass, 3 notch, 4 and 5 low-pass and
# high-pass of one pole. Flag 8 gives a voice a filter, a colon one to a send.

scene filter_refused # frequency 0 to 1, 1/q over 0 to 1.5, six kinds, and a voice or send with a filter
passes 0
submix s 1 1000 0 0 t=zero
source a f32 1 1000 8 2 > s:
source b f32 1 1000 0 2 > s
filter a 0 1.0001 1
filter a 0 -0.0001 1
filter a 0 nan 1
filter a 0 0.5 0
filter a 0 0.5 1.5001
filter a 6 0.5 1
filter b 0 0.5 1
sendfilter a s 6 0.5 1
sendfilter b s 0 0.5 1
filter a 0 0 1.5
sendfilter a s 5 1 0.0001

scene filter_unset # kind 4 at frequency 1: samples pass unchanged
passes 2
submix s 1 1000 0 0 t=tap
source a f32 1 1000 8 2 > s:
submit a 1 noise:1 100
start a

scene filter_low # state-variable, each product and sum rounded by itself
passes 3
submix s 1 1000 0 0 t=tap
source a f32 1 1000 8 2 > s
submit a 1 noise:1 100
filter a 0 0.3 0.7
start a

scene filter_band
passes 3
submix s 1 1000 0 0 t=tap
source a f32 1 1000 8 2 > s
submit a 1 noise:1 100
filter a 1 0.3 0.7
start a

scene filter_high
passes 3
submix s 1 1000 0 0 t=tap
source a f32 1 1000 8 2 > s
submit a 1 noise:1 100
filter a 2 0.3 0.7
start a

scene filter_notch # two channels, each with its memory
passes 3
submix s 2 1000 0 0 t=tap
source a f32 2 1000 8 2 > s
submit a 1 noise:1 100
filter a 3 0.3 0.7
start a

scene filter_low_one_pole
passes 3
submix s 1 1000 0 0 t=tap
source a f32 1 1000 8 2 > s
submit a 1 noise:1 100
filter a 4 0.3 1
start a

scene filter_high_one_pole
passes 3
submix s 1 1000 0 0 t=tap
source a f32 1 1000 8 2 > s
submit a 1 noise:1 100
filter a 5 0.3 1
start a

scene filter_changes # at once, no glide; all kinds share a memory
passes 7
submix s 1 1000 0 0 t=tap
source a f32 1 1000 8 2 > s
submit a 1 noise:1 100
filter a 0 0.3 0.7
start a
@1 filter a 4 0.6 1
@2 filter a 1 0.2 1.3
@3 filter a 5 0.4 1
@4 filter a 3 0.9 0.2
@5 filter a 2 0.1 1

scene filter_shut # high-pass at 1 and low-pass at 0: silence, and both filters forget
passes 9
submix s 1 1000 0 0 t=tap
source a f32 1 1000 8 2 e=tap > s:
submit a 1 const:65536000 200
filter a 0 0.3 0.7
sendfilter a s 4 0.2 1
start a
@1 filter a 2 1 1
@2 filter a 0 0.3 0.7
@3 filter a 0 0 1
@4 filter a 0 0.3 0.7
@5 filter a 5 1 1
@6 filter a 0 0.3 0.7
@7 filter a 4 0 1
@8 filter a 0 0.3 0.7

scene filter_not_shut # the other kinds at 0 and 1 let sound through and remember
passes 7
submix s 1 1000 0 0 t=tap
source a f32 1 1000 8 2 > s
submit a 1 noise:1 200
filter a 0 0.3 0.7
start a
@1 filter a 1 0 1
@2 filter a 2 0 1
@3 filter a 3 0 1
@4 filter a 5 0 1
@5 filter a 0 1 1
@6 filter a 3 1 1

scene filter_unstable # nothing holds it back
passes 6
submix s 1 1000 0 0 t=tap
source a f32 1 1000 8 2 > s
submit a 1 noise:1 100
filter a 0 1 1.5
start a

scene filter_dies_away # subnormal numbers are zeros
passes 20
submix s 1 1000 0 0 t=tap
source a f32 1 1000 8 2 > s
submit a 1 imp:0 300
filter a 4 0.5 1
start a

scene filter_forgets_when_dry # both filters; the next buffer begins from nothing
passes 6
submix s 1 1000 0 0 t=tap
source a f32 1 1000 8 2 e=tap > s:
submit a 1 const:65536000 15
filter a 4 0.1 1
sendfilter a s 4 0.2 1
start a
@4 submit a 2 const:65536000 100

scene filter_remembers_a_stop # a stopped voice keeps what its filters had
passes 6
submix s 1 1000 0 0 t=tap
source a f32 1 1000 8 2 e=tap > s:
submit a 1 const:65536000 100
filter a 4 0.1 1
sendfilter a s 4 0.2 1
start a
@2 stop a
@4 start a

scene filter_forgets_with_tails # but one stopped with PLAY_TAILS goes on without input
passes 6
submix s 1 1000 0 0 t=tap
source a f32 1 1000 8 2 e=tap > s:
submit a 1 const:65536000 100
filter a 4 0.1 1
sendfilter a s 4 0.2 1
start a
@2 stop a tails
@4 start a

scene filter_of_a_source # after the rate conversion, before the effects; the send's after them
passes 3
submix s 1 1000 0 0 t=tap
source a f32 1 1500 8 2 e=tap g=gain h=tap > s:
param a 1 3
volume a 0.5
submit a 1 noise:1 100
filter a 0 0.3 0.7
sendfilter a s 2 0.2 0.9
start a

scene filter_of_a_send # before volume, channel volumes and matrix: none of its steps is filtered
passes 5
submix s 1 1000 0 0 t=tap
source a f32 2 1000 0 2 > s:
submit a 1 const:65536000 100
sendfilter a s 4 0.1 1
start a
@2 volume a 0.25
@3 matrix a s 2 1 1 0
@4 channels a 0.5 1

scene filter_of_a_submix # its volume, then the filter, effects, conversion, the send's filter
passes 5
submix t 1 2000 1 0 u=tap
submix s 1 1000 0 8 e=tap > t:
source a f32 1 1000 0 2 > s
submit a 1 const:65536000 100
filter s 4 0.1 1
sendfilter s t 4 0.2 1
start a
@3 volume s 0.25

scene filter_of_a_silent_submix # forgets as a dry source does
passes 6
submix t 1 1000 1 0 u=tap
submix s 1 1000 0 8 e=tap > t:
source a f32 1 1000 0 2 > s
submit a 1 const:65536000 20
filter s 4 0.1 1
sendfilter s t 4 0.2 1
start a
@4 submit a 2 const:65536000 100

scene shown-before-stopped
passes 5
submix z 1 1000 9 0 z=zero
submix y 1 2000 9 0 y=zero
submix u 1 1000 2 8 u=tap > z:
source d f32 1 1000 8 2 > u:
submit d 5 noise:7 200
filter d 0 0.5 1
sendfilter d u 0 0.4 1
filter u 0 0.3 1
sendfilter u z 0 0.2 1
getfilter d
getfilter d u
getfilter u
getfilter u z
@0 getfilter d
@0 getfilter d u
@0 getfilter u
@0 getfilter u z
!0 getfilter d
!0 getfilter d u
!0 getfilter u
!0 getfilter u z
@1 getfilter d
@1 getfilter d u
@1 getfilter u
@1 getfilter u z
!1 getfilter d
!1 getfilter d u
!1 getfilter u
!1 getfilter u z
@2 getfilter d
@2 getfilter d u
@2 getfilter u
@2 getfilter u z
!2 getfilter d
!2 getfilter d u
!2 getfilter u
!2 getfilter u z
@3 getfilter d
@3 getfilter d u
@3 getfilter u
@3 getfilter u z
!3 getfilter d
!3 getfilter d u
!3 getfilter u
!3 getfilter u z
on voice+ d 1 getfilter d
on voice+ d 1 getfilter d u
on voice+ d 1 getfilter u
on voice+ d 1 getfilter u z
on voice- d 1 getfilter d
on voice- d 1 getfilter d u
on voice- d 1 getfilter u
on voice- d 1 getfilter u z
on voice+ d 2 getfilter d
on voice+ d 2 getfilter d u
on voice+ d 2 getfilter u
on voice+ d 2 getfilter u z
on voice- d 2 getfilter d
on voice- d 2 getfilter d u
on voice- d 2 getfilter u
on voice- d 2 getfilter u z

scene shown-before-started
passes 5
submix z 1 1000 9 0 z=zero
submix y 1 2000 9 0 y=zero
submix u 1 1000 2 8 u=tap > z:
source d f32 1 1000 8 2 > u:
submit d 5 noise:7 200
filter d 0 0.5 1
sendfilter d u 0 0.4 1
filter u 0 0.3 1
sendfilter u z 0 0.2 1
getfilter d
getfilter d u
getfilter u
getfilter u z
start d
@0 getfilter d
@0 getfilter d u
@0 getfilter u
@0 getfilter u z
!0 getfilter d
!0 getfilter d u
!0 getfilter u
!0 getfilter u z
@1 getfilter d
@1 getfilter d u
@1 getfilter u
@1 getfilter u z
!1 getfilter d
!1 getfilter d u
!1 getfilter u
!1 getfilter u z
@2 getfilter d
@2 getfilter d u
@2 getfilter u
@2 getfilter u z
!2 getfilter d
!2 getfilter d u
!2 getfilter u
!2 getfilter u z
@3 getfilter d
@3 getfilter d u
@3 getfilter u
@3 getfilter u z
!3 getfilter d
!3 getfilter d u
!3 getfilter u
!3 getfilter u z
on voice+ d 1 getfilter d
on voice+ d 1 getfilter d u
on voice+ d 1 getfilter u
on voice+ d 1 getfilter u z
on voice- d 1 getfilter d
on voice- d 1 getfilter d u
on voice- d 1 getfilter u
on voice- d 1 getfilter u z
on voice+ d 2 getfilter d
on voice+ d 2 getfilter d u
on voice+ d 2 getfilter u
on voice+ d 2 getfilter u z
on voice- d 2 getfilter d
on voice- d 2 getfilter d u
on voice- d 2 getfilter u
on voice- d 2 getfilter u z

scene shown-in-pass+
passes 5
submix z 1 1000 9 0 z=zero
submix y 1 2000 9 0 y=zero
submix u 1 1000 2 8 u=tap > z:
source d f32 1 1000 8 2 > u:
submit d 5 noise:7 200
start d
@1 filter d 0 0.5 1
@1 sendfilter d u 0 0.4 1
@1 filter u 0 0.3 1
@1 sendfilter u z 0 0.2 1
@0 getfilter d
@0 getfilter d u
@0 getfilter u
@0 getfilter u z
!0 getfilter d
!0 getfilter d u
!0 getfilter u
!0 getfilter u z
@1 getfilter d
@1 getfilter d u
@1 getfilter u
@1 getfilter u z
!1 getfilter d
!1 getfilter d u
!1 getfilter u
!1 getfilter u z
@2 getfilter d
@2 getfilter d u
@2 getfilter u
@2 getfilter u z
!2 getfilter d
!2 getfilter d u
!2 getfilter u
!2 getfilter u z
@3 getfilter d
@3 getfilter d u
@3 getfilter u
@3 getfilter u z
!3 getfilter d
!3 getfilter d u
!3 getfilter u
!3 getfilter u z
on voice+ d 1 getfilter d
on voice+ d 1 getfilter d u
on voice+ d 1 getfilter u
on voice+ d 1 getfilter u z
on voice- d 1 getfilter d
on voice- d 1 getfilter d u
on voice- d 1 getfilter u
on voice- d 1 getfilter u z
on voice+ d 2 getfilter d
on voice+ d 2 getfilter d u
on voice+ d 2 getfilter u
on voice+ d 2 getfilter u z
on voice- d 2 getfilter d
on voice- d 2 getfilter d u
on voice- d 2 getfilter u
on voice- d 2 getfilter u z

scene shown-in-voice+
passes 5
submix z 1 1000 9 0 z=zero
submix y 1 2000 9 0 y=zero
submix u 1 1000 2 8 u=tap > z:
source d f32 1 1000 8 2 > u:
submit d 5 noise:7 200
start d
on voice+ d 2 filter d 0 0.5 1
on voice+ d 2 sendfilter d u 0 0.4 1
on voice+ d 2 filter u 0 0.3 1
on voice+ d 2 sendfilter u z 0 0.2 1
@0 getfilter d
@0 getfilter d u
@0 getfilter u
@0 getfilter u z
!0 getfilter d
!0 getfilter d u
!0 getfilter u
!0 getfilter u z
@1 getfilter d
@1 getfilter d u
@1 getfilter u
@1 getfilter u z
!1 getfilter d
!1 getfilter d u
!1 getfilter u
!1 getfilter u z
@2 getfilter d
@2 getfilter d u
@2 getfilter u
@2 getfilter u z
!2 getfilter d
!2 getfilter d u
!2 getfilter u
!2 getfilter u z
@3 getfilter d
@3 getfilter d u
@3 getfilter u
@3 getfilter u z
!3 getfilter d
!3 getfilter d u
!3 getfilter u
!3 getfilter u z
on voice+ d 1 getfilter d
on voice+ d 1 getfilter d u
on voice+ d 1 getfilter u
on voice+ d 1 getfilter u z
on voice- d 1 getfilter d
on voice- d 1 getfilter d u
on voice- d 1 getfilter u
on voice- d 1 getfilter u z
on voice+ d 2 getfilter d
on voice+ d 2 getfilter d u
on voice+ d 2 getfilter u
on voice+ d 2 getfilter u z
on voice- d 2 getfilter d
on voice- d 2 getfilter d u
on voice- d 2 getfilter u
on voice- d 2 getfilter u z

scene shown-between
passes 5
submix z 1 1000 9 0 z=zero
submix y 1 2000 9 0 y=zero
submix u 1 1000 2 8 u=tap > z:
source d f32 1 1000 8 2 > u:
submit d 5 noise:7 200
start d
!1 filter d 0 0.5 1
!1 sendfilter d u 0 0.4 1
!1 filter u 0 0.3 1
!1 sendfilter u z 0 0.2 1
@0 getfilter d
@0 getfilter d u
@0 getfilter u
@0 getfilter u z
!0 getfilter d
!0 getfilter d u
!0 getfilter u
!0 getfilter u z
@1 getfilter d
@1 getfilter d u
@1 getfilter u
@1 getfilter u z
!1 getfilter d
!1 getfilter d u
!1 getfilter u
!1 getfilter u z
@2 getfilter d
@2 getfilter d u
@2 getfilter u
@2 getfilter u z
!2 getfilter d
!2 getfilter d u
!2 getfilter u
!2 getfilter u z
@3 getfilter d
@3 getfilter d u
@3 getfilter u
@3 getfilter u z
!3 getfilter d
!3 getfilter d u
!3 getfilter u
!3 getfilter u z
on voice+ d 1 getfilter d
on voice+ d 1 getfilter d u
on voice+ d 1 getfilter u
on voice+ d 1 getfilter u z
on voice- d 1 getfilter d
on voice- d 1 getfilter d u
on voice- d 1 getfilter u
on voice- d 1 getfilter u z
on voice+ d 2 getfilter d
on voice+ d 2 getfilter d u
on voice+ d 2 getfilter u
on voice+ d 2 getfilter u z
on voice- d 2 getfilter d
on voice- d 2 getfilter d u
on voice- d 2 getfilter u
on voice- d 2 getfilter u z

scene shown-startlater
passes 5
submix z 1 1000 9 0 z=zero
submix y 1 2000 9 0 y=zero
submix u 1 1000 2 8 u=tap > z:
source d f32 1 1000 8 2 > u:
submit d 5 noise:7 200
@0 filter d 0 0.5 1
@0 sendfilter d u 0 0.4 1
@0 filter u 0 0.3 1
@0 sendfilter u z 0 0.2 1
@2 start d
@0 getfilter d
@0 getfilter d u
@0 getfilter u
@0 getfilter u z
!0 getfilter d
!0 getfilter d u
!0 getfilter u
!0 getfilter u z
@1 getfilter d
@1 getfilter d u
@1 getfilter u
@1 getfilter u z
!1 getfilter d
!1 getfilter d u
!1 getfilter u
!1 getfilter u z
@2 getfilter d
@2 getfilter d u
@2 getfilter u
@2 getfilter u z
!2 getfilter d
!2 getfilter d u
!2 getfilter u
!2 getfilter u z
@3 getfilter d
@3 getfilter d u
@3 getfilter u
@3 getfilter u z
!3 getfilter d
!3 getfilter d u
!3 getfilter u
!3 getfilter u z
on voice+ d 1 getfilter d
on voice+ d 1 getfilter d u
on voice+ d 1 getfilter u
on voice+ d 1 getfilter u z
on voice- d 1 getfilter d
on voice- d 1 getfilter d u
on voice- d 1 getfilter u
on voice- d 1 getfilter u z
on voice+ d 2 getfilter d
on voice+ d 2 getfilter d u
on voice+ d 2 getfilter u
on voice+ d 2 getfilter u z
on voice- d 2 getfilter d
on voice- d 2 getfilter d u
on voice- d 2 getfilter u
on voice- d 2 getfilter u z

scene shown-stopped-then
passes 5
submix z 1 1000 9 0 z=zero
submix y 1 2000 9 0 y=zero
submix u 1 1000 2 8 u=tap > z:
source d f32 1 1000 8 2 > u:
submit d 5 noise:7 200
@2 filter d 0 0.5 1
@2 sendfilter d u 0 0.4 1
@2 filter u 0 0.3 1
@2 sendfilter u z 0 0.2 1
start d
@1 stop d
@3 start d
@0 getfilter d
@0 getfilter d u
@0 getfilter u
@0 getfilter u z
!0 getfilter d
!0 getfilter d u
!0 getfilter u
!0 getfilter u z
@1 getfilter d
@1 getfilter d u
@1 getfilter u
@1 getfilter u z
!1 getfilter d
!1 getfilter d u
!1 getfilter u
!1 getfilter u z
@2 getfilter d
@2 getfilter d u
@2 getfilter u
@2 getfilter u z
!2 getfilter d
!2 getfilter d u
!2 getfilter u
!2 getfilter u z
@3 getfilter d
@3 getfilter d u
@3 getfilter u
@3 getfilter u z
!3 getfilter d
!3 getfilter d u
!3 getfilter u
!3 getfilter u z
on voice+ d 1 getfilter d
on voice+ d 1 getfilter d u
on voice+ d 1 getfilter u
on voice+ d 1 getfilter u z
on voice- d 1 getfilter d
on voice- d 1 getfilter d u
on voice- d 1 getfilter u
on voice- d 1 getfilter u z
on voice+ d 2 getfilter d
on voice+ d 2 getfilter d u
on voice+ d 2 getfilter u
on voice+ d 2 getfilter u z
on voice- d 2 getfilter d
on voice- d 2 getfilter d u
on voice- d 2 getfilter u
on voice- d 2 getfilter u z

scene shown-tails
passes 5
submix z 1 1000 9 0 z=zero
submix y 1 2000 9 0 y=zero
submix u 1 1000 2 8 u=tap > z:
source d f32 1 1000 8 2 > u:
submit d 5 noise:7 200
@2 filter d 0 0.5 1
@2 sendfilter d u 0 0.4 1
@2 filter u 0 0.3 1
@2 sendfilter u z 0 0.2 1
start d
@1 stop d tails
@0 getfilter d
@0 getfilter d u
@0 getfilter u
@0 getfilter u z
!0 getfilter d
!0 getfilter d u
!0 getfilter u
!0 getfilter u z
@1 getfilter d
@1 getfilter d u
@1 getfilter u
@1 getfilter u z
!1 getfilter d
!1 getfilter d u
!1 getfilter u
!1 getfilter u z
@2 getfilter d
@2 getfilter d u
@2 getfilter u
@2 getfilter u z
!2 getfilter d
!2 getfilter d u
!2 getfilter u
!2 getfilter u z
@3 getfilter d
@3 getfilter d u
@3 getfilter u
@3 getfilter u z
!3 getfilter d
!3 getfilter d u
!3 getfilter u
!3 getfilter u z
on voice+ d 1 getfilter d
on voice+ d 1 getfilter d u
on voice+ d 1 getfilter u
on voice+ d 1 getfilter u z
on voice- d 1 getfilter d
on voice- d 1 getfilter d u
on voice- d 1 getfilter u
on voice- d 1 getfilter u z
on voice+ d 2 getfilter d
on voice+ d 2 getfilter d u
on voice+ d 2 getfilter u
on voice+ d 2 getfilter u z
on voice- d 2 getfilter d
on voice- d 2 getfilter d u
on voice- d 2 getfilter u
on voice- d 2 getfilter u z

scene shown-starve
passes 5
submix z 1 1000 9 0 z=zero
submix y 1 2000 9 0 y=zero
submix u 1 1000 2 8 u=tap > z:
source d f32 1 1000 8 2 > u:
submit d 5 noise:7 200
flush d
@2 filter d 0 0.5 1
@2 sendfilter d u 0 0.4 1
@2 filter u 0 0.3 1
@2 sendfilter u z 0 0.2 1
start d
@0 getfilter d
@0 getfilter d u
@0 getfilter u
@0 getfilter u z
!0 getfilter d
!0 getfilter d u
!0 getfilter u
!0 getfilter u z
@1 getfilter d
@1 getfilter d u
@1 getfilter u
@1 getfilter u z
!1 getfilter d
!1 getfilter d u
!1 getfilter u
!1 getfilter u z
@2 getfilter d
@2 getfilter d u
@2 getfilter u
@2 getfilter u z
!2 getfilter d
!2 getfilter d u
!2 getfilter u
!2 getfilter u z
@3 getfilter d
@3 getfilter d u
@3 getfilter u
@3 getfilter u z
!3 getfilter d
!3 getfilter d u
!3 getfilter u
!3 getfilter u z
on voice+ d 1 getfilter d
on voice+ d 1 getfilter d u
on voice+ d 1 getfilter u
on voice+ d 1 getfilter u z
on voice- d 1 getfilter d
on voice- d 1 getfilter d u
on voice- d 1 getfilter u
on voice- d 1 getfilter u z
on voice+ d 2 getfilter d
on voice+ d 2 getfilter d u
on voice+ d 2 getfilter u
on voice+ d 2 getfilter u z
on voice- d 2 getfilter d
on voice- d 2 getfilter d u
on voice- d 2 getfilter u
on voice- d 2 getfilter u z

scene shown-op
passes 5
submix z 1 1000 9 0 z=zero
submix y 1 2000 9 0 y=zero
submix u 1 1000 2 8 u=tap > z:
source d f32 1 1000 8 2 > u:
submit d 5 noise:7 200
start d
@1 filter d 0 0.5 1 op=1
@1 sendfilter d u 0 0.4 1 op=1
@1 filter u 0 0.3 1 op=1
@1 sendfilter u z 0 0.2 1 op=1
@2 commit 1
@0 getfilter d
@0 getfilter d u
@0 getfilter u
@0 getfilter u z
!0 getfilter d
!0 getfilter d u
!0 getfilter u
!0 getfilter u z
@1 getfilter d
@1 getfilter d u
@1 getfilter u
@1 getfilter u z
!1 getfilter d
!1 getfilter d u
!1 getfilter u
!1 getfilter u z
@2 getfilter d
@2 getfilter d u
@2 getfilter u
@2 getfilter u z
!2 getfilter d
!2 getfilter d u
!2 getfilter u
!2 getfilter u z
@3 getfilter d
@3 getfilter d u
@3 getfilter u
@3 getfilter u z
!3 getfilter d
!3 getfilter d u
!3 getfilter u
!3 getfilter u z
on voice+ d 1 getfilter d
on voice+ d 1 getfilter d u
on voice+ d 1 getfilter u
on voice+ d 1 getfilter u z
on voice- d 1 getfilter d
on voice- d 1 getfilter d u
on voice- d 1 getfilter u
on voice- d 1 getfilter u z
on voice+ d 2 getfilter d
on voice+ d 2 getfilter d u
on voice+ d 2 getfilter u
on voice+ d 2 getfilter u z
on voice- d 2 getfilter d
on voice- d 2 getfilter d u
on voice- d 2 getfilter u
on voice- d 2 getfilter u z

scene shown-op-stopped
passes 5
submix z 1 1000 9 0 z=zero
submix y 1 2000 9 0 y=zero
submix u 1 1000 2 8 u=tap > z:
source d f32 1 1000 8 2 > u:
submit d 5 noise:7 200
filter d 0 0.5 1 op=1
sendfilter d u 0 0.4 1 op=1
filter u 0 0.3 1 op=1
sendfilter u z 0 0.2 1 op=1
commit 1
getfilter d
getfilter d u
getfilter u
getfilter u z
@0 getfilter d
@0 getfilter d u
@0 getfilter u
@0 getfilter u z
!0 getfilter d
!0 getfilter d u
!0 getfilter u
!0 getfilter u z
@1 getfilter d
@1 getfilter d u
@1 getfilter u
@1 getfilter u z
!1 getfilter d
!1 getfilter d u
!1 getfilter u
!1 getfilter u z
@2 getfilter d
@2 getfilter d u
@2 getfilter u
@2 getfilter u z
!2 getfilter d
!2 getfilter d u
!2 getfilter u
!2 getfilter u z
@3 getfilter d
@3 getfilter d u
@3 getfilter u
@3 getfilter u z
!3 getfilter d
!3 getfilter d u
!3 getfilter u
!3 getfilter u z
on voice+ d 1 getfilter d
on voice+ d 1 getfilter d u
on voice+ d 1 getfilter u
on voice+ d 1 getfilter u z
on voice- d 1 getfilter d
on voice- d 1 getfilter d u
on voice- d 1 getfilter u
on voice- d 1 getfilter u z
on voice+ d 2 getfilter d
on voice+ d 2 getfilter d u
on voice+ d 2 getfilter u
on voice+ d 2 getfilter u z
on voice- d 2 getfilter d
on voice- d 2 getfilter d u
on voice- d 2 getfilter u
on voice- d 2 getfilter u z

scene shown-two
passes 5
submix z 1 1000 9 0 z=zero
submix y 1 2000 9 0 y=zero
submix u 1 1000 2 8 u=tap > z:
source d f32 1 1000 8 2 > u:
submit d 5 noise:7 200
start d
@1 filter d 0 0.5 1
@1 sendfilter d u 0 0.4 1
@1 filter u 0 0.3 1
@1 sendfilter u z 0 0.2 1
@1 filter d 2 0.5 1
@1 sendfilter d u 2 0.4 1
@1 filter u 2 0.3 1
@1 sendfilter u z 2 0.2 1
@0 getfilter d
@0 getfilter d u
@0 getfilter u
@0 getfilter u z
!0 getfilter d
!0 getfilter d u
!0 getfilter u
!0 getfilter u z
@1 getfilter d
@1 getfilter d u
@1 getfilter u
@1 getfilter u z
!1 getfilter d
!1 getfilter d u
!1 getfilter u
!1 getfilter u z
@2 getfilter d
@2 getfilter d u
@2 getfilter u
@2 getfilter u z
!2 getfilter d
!2 getfilter d u
!2 getfilter u
!2 getfilter u z
@3 getfilter d
@3 getfilter d u
@3 getfilter u
@3 getfilter u z
!3 getfilter d
!3 getfilter d u
!3 getfilter u
!3 getfilter u z
on voice+ d 1 getfilter d
on voice+ d 1 getfilter d u
on voice+ d 1 getfilter u
on voice+ d 1 getfilter u z
on voice- d 1 getfilter d
on voice- d 1 getfilter d u
on voice- d 1 getfilter u
on voice- d 1 getfilter u z
on voice+ d 2 getfilter d
on voice+ d 2 getfilter d u
on voice+ d 2 getfilter u
on voice+ d 2 getfilter u z
on voice- d 2 getfilter d
on voice- d 2 getfilter d u
on voice- d 2 getfilter u
on voice- d 2 getfilter u z

scene shown-routes
passes 5
submix z 1 1000 9 0 z=zero
submix y 1 2000 9 0 y=zero
submix u 1 1000 2 8 u=tap > z:
source d f32 1 1000 8 2 > u:
submit d 5 noise:7 200
filter d 0 0.5 1
sendfilter d u 0 0.4 1
filter u 0 0.3 1
sendfilter u z 0 0.2 1
start d
!1 routes d u:
@0 getfilter d
@0 getfilter d u
@0 getfilter u
@0 getfilter u z
!0 getfilter d
!0 getfilter d u
!0 getfilter u
!0 getfilter u z
@1 getfilter d
@1 getfilter d u
@1 getfilter u
@1 getfilter u z
!1 getfilter d
!1 getfilter d u
!1 getfilter u
!1 getfilter u z
@2 getfilter d
@2 getfilter d u
@2 getfilter u
@2 getfilter u z
!2 getfilter d
!2 getfilter d u
!2 getfilter u
!2 getfilter u z
@3 getfilter d
@3 getfilter d u
@3 getfilter u
@3 getfilter u z
!3 getfilter d
!3 getfilter d u
!3 getfilter u
!3 getfilter u z
on voice+ d 1 getfilter d
on voice+ d 1 getfilter d u
on voice+ d 1 getfilter u
on voice+ d 1 getfilter u z
on voice- d 1 getfilter d
on voice- d 1 getfilter d u
on voice- d 1 getfilter u
on voice- d 1 getfilter u z
on voice+ d 2 getfilter d
on voice+ d 2 getfilter d u
on voice+ d 2 getfilter u
on voice+ d 2 getfilter u z
on voice- d 2 getfilter d
on voice- d 2 getfilter d u
on voice- d 2 getfilter u
on voice- d 2 getfilter u z

scene shown-rerate
passes 5
submix z 1 1000 9 0 z=zero
submix y 1 2000 9 0 y=zero
submix u 1 1000 2 8 u=tap > z:
source d f32 1 1000 8 2 > u:
submit d 5 noise:7 200
filter d 0 0.5 1
sendfilter d u 0 0.4 1
filter u 0 0.3 1
sendfilter u z 0 0.2 1
start d
!1 routes d y
!1 getfilter d
@2 getfilter d
!2 getfilter d

scene shown-rerate-stopped
passes 5
submix z 1 1000 9 0 z=zero
submix y 1 2000 9 0 y=zero
submix u 1 1000 2 8 u=tap > z:
source d f32 1 1000 8 2 > u:
submit d 5 noise:7 200
filter d 0 0.5 1
sendfilter d u 0 0.4 1
filter u 0 0.3 1
sendfilter u z 0 0.2 1
!1 routes d y
!1 getfilter d
@2 getfilter d
!2 getfilter d

scene shown-chain
passes 5
submix z 1 1000 9 0 z=zero
submix y 1 2000 9 0 y=zero
submix u 1 1000 2 8 u=tap > z:
source d f32 1 1000 8 2 > u:
submit d 5 noise:7 200
filter d 0 0.5 1
sendfilter d u 0 0.4 1
filter u 0 0.3 1
sendfilter u z 0 0.2 1
start d
!1 chain u q=tap
!1 chain d
@0 getfilter d
@0 getfilter d u
@0 getfilter u
@0 getfilter u z
!0 getfilter d
!0 getfilter d u
!0 getfilter u
!0 getfilter u z
@1 getfilter d
@1 getfilter d u
@1 getfilter u
@1 getfilter u z
!1 getfilter d
!1 getfilter d u
!1 getfilter u
!1 getfilter u z
@2 getfilter d
@2 getfilter d u
@2 getfilter u
@2 getfilter u z
!2 getfilter d
!2 getfilter d u
!2 getfilter u
!2 getfilter u z
@3 getfilter d
@3 getfilter d u
@3 getfilter u
@3 getfilter u z
!3 getfilter d
!3 getfilter d u
!3 getfilter u
!3 getfilter u z
on voice+ d 1 getfilter d
on voice+ d 1 getfilter d u
on voice+ d 1 getfilter u
on voice+ d 1 getfilter u z
on voice- d 1 getfilter d
on voice- d 1 getfilter d u
on voice- d 1 getfilter u
on voice- d 1 getfilter u z
on voice+ d 2 getfilter d
on voice+ d 2 getfilter d u
on voice+ d 2 getfilter u
on voice+ d 2 getfilter u z
on voice- d 2 getfilter d
on voice- d 2 getfilter d u
on voice- d 2 getfilter u
on voice- d 2 getfilter u z
