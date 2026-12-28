# WARP as judge

`judge.cpp` compiles our shaders with Windows's compiler, runs them on WARP and records what came out; `tests/` does the
same with the translator and OpOS's interpreter. `tests/data` has a selection, so the tests need no Windows SDK.

    g++ -O1 -Wall -o judge.exe judge.cpp -ld3d11 -ld3dcompiler
    judge.exe -I . <out> shaders/cs-flow.hlsl ...           records some
    set OPOS_DXBC_WARP=<out> & cargo test -p opos-dxbc      compares them
    python random.py <seed> <count> <folder>                random HLSL
    cargo run -p opos-dxbc --example assemble ...           programs/*.asm and random bytecode: what HLSL cannot say
    cargo run -p opos-dxbc --example listing ...            our listing against fxc's
    python pack.py ../tests/data <out>...                   packs the selection

`gpu/d3d/dxbc/windows/world.hlsl` is the world (read it first). More of it, for compute shaders
(declare only what you use, exactly so; pixel shaders may use u4 to u7 as well, and no more than 4 targets then):

    RWByteAddressBuffer o : register(u0);              // 16 KiB, zeros: where results go
    RWStructuredBuffer<uint4> us : register(u1);       // 16 bytes each, 64 elements, WITH a counter that starts at 5
    RWTexture2D<uint> u2 : register(u2);               // R32_UINT, 16 x 16
    RWBuffer<int> ub : register(u3);                   // R32_SINT, 64 elements
    AppendStructuredBuffer<uint> ua : register(u4);    // 64 elements, counter starts at 0
    ConsumeStructuredBuffer<uint> uc : register(u5);   // 64 elements, counter starts at 40
    RWTexture2DArray<float4> u2a : register(u6);       // R32G32B32A32_FLOAT, 8 x 8, 3 layers
    RWTexture3D<float> u3 : register(u7);              // R32_FLOAT, 8 x 4 x 4

(cs_4_0 and cs_4_1 have only u0, a raw or structured buffer.) What u1 to u7 start with is in world.bin.

* Compute: `Dispatch(2, 1, 1)`; the shader has its own numthreads (at most 64 threads a group).
* Pixel: a triangle over a whole 8 x 8 target, w = 1; targets SV_Target0-3 are RGBA32 of the kind the
  shader's output signature says (float, uint, int), cleared to 0; no blending; depth D32_FLOAT cleared to
  0.5, test ALWAYS, written; with 1 or 4 samples a pixel (`// samples 4`), sample mask all ones.
  The triangle's corners are at (0, 0), (16, 0) and (0, 16) of a 16 x 16 viewport with an 8 x 8 scissor: WARP cuts
  a triangle that leaves the viewport in two and shades the pixels at the seam twice. Every input is a plane of
  short binary fractions, so exact: with x and y = position / 8, z = 0.25 + x / 4 + y / 8 (see `whole_target`).
  Samples lie as in Direct3D's standard pattern of 4: (-2, -6), (6, -2), (-6, 2), (2, 6) sixteenths from the centre.
  Shaders may write u4 to u7 only if they have at most 4 targets; else nothing is bound there.
* Vertex: 32 points, 2 instances; all output registers go to a stream-output buffer.
* Geometry: 1 instance of the 32 vertices behind a fixed vertex shader that gives
  `struct V { float4 p : SV_Position; float4 a : A; nointerpolation uint4 n : N; };` with p, n of the vertex buffer and
  a = p * 0.5 + 1. The primitives are what the bytecode declares, as a list from vertex 0 on, the rest is left out:
  32 points, 16 lines, 10 triangles, 8 lines or 5 triangles with adjacency, 32 / n patches.
* Hull: behind the same vertex shader, 32 / n patches of its n input points, followed by the judge's domain shader, which
  stores all it sees of its patch.
* Domain: behind a hull shader the judge makes for its signatures (domain, points, constants): partitioning integer,
  triangle_cw or line, factors always 2, 3, 4, (1) at the edges and 3, (2) inside, 2 and 5 for isolines; 32 / n patches of n points.
* Vertex, geometry, hull and domain shaders find u0 to u7 too, but how often WARP runs a vertex or domain shader
  for one vertex is its own affair.

The judge defines `__SHADER_TARGET_MAJOR` and `__SHADER_TARGET_MINOR` for each model (D3DCompile itself defines
neither). For ps_4_0 it defines the word `sample` as nothing: 4.0 knows no inputs per sample.

**Model 5_1**: Direct3D 11 refuses it, even at feature level 12_1. A case of 5_1 is recorded with its 5_1 bytecode, but what it
gave comes from the same file compiled for 5_0 (with the macros of 5_0). A file that uses what only 5.1 has writes the same in
the words of 5.0 behind `#if __SHADER_TARGET_MINOR >= 1 ... #else`. Ready `.dxbc` files of 5_1 are refused.

A shader file starts with comment lines, then `#include "world.hlsl"`, then `main`:

    // stage cs                (cs ps vs gs hs ds)
    // models 4_0 4_1 5_0 5_1  (which it compiles for)
    // samples 4               (pixel only, else 1)
    // inexact                 (uses rcp, div, sqrt, rsq, exp, log, sin, cos, pow or texture filtering
                                whose last bits may differ; without this line results are compared bit for bit)

The judge compiles it for every model listed with /Od, default and /O3 (D3DCompile flags SKIP_OPTIMIZATION, 0,
OPTIMIZATION_LEVEL3; the names end in Od, O1, O3), strips reflection and debug data, drops variants with equal bytecode, and runs each. It also takes ready
`.dxbc` files, named `<stage>-<name>.dxbc` or `<stage>-<name>.inexact.dxbc`, or with `.samples4` before that (else 1 sample).

A case's name has no stage in it (`cs-flow.hlsl` gives "flow 5_0 Od"): name and stage together are unique. Each case runs twice
from the same start; if the runs differ it is refused and not recorded. `JUDGE_DEBUG=1` prints what the debug layer says, and is
needed for `abort`, `printf` and `errorf`, which Windows takes only then; the answers of all other shaders stay the same.

    judge.exe [-I <folder of world.hlsl>] <out folder> <file.hlsl|file.dxbc>...    0 all well, 2 some case failed

## Files (all little endian)

`world.bin`: chunks. `records.bin`: cases, one after the other. A case:

    b"CASE"; u16 length of the name, the name in UTF-8 ("flow 5_0 Od"); u8 stage (0 ps 1 vs 2 gs 3 hs 4 ds 5 cs);
    u8 samples; u8 inexact; u8 0; u32 bytes of the container, the container; u32 count of chunks, the chunks

A chunk: `u8 kind; u8 index; u16 0; u32 bytes; the bytes`. Kinds, as ASCII:

* `b` a constant buffer, `t` a resource, `u` a storage resource, `c` the counter (4 bytes) of storage resource `index`.
* `o` a target (each the shader's signature has, 16 bytes a texel), `d` depth (a float per pixel or sample; always there).
  Without an SV_Depth, `d` is the triangle's z at the pixel's centre, with 4 samples at each sample.
* `i` what the shader took in, for pixel, vertex, geometry, hull, domain; `s` what was streamed out.
* in a case, `u` and `c` appear only where they differ from world.bin afterwards.

Textures lie tight: layer by layer, in each mip by mip, large to small, in each slice by slice, row by row;
of several samples all samples of a texel stand together. Targets and depth the same.

`i` index 0 to 5 of a pixel shader: registers v0 to v5 (as in struct Pixel), 16 bytes a pixel (or per sample),
read back from WARP itself by a shader that writes its inputs to uint targets. The world.bin has them, for 1 sample as index 0-5, for
4 samples as index 16-21 (then once per sample, from a shader that runs per sample; index 22: 16 bytes a pixel with v4,
centroid, as a shader that runs per pixel sees it - all samples are covered, so it is the centre).
`i` index 0 and 1 of a vertex shader (world.bin index 32, 33): the vertex buffer's p and n, 32 of each.
Of the `i` with 4 samples only index 21 (v5, `sample`) differs from sample to sample: position, a, b and centroid stay at the
centre even when the shader runs per sample. So `v0.z` is not the depth of the sample.

### What is streamed out, `s`

A record is a list of output registers **in the order of the signature in the bytecode** (which is by register, not as the HLSL
declares them), tight, of each only the components in its mask, 4 bytes each.

* **vs**: `s` 0, 64 records, first the 32 of instance 0.
* **gs**: `s` with the stream's number as index, for each stream that has outputs, even if it stays empty (0 bytes). Strips
  come as lists: 2 records a line, 3 a triangle. Triangle k of a strip (from 0) is k, k+1, k+2 if k is even, k, k+2, k+1 if it is odd.
  Input primitives one after the other, in each its instances.
* **ds**: `s` 0, a record for each corner of each line or triangle the tessellator made, in its order. Beside it, one entry for each record:
  `i` 0 SV_DomainLocation (3 floats; z = 0 for quad and isoline), `i` 1 SV_PrimitiveID (u32); and what the shader took in:
  `i` 2 the control points (patch by patch, point by point, records by the ISGN signature), `i` 3 the patch constants with the
  factors (a record a patch by the PCSG signature).
* **hs**: `s` 0 the output control points (patch by patch, point by point, by the OSGN signature), `s` 1 the patch constants with the factors
  (a record a patch, by the PCSG signature; the factors as the shader wrote them, not clamped or rounded), `s` 2 a u32 a patch: 1 if a domain
  shader ran for it, 0 if the tessellator threw it away (an edge's factor <= 0 or NaN). **Of a patch with 0 the records in `s` 0 and `s` 1 are zeros and say
  nothing**; check only that its factors do throw it away. A hull shader without a control point phase has its input registers in `s` 0.
  And `i` 0, `i` 1 as with ds: what Windows's tessellator made of the factors, for whoever writes that part.
