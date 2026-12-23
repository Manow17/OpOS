# Rate conversion: straight lines between neighbouring frames at any ratio, a
# frame late. Ramps say which frames were played: ramp:65536 counts in 2^-15.
# The tap of a submix at 1000 Hz sees 10 frames a pass.

scene ratio_refused # no pitch (flag 2) or no conversion (4); ratios past the ends are cut
passes 2
submix s 1 1000 0 0 t=tap
source a f32 1 1000 2 2 > s
source b f32 1 1000 4 2 > s
source c f32 1 2000 4 2 > s
source d f32 1 1000 0 2 > s
source e f32 1 1000 0 0.0001 > s
source f f32 1 1000 0 1025 > s
ratio a 0.5
ratio b 0.5
ratio d 3
submit d 1 ramp:65536 100
start d

scene ratio_one # nothing changes, nothing is late
passes 2
submix s 2 1000 0 0 t=tap
source a f32 2 1000 0 2 > s
submit a 1 noise:1 100
start a

scene ratio_two_that_make_one # 2000 Hz at half speed is no conversion either
passes 2
submix s 1 1000 0 0 t=tap
source a f32 1 2000 0 2 > s
ratio a 0.5
submit a 1 noise:1 100
start a

scene ratio_up # begins on the line up from a zero; the first pass takes a frame more
passes 3
submix s 1 1000 0 0 t=tap
source a f32 1 1000 0 2 > s
ratio a 1.5
submit a 1 ramp:65536 100
start a

scene ratio_down
passes 4
submix s 1 1000 0 0 t=tap
source a f32 1 1000 0 2 > s
ratio a 0.55
submit a 1 noise:1 100
start a

scene ratio_skips_a_frame # ten steps of 0.7 end just short of 7, but 7 frames are taken
passes 4
submix s 1 1000 0 0 t=tap
source a f32 1 1000 0 2 > s
ratio a 0.7
submit a 1 ramp:65536 100
start a

scene ratio_changes # each at once, from the same place; to 1 it skips to the next unread frame
passes 9
submix s 1 1000 0 0 t=tap
source a f32 1 1000 0 4 > s
submit a 1 ramp:65536 300
start a
@1 ratio a 1.5
@3 ratio a 1
@4 ratio a 0.55
@6 ratio a 3.3
@7 ratio a 0.75
@8 ratio a 1

scene ratio_1024 # still only two frames count: no average
passes 2
submix s 1 1000 0 0 t=tap
source a s16 1 1000 0 1024 > s
ratio a 1024
submit a 1 noise:1 25000
start a

scene ratio_least # 1/1024
passes 3
submix s 1 1000 0 0 t=tap
source a f32 1 1000 0 2 > s
ratio a 0
submit a 1 noise:1 100
start a

scene ratio_nan # accepted, and what is played is no number either, for good
passes 4
submix s 1 1000 0 0 t=tap
source a f32 1 1000 0 2 > s
ratio a nan
submit a 1 noise:1 100
start a
@2 ratio a 1.5

scene ratio_of_rates # 44100 to 48000 with floats
passes 4
submix s 2 48000 0 0 t=tap
source a f32 2 44100 0 2 > s
submit a 1 noise:1 3000
start a

scene ratio_of_16_bits # one and two channels of 16 bits are rounded their own way
passes 3
submix s 1 48000 0 0 t=tap
submix u 2 48000 0 0 v=tap
source a s16 1 44100 0 2 > s
source b s16 2 22050 0 2 > u
ratio b 1.1
submit a 1 noise:1 2000
submit b 1 noise:2 2000
start a
start b

scene ratio_of_24_bits # as floats
passes 2
submix s 1 48000 0 0 t=tap
source a s24 1 44100 0 2 > s
submit a 1 noise:1 2000
start a

scene ratio_of_four_channels # floats' last channel leans to the second across passes; 24 bits' does not
passes 3
submix s 4 1000 0 0 t=tap
submix u 4 1000 0 0 v=tap
source a f32 4 1000 0 2 > s
source b s24 4 1000 0 2 > u
ratio a 1.7
ratio b 1.7
submit a 1 noise:1 100
submit b 1 noise:1 100
start a
start b

scene ratio_across_buffers # their ends change nothing
passes 3
submix s 1 1000 0 0 t=tap
source a f32 1 1000 0 2 > s
ratio a 1.5
submit a 1 noise:1 7
submit a 2 noise:2 8
submit a 3 noise:3 100
start a

scene ratio_dry_in_a_pass # a line down to zero; the pass after goes on
passes 4
submix s 1 1000 0 0 t=tap
source a f32 1 1000 0 2 > s
ratio a 1.5
submit a 1 const:65536000 25
start a
@2 submit a 2 const:65536000 100

scene ratio_dry_for_a_pass # and here the sound begins anew
passes 6
submix s 1 1000 0 0 t=tap
source a f32 1 1000 0 2 > s
ratio a 1.5
submit a 1 const:65536000 25
start a
@4 submit a 2 const:65536000 100

scene ratio_after_a_stop # goes on where it was
passes 6
submix s 1 1000 0 0 t=tap
source a f32 1 1000 0 2 > s
ratio a 1.5
submit a 1 ramp:65536 100
start a
@2 stop a
@4 start a

scene ratio_after_tails # begins anew: the voice ran on without input
passes 6
submix s 1 1000 0 0 t=tap
source a f32 1 1000 0 2 > s
ratio a 1.5
submit a 1 ramp:65536 100
start a
@2 stop a tails
@4 start a

scene ratio_after_a_flush # of a stopped voice: begins anew
passes 6
submix s 1 1000 0 0 t=tap
source a f32 1 1000 0 2 > s
ratio a 1.5
submit a 1 const:65536000 100
start a
@2 stop a
@3 flush a
@4 submit a 2 const:65536000 100
@4 start a

scene ratio_that_needs_nothing # passes that take no frame are sound as long as a buffer is queued
passes 8
submix s 1 1000 0 0 t=tap
source a f32 1 1000 0 2 > s
ratio a 0.03
submit a 1 const:65536000 2
start a

scene ratio_of_a_submix # after its effects; each pass begins at the last frame of the one before
passes 4
submix t 1 1000 1 0 u=tap
submix s 1 1500 0 0 e=tap > t
source a f32 1 1500 0 2 > s
submit a 1 ramp:65536 100
start a

scene ratio_of_a_submix_up # 44100 to 48000, no error lives longer than a pass
passes 3
submix t 1 48000 1 0 u=tap
submix s 1 44100 0 0 > t
source a f32 1 44100 0 2 > s
submit a 1 noise:1 2000
start a

scene ratio_of_a_silent_submix # silence comes at once: the frame still to come is lost
passes 6
submix t 1 1000 1 0 u=tap
submix s 1 1500 0 0 e=tap > t
source a f32 1 1500 0 2 > s
submit a 1 const:65536000 30
start a
@4 submit a 2 const:65536000 100

scene ratio_of_odd_rates # a submix's rate is rounded to whole frames a pass
passes 1
submix s 1 11025 0 0 t=tap
submix u 1 44099 0 0 v=tap
source a f32 1 1000 0 2 > s
source b f32 1 1000 0 2 > u
submit a 1 ramp:65536 100
submit b 1 ramp:65536 100
start a
start b

scene no-pitch-s16-2-4410-4800
passes 6
submix z 1 4800 9 0 z=zero
submix u 2 4800 2 0 u=tap > z
source d s16 2 4410 2 2 > u
@1 start d
@2 submit d 5 noise:7 115

scene no-pitch-f32-1-4410-4800
passes 6
submix z 1 4800 9 0 z=zero
submix u 1 4800 2 0 u=tap > z
source d f32 1 4410 2 2 > u
@1 start d
@2 submit d 5 noise:7 115

scene no-pitch-s16-1-2205-1500
passes 6
submix z 1 1500 9 0 z=zero
submix u 1 1500 2 0 u=tap > z
source d s16 1 2205 2 2 > u
@1 start d
@2 submit d 5 noise:7 57

scene no-pitch-f32-2-2205-1500
passes 6
submix z 1 1500 9 0 z=zero
submix u 2 1500 2 0 u=tap > z
source d f32 2 2205 2 2 > u
@1 start d
@2 submit d 5 noise:7 57

scene no-pitch-u8-3-2205-1500
passes 6
submix z 1 1500 9 0 z=zero
submix u 3 1500 2 0 u=tap > z
source d u8 3 2205 2 2 > u
@1 start d
@2 submit d 5 noise:7 57

scene no-pitch-f32-4-1125-4800
passes 6
submix z 1 4800 9 0 z=zero
submix u 4 4800 2 0 u=tap > z
source d f32 4 1125 2 2 > u
@1 start d
@2 submit d 5 noise:7 29

scene no-pitch-s24-1-1125-4800
passes 6
submix z 1 4800 9 0 z=zero
submix u 1 4800 2 0 u=tap > z
source d s24 1 1125 2 2 > u
@1 start d
@2 submit d 5 noise:7 29

scene no-pitch-f32-1-3000-3000
passes 6
submix z 1 3000 9 0 z=zero
submix u 1 3000 2 0 u=tap > z
source d f32 1 3000 2 2 > u
@1 start d
@2 submit d 5 noise:7 78

scene no-pitch-s16-2-4800-1000
passes 6
submix z 1 1000 9 0 z=zero
submix u 2 1000 2 0 u=tap > z
source d s16 2 4800 2 2 > u
@1 start d
@2 submit d 5 noise:7 126

scene no-pitch-s32-1-1050-1000
passes 6
submix z 1 1000 9 0 z=zero
submix u 1 1000 2 0 u=tap > z
source d s32 1 1050 2 2 > u
@1 start d
@2 submit d 5 noise:7 26

scene no-pitch-f32-1-22050-7900
passes 6
submix z 1 7900 9 0 z=zero
submix u 1 7900 2 0 u=tap > z
source d f32 1 22050 2 2 > u
@1 start d
@2 submit d 5 noise:7 577
