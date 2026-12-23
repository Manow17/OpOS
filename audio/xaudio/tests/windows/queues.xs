# A source voice's buffer queue: what is refused, the order of the callbacks,
# loops, flushes, ends of stream, and what GetState says meanwhile.
# The tap at 1000 Hz sees 10 frames a pass, and ramps say which frames they are:
# buffer 1 counts in ones (ramp:65536), 2 in hundreds, 3 in two hundreds, ...

scene refused_buffers # empty, half frames, over 2^31 bytes, unknown flags
passes 0
submix s 1 1000 0 0 t=zero
source a s16 1 1000 0 2 > s
source b s24 2 1000 0 2 > s
submit a 1 ramp:65536 20 bytes=0
submit a 1 ramp:65536 20 bytes=21
submit a 1 ramp:65536 20 bytes=0x80000002
submit b 1 ramp:65536 20 bytes=9
state a
state b
submit b 2 ramp:65536 20 bytes=12
submit a 2 ramp:65536 20 bytes=0x80000000
state a
state b

scene refused_play_regions # they end in the buffer and are not empty
passes 0
submix s 1 1000 0 0 t=zero
source a s16 1 1000 0 2 > s
submit a 1 ramp:65536 20 play=10,11
submit a 1 ramp:65536 20 play=20,0
submit a 1 ramp:65536 20 play=4294967295,2
submit a 1 ramp:65536 20 play=2,4294967295
state a
submit a 2 ramp:65536 20 play=19,0
submit a 2 ramp:65536 20 play=0,20
state a

scene refused_loops # at most 255 turns; the regions only with some
passes 0
submix s 1 1000 0 0 t=zero
source a s16 1 1000 0 2 > s
submit a 1 ramp:65536 20 loop=0,0,256
submit a 1 ramp:65536 20 loop=1,0,0
submit a 1 ramp:65536 20 loop=0,1,0
submit a 1 ramp:65536 20 loop=10,11,1
submit a 1 ramp:65536 20 loop=20,0,1
submit a 1 ramp:65536 20 loop=4294967295,2,1
state a
submit a 2 ramp:65536 20 loop=0,0,255
submit a 2 ramp:65536 20 loop=19,0,1
state a

scene refused_loops_of_a_play_region # frames 5 to 10: a loop begins and ends in it, or begins before
passes 0
submix s 1 1000 0 0 t=zero
source a s16 1 1000 0 2 > s
submit a 1 ramp:65536 20 play=5,5 loop=0,5,1
submit a 1 ramp:65536 20 play=5,5 loop=6,5,1
submit a 1 ramp:65536 20 play=5,5 loop=10,0,1
submit a 1 ramp:65536 20 play=5,0 loop=0,5,1
state a
submit a 2 ramp:65536 20 play=5,5 loop=0,6,1
submit a 2 ramp:65536 20 play=5,5 loop=4,0,1
submit a 2 ramp:65536 20 play=5,5 loop=9,1,1
state a

scene several_in_a_pass # one of a single frame; no gaps
passes 4
submix s 1 1000 0 0 t=zero
source a s16 1 1000 0 2 > s
submit a 1 ramp:65536 15
submit a 2 ramp:6553600 3
submit a 3 const:131072000 1
submit a 4 ramp:19660800 11
start a
@0 state a
@1 state a
@2 state a
@3 state a

scene ends_with_the_pass # and is told in it; the next begins in the next
passes 4
submix s 1 1000 0 0 t=zero
source a s16 1 1000 0 2 > s
submit a 1 ramp:65536 10
submit a 2 ramp:6553600 10 eos
start a
@1 state a
@2 state a
@3 submit a 3 ramp:13107200 5

scene end_of_stream_in_the_middle # the count begins again, seen after the pass
passes 4
submix s 1 1000 0 0 t=zero
source a s16 1 1000 0 2 > s
submit a 1 ramp:65536 15 eos
submit a 2 ramp:6553600 9
start a
on buffer- a 1 state a
on stream- a 1 state a
on buffer+ a 2 state a
on voice- a 2 state a
@3 state a

scene end_of_stream_marks_the_last # called before the start, then in a pass's start: the later submit is in
passes 4
submix s 1 1000 0 0 t=zero
source a s16 1 1000 0 2 > s
eos a
submit a 1 ramp:65536 5
submit a 2 ramp:6553600 5
eos a
submit a 3 ramp:13107200 15
start a
@1 eos a
@1 submit a 4 ramp:19660800 3
@2 state a
@3 state a

scene end_of_stream_in_buffer-_waits # what ends in the same pass ends no stream
passes 3
submix s 1 1000 0 0 t=zero
source a s16 1 1000 0 2 > s
submit a 1 ramp:65536 5
start a
on buffer- a 1 submit a 2 ramp:6553600 3
on buffer- a 1 eos a
@1 state a

scene loop_turns # the region once, and as many times more
passes 4
submix s 1 1000 0 0 t=zero
source a s16 1 1000 0 2 > s
submit a 1 ramp:65536 8 loop=2,3,2
submit a 2 ramp:6553600 3
start a
on loop a 1 state a
on buffer- a 1 state a
@1 state a
@2 state a

scene loop_of_one_frame # a callback each turn
passes 3
submix s 1 1000 0 0 t=zero
source a s16 1 1000 0 2 > s
submit a 1 ramp:65536 8 loop=2,1,5
start a
@1 state a

scene loop_ends_with_the_pass # and turns in it
passes 3
submix s 1 1000 0 0 t=zero
source a s16 1 1000 0 2 > s
submit a 1 ramp:65536 10 loop=5,0,2
start a

scene loop_of_length_0 # to the end of the play region, from before it
passes 3
submix s 1 1000 0 0 t=zero
source a s16 1 1000 0 2 > s
submit a 1 ramp:65536 20 play=5,6 loop=4,0,2
start a

scene loop_left # an endless one, in the middle of a turn
passes 4
submix s 1 1000 0 0 t=zero
source a s16 1 1000 0 2 > s
submit a 1 ramp:65536 8 loop=2,3,255
submit a 2 ramp:6553600 3
start a
@2 exitloop a
@3 state a

scene loop_left_in_its_callback # at once: once more through
passes 2
submix s 1 1000 0 0 t=zero
source a s16 1 1000 0 2 > s
submit a 1 ramp:65536 8 loop=2,1,30
start a
on loop a 1 exitloop a

scene loop_not_left # before the buffer begins ExitLoop does nothing
passes 4
submix s 1 1000 0 0 t=zero
source a s16 1 1000 0 2 > s
submit a 1 ramp:65536 8 loop=2,3,1
submit a 2 ramp:6553600 9 loop=2,3,2
exitloop a
start a
on buffer+ a 1 exitloop a
on voice+ a 1 exitloop a
on buffer- a 1 exitloop a

scene flush_started # keeps the buffer it plays
passes 4
submix s 1 1000 0 0 t=zero
source a s16 1 1000 0 2 > s
submit a 1 ramp:65536 25
submit a 2 ramp:6553600 5
submit a 3 ramp:13107200 5 eos
start a
on buffer- a 1 state a
on buffer- a 2 state a
@1 flush a
@1 state a
@2 state a
@3 state a

scene flush_before_the_next_begins # the first ended with the pass: nothing to keep
passes 3
submix s 1 1000 0 0 t=zero
source a s16 1 1000 0 2 > s
submit a 1 ramp:65536 10
submit a 2 ramp:6553600 15
submit a 3 ramp:13107200 15
start a
@1 flush a
@2 state a

scene flush_stopped # takes all, and the count stays
passes 5
submix s 1 1000 0 0 t=zero
source a s16 1 1000 0 2 > s
submit a 1 ramp:65536 25
submit a 2 ramp:6553600 5
start a
on buffer- a 1 state a
@1 stop a
@1 flush a
@1 state a
@2 submit a 3 ramp:13107200 5
@2 state a
@3 start a
@4 state a

scene flush_then_submit # in a callback, the later submit goes too
passes 3
submix s 1 1000 0 0 t=zero
source a s16 1 1000 0 2 > s
submit a 1 ramp:65536 25
submit a 2 ramp:6553600 5
start a
@1 stop a
@1 flush a
@1 submit a 3 ramp:13107200 15
@1 start a
@2 state a

scene flush_in_the_pass # waits for the next one
passes 4
submix s 1 1000 0 0 t=zero
source a s16 1 1000 0 2 > s
submit a 1 ramp:65536 5
submit a 2 ramp:6553600 25
submit a 3 ramp:13107200 5
start a
on buffer- a 1 flush a
on buffer- a 1 state a
@1 state a

scene flush_takes_what_its_callbacks_submit
passes 3
submix s 1 1000 0 0 t=zero
source a s16 1 1000 0 2 > s
submit a 1 ramp:65536 15
submit a 2 ramp:6553600 15
submit a 3 ramp:13107200 15
start a
@1 flush a
on buffer- a 1 submit a 4 ramp:19660800 5
on buffer- a 1 eos a
on buffer- a 3 submit a 5 ramp:26214400 5
on buffer- a 3 state a
@2 state a

scene flush_of_two_voices # in the order they were asked for, before any plays
passes 3
submix s 1 1000 0 0 t=zero
source a s16 1 1000 0 2 > s
source b s16 1 1000 0 2 > s
source c s16 1 1000 0 2 > s
submit a 1 ramp:65536 5
submit a 2 ramp:6553600 5
submit b 3 ramp:13107200 5
submit c 4 ramp:19660800 25
start c
@1 flush b
@1 flush a

scene submit_in_callbacks # plays in the same pass, without a gap
passes 4
submix s 1 1000 0 0 t=zero
source a s16 1 1000 0 2 > s
submit a 1 ramp:65536 2 eos
start a
on voice+ a 1 submit a 2 ramp:6553600 2
on buffer+ a 1 submit a 3 ramp:13107200 2
on stream- a 1 submit a 4 ramp:19660800 2
on buffer- a 4 submit a 5 ramp:26214400 4
on voice- a 1 state a
on voice+ a 3 submit a 6 ramp:32768000 2

scene stop_in_buffer- # the pass is played to its end
passes 4
submix s 1 1000 0 0 t=zero
source a s16 1 1000 0 2 > s
submit a 1 ramp:65536 5
submit a 2 ramp:6553600 15
start a
on buffer- a 1 stop a
@1 state a
@2 start a
@2 state a

scene count_at_twice_the_rate # source frames taken, the resampler's one ahead too
passes 4
submix s 1 1000 0 0 t=zero
source a s16 1 1000 0 2 > s
ratio a 2
submit a 1 ramp:65536 21
submit a 2 ramp:6553600 15
start a
@1 state a
@2 state a
@3 state a

scene samples_u8
passes 2
submix s 1 1000 0 0 t=zero
source a u8 1 1000 0 2 > s
submit a 1 noise:1 20
start a

scene samples_s24
passes 2
submix s 1 1000 0 0 t=zero
source a s24 1 1000 0 2 > s
submit a 1 noise:2 20
start a

scene samples_s32 # rounded to the nearest float, ties to even
passes 3
submix s 1 1000 0 0 t=zero
source a s32 1 1000 0 2 > s
submit a 1 noise:3 20
submit a 2 ramp:16777217 10
start a

scene samples_f32
passes 2
submix s 1 1000 0 0 t=zero
source a f32 1 1000 0 2 > s
submit a 1 noise:4 20
start a

scene queue_full # 64 at most; a place is free in buffer-
passes 1
submix s 1 1000 0 0 t=zero
source a s16 1 1000 0 2 > s
submit a 1 ramp:65536 9
submit a 2 ramp:6553600 9
submit a 3 ramp:13107200 9
submit a 4 ramp:19660800 9
submit a 5 ramp:26214400 9
submit a 6 ramp:32768000 9
submit a 7 ramp:39321600 9
submit a 8 ramp:45875200 9
submit a 9 ramp:52428800 9
submit a 10 ramp:65536 9
submit a 11 ramp:65536 9
submit a 12 ramp:65536 9
submit a 13 ramp:65536 9
submit a 14 ramp:65536 9
submit a 15 ramp:65536 9
submit a 16 ramp:65536 9
submit a 17 ramp:65536 9
submit a 18 ramp:65536 9
submit a 19 ramp:65536 9
submit a 20 ramp:65536 9
submit a 21 ramp:65536 9
submit a 22 ramp:65536 9
submit a 23 ramp:65536 9
submit a 24 ramp:65536 9
submit a 25 ramp:65536 9
submit a 26 ramp:65536 9
submit a 27 ramp:65536 9
submit a 28 ramp:65536 9
submit a 29 ramp:65536 9
submit a 30 ramp:65536 9
submit a 31 ramp:65536 9
submit a 32 ramp:65536 9
submit a 33 ramp:65536 9
submit a 34 ramp:65536 9
submit a 35 ramp:65536 9
submit a 36 ramp:65536 9
submit a 37 ramp:65536 9
submit a 38 ramp:65536 9
submit a 39 ramp:65536 9
submit a 40 ramp:65536 9
submit a 41 ramp:65536 9
submit a 42 ramp:65536 9
submit a 43 ramp:65536 9
submit a 44 ramp:65536 9
submit a 45 ramp:65536 9
submit a 46 ramp:65536 9
submit a 47 ramp:65536 9
submit a 48 ramp:65536 9
submit a 49 ramp:65536 9
submit a 50 ramp:65536 9
submit a 51 ramp:65536 9
submit a 52 ramp:65536 9
submit a 53 ramp:65536 9
submit a 54 ramp:65536 9
submit a 55 ramp:65536 9
submit a 56 ramp:65536 9
submit a 57 ramp:65536 9
submit a 58 ramp:65536 9
submit a 59 ramp:65536 9
submit a 60 ramp:65536 9
submit a 61 ramp:65536 9
submit a 62 ramp:65536 9
submit a 63 ramp:65536 9
submit a 64 ramp:65536 9
submit a 65 ramp:65536 9
state a
start a
on buffer+ a 1 submit a 66 ramp:65536 9
on buffer- a 1 submit a 67 ramp:65536 9
on buffer- a 1 submit a 68 ramp:65536 9
on voice- a 1 state a

scene engine_stopped # nothing waits: each call acts before the next is made
passes 4
submix s 1 1000 0 0 t=zero
source a s16 1 1000 0 2 > s
submit a 1 ramp:65536 15
submit a 2 ramp:6553600 5
start a
!0 flush a
!0 submit a 3 ramp:13107200 8
!0 eos a
!0 submit a 4 ramp:19660800 8
!0 state a
!1 stop a
!1 flush a
!1 submit a 5 ramp:26214400 8
!1 start a
!1 state a

scene engine_stops_first # what waited is done by then
passes 3
submix s 1 1000 0 0 t=zero
source a s16 1 1000 0 2 > s
submit a 1 ramp:65536 15
submit a 2 ramp:6553600 5
start a
on voice- a 1 flush a
!0 state a
!0 submit a 3 ramp:13107200 8

scene endless-4410-3-1
passes 4
submix z 1 4410 9 0 z=zero
source v s16 1 4410 0 5 > z
submit v 3 noise:94 9 loop=3,1,255
start v

scene endless-4410-0-1
passes 4
submix z 1 4410 9 0 z=zero
source v s16 1 4410 0 5 > z
submit v 3 noise:94 9 loop=0,1,255
start v

scene endless-4410-3-2
passes 4
submix z 1 4410 9 0 z=zero
source v s16 1 4410 0 5 > z
submit v 3 noise:94 9 loop=3,2,255
start v

scene endless-4800-8-1
passes 4
submix z 1 4800 9 0 z=zero
source v s16 1 4800 0 5 > z
submit v 3 noise:94 9 loop=8,1,255
start v

scene endless-19200-5-3
passes 4
submix z 1 4800 9 0 z=zero
source v s16 1 19200 0 5 > z
submit v 3 noise:94 9 loop=5,3,255
start v

scene endless-20000-5-2
passes 4
submix z 1 4800 9 0 z=zero
source v s16 1 20000 0 5 > z
submit v 3 noise:94 20 loop=5,2,255
start v
