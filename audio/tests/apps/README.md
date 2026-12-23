# Ordinary programs that play

C and C++ programs with nothing of OpOS in them (Phase 7 piece 21): a game,
players on WASAPI and waveOut, a DirectSound mixer. A test program in
`win/tests/c` starts one with an `// app: name` line; the sound step
(`xtask/src/sound`) runs them where they can be heard, in QEMU's WAV file.

A program that is started on Windows too must be silent there; the harness
reads its source (`xtask/src/sound/silent.rs`).
