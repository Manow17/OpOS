# What Windows's shader compiler does with our HLSL

`opos-hlsl` (`win/d3d/hlsl`) is compared with recordings, so its tests need no Windows. This
folder has the sources, all our own, and what packs the recordings.

| | |
|---|---|
| `shaders/` | small shaders for the judge of `gpu/d3d/dxbc/windows`, which runs them on WARP |
| `programs/` | the shaders of our programs and scenes, each included from where it lives; those that can run on WARP as the judge binds things say `// stage`, the others `// profile` and why |
| `layouts/` | odd constant buffers, structured buffers, bindings and signatures: what counts is the reflection |
| `mistakes/` | one usual mistake a file: what counts is the message. `fxc says nothing to this` stands where Windows is silent |
| `win/d3d/hlsl/windows/facts.cpp` | compiles files with `D3DCompile` and prints the reflection, or only the messages |
| `pack.py` | makes `win/d3d/hlsl/tests/data` of what was recorded |
| `random.py` | random shaders for the judge |

## Recording again

With MinGW's g++ and Python, in this folder; nothing uses the graphics card.

    mkdir out
    g++ -O1 -Wall -static -o out/judge.exe ../../../../gpu/d3d/dxbc/windows/judge.cpp -ld3d11 -ld3dcompiler
    g++ -O1 -Wall -static -o out/facts.exe ../../../d3d/hlsl/windows/facts.cpp -ld3dcompiler
    out/judge.exe -I ../../../../gpu/d3d/dxbc/windows out shaders/*.hlsl $(grep -l "^// stage" programs/*.hlsl)
    cd layouts;  ../out/facts.exe *.hlsl > ../out/facts.txt; cd ..
    cd programs; ../out/facts.exe -I ../../../../../gpu/d3d/dxbc/windows *.hlsl >> ../out/facts.txt; cd ..
    cd mistakes; ../out/facts.exe -m *.hlsl > ../out/mistakes.txt; cd ..
    python pack.py out/facts.txt out/mistakes.txt out

Every case must run (`0 failed`), and `pack.py` names the shaders it leaves out because the
ways to compile them gave different results: there fxc is at fault or the shader has
undefined behaviour, and it should be changed. Delete `out` afterwards.

## What a source says of itself

Comments at its beginning. For the judge, as in `gpu/d3d/dxbc/windows/README.md`: `// stage cs`,
`// models 4_0 5_0`, `// samples 4`, `// inexact`; and `#define NO_WORLD` before `world.hlsl` is
included, in shaders whose own buffers get the first registers. For `facts`: `// profile ps_4_0
ps_5_0`, `// entry other` and `// flags 8` (hexadecimal, `D3DCOMPILE_...`), or the judge's lines.
Both define `__SHADER_TARGET_MAJOR` and `__SHADER_TARGET_MINOR`, and `sample` as nothing in 4_0.

## The recordings

Each file is the size of its content (4 bytes, little endian) and then zlib.

- `warp.z` has the judge's records (`CASE`, see `gpu/d3d/dxbc/windows/README.md`) with a container of
  length 0. There is one for each shader and model, called `<name> <model>`, and the stage is in
  its own byte. The world they start from is `gpu/d3d/dxbc/tests/data/world.z`.
- `facts.txt.z` is what `facts` prints for `layouts/` and `programs/`: for each file and profile

      == file.hlsl ps_5_0
      <warnings, or errors and then "fails" with the HRESULT and nothing more>
      in|out|patch NAME index rREG mMASK rwMASK svN tTYPE sSTREAM pMINPREC
      bind NAME type N at N count N space N id N flags N returns N dimension N samples N
      buffer NAME type N size N flags N variables N
        var NAME at N size N flags N [textures a+n samplers a+n] [default hex]
          type: +off class N type N RxC [elements] members N "name"     (members below, further in)
      group x y z
      geometry input N topology N vertices N instances N
      hull input N points N output N partitioning N domain N
      domain points N domain N
      flags HEX requires HEX sample 0|1

  The numbers are those of `d3dcommon.h` and `d3d12shader.h`.
- `random.z` has 60 sources of `random.py` (seed 61) with a 0 between them, for what needs no Windows: they do
  the same as the front gives them and after they were DXBC. `python pack.py --random <folder>` made it.
- `mistakes.txt.z` is what `facts -m` prints for `mistakes/`: the `==` line, the messages, and
  `compiles` or `fails` with the HRESULT.

## Ours on WARP

What the DXBC of `opos-hlsl` does on WARP itself is a test of `opos-d3d-compiler`: `win/d3d/compiler/tests/warp.rs`
says how it is judged, which a change of the compiler or a new shader makes necessary again.

## Random shaders

    python random.py <seed> <count> out/random
    out/judge.exe -I ../../../../gpu/d3d/dxbc/windows out/judged out/random/*.hlsl

Then `OPOS_HLSL_SHADERS=out/random OPOS_HLSL_WARP=out/judged` before
`cargo test -p opos-hlsl --release --test warp our_shaders` compares ours with them. They have no undefined
behaviour, so what `/Od` and `/O3` make of one should do the same. `d3dcompiler_47.dll` does
not always manage that. `random.py` keeps away from what it was found to compile wrongly when it
optimizes; ours has to do what the source says:

- A `switch` with one case and no `default`: the case is taken whatever the value is.
- A `switch` with several cases in an `if` whose condition is constant: a wrong case, or none.
- A `return` under a condition, in a `switch` in a loop: it is forgotten.
- An array or matrix written in a `switch`: a later read may give what was there before.
- `a[1]._m01_m31_m10_m20 -= ...`, several elements of a matrix in an array: others change or stay.
- Array elements that are plain copies of `f[i]`, read with a variable index: the wrong element.
- `abs` of an int counts as positive in `/`, `%`, `min` and the like, also for -2147483648.

Of the 1170 shaders of the seeds 41 to 46 and 51 to 53 (130 each) all are the same. One in some hundreds
makes the DLL itself crash (seed 4, number 149): then the judge ends without a word and writes
nothing. The shader to take out comes soon after the last one it named, as it prints in blocks.
