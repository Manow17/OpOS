# What Windows's XAudio2 does

`record.cpp` plays small scenes on Windows's own XAudio2 2.9 and prints
everything a program can see: each callback, each state, each refusal, and the
bits of every sample that goes through an effect. `tests/recordings.rs` plays
the same scenes on OpOS's engine and wants the same lines.

| File | About |
|---|---|
| `graph.xs` | the order of voices, callbacks and effects; silence; routes and chains that change |
| `gains.xs` | when volumes and matrices act, alone, together and in operation sets |
| `glides.xs` | how new gains are reached in a millisecond, for each layout, and when they are there at once |
| `mixing.xs` | the order of the additions, for 1 to 8 channels into 1 to 8 |
| `layouts.xs` | the matrix a new route gets, for each speaker mask |
| `queues.xs` | buffers, loops, flushes, the end of a stream |
| `filters.xs`, `ratios.xs` | filters and what their getters say; rates, frequency ratios, sources without pitch |
| `random.xs` | scenes by chance |

Each `.txt` is the recording of the `.xs` beside it.

## Scenes

`scene name` begins one, `passes n` and `master channels rate [effects]` may
follow. The other lines are commands. They run before the first pass, or

| Before the command | When it runs |
|---|---|
| `@n` | in OnProcessingPassStart of pass n |
| `!n` | after pass n, with the engine stopped |
| `on event voice k` | in the k-th callback of this kind: `voice+`, `voice-`, `buffer+`, `buffer-`, `loop`, `stream-` |

| Command | |
|---|---|
| `submix name channels rate stage flags [effects] [> sends]` | a send is a voice's name, with `:` at its end if it has a filter; `>` alone: no sends |
| `source name format[/mask] channels rate flags maxratio [effects] [> sends]` | formats `u8 s16 s24 s32 f32` |
| `submit voice context generator frames [eos] [play=begin,length] [loop=begin,length,count] [bytes=n]` | generators `noise:seed const:value imp:at ramp:step wave:period` |
| `start`, `stop [tails]`, `exitloop`, `flush`, `eos`, `state`, `destroy` | the voice's name comes first |
| `volume v x`, `channels v x...`, `matrix v to from into x...`, `ratio v x`, `rate v hz` | `to` can be `-`: none given |
| `filter v kind frequency q`, `sendfilter v to kind frequency q` | |
| `effect v i on`, `param v i x`, `chain v [effects]`, `routes v [sends]` | |
| `getmatrix v to from into`, `getfilter v [to]`, `commit set`, `note word` | |

`op=n` at the end puts a command into an operation set. An effect is
`name=kind[,channels][,off]`: `tap` passes its input on, `zero` gives zeros,
`gain` multiplies, `echo` adds the pass before, `sum` adds the channels.

## Recording

Nothing is heard: the voices end in effects that note what comes and give
zeros, and the mastering voice's volume is 2^-20. In a Visual Studio prompt:

    cl /nologo /O2 /MT /EHsc /D_CRT_SECURE_NO_WARNINGS /D_WIN32_WINNT=0x0A00 record.cpp
    record graph.xs > graph.txt

A scene lasts as long as its passes, a hundredth of a second each. Some make
Windows itself hang, so give the program a time limit. Known to do it:

* SetOutputVoices while a Start or a matrix waits in an operation set that is
  then committed.
* StopEngine while a flush waits, if OnBufferEnd then calls XAudio2.
* Committing a stop with tails for a voice that is stopped.
* A chain that is refused because it changes the number of channels.
