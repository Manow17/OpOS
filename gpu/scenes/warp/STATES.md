# Which scene covers which state

Made by `cargo xtask warp store` from what the scenes really use; a host test
says when it is out of date or a state has no scene. The reference of every
state is a picture WARP drew with Direct3D 11. "By hand" says what
`windows/warp.cpp` or its shaders do where Direct3D 11 lacks the state.

| State | Scenes | Reference |
| --- | --- | --- |
| topology: Points | points | WARP |
| topology: Lines | lines | WARP |
| topology: LineStrip | strips | WARP |
| topology: Triangles | triangle, sides, numbers, behind and 7 more | WARP |
| topology: TriangleStrip | strips, wire, instances, distances and 63 more | WARP |
| topology: TriangleFan | fan | by hand: as a list of triangles |
| indices: narrow | strips, fan, numbers, primitives and 2 more | WARP |
| indices: wide | strips, stencil-tests, copied-input | WARP |
| indices: narrow-cut | strips, primitives | WARP |
| indices: wide-cut | strips | WARP |
| indices: base | strips, numbers | WARP |
| indices: first | strips | WARP |
| elements: of-vertices | triangle, strips, fan, lines and 23 more | WARP |
| elements: of-each-instance | instances, vertex-formats, indirect | WARP |
| elements: of-some-instances | instances | WARP |
| vertex format: Rgba32Float | triangle, strips, fan, lines and 23 more | WARP |
| vertex format: Rgb32Float | vertex-formats | WARP |
| vertex format: Rgba16Float | vertex-formats | WARP |
| vertex format: Rgba16Unorm | vertex-formats | WARP |
| vertex format: Rgba16Snorm | vertex-formats | WARP |
| vertex format: Rg32Float | instances, distances, ways, vertex-formats and 2 more | WARP |
| vertex format: Rgb10a2Unorm | vertex-formats | WARP |
| vertex format: R11g11b10Float | vertex-formats | WARP |
| vertex format: Rgba8Unorm | vertex-formats | WARP |
| vertex format: Rgba8Snorm | vertex-formats | WARP |
| vertex format: Rg16Float | vertex-formats | WARP |
| vertex format: Rg16Unorm | vertex-formats | WARP |
| vertex format: Rg16Snorm | vertex-formats | WARP |
| vertex format: R32Float | points, vertex-formats | WARP |
| vertex format: Rg8Unorm | vertex-formats | WARP |
| vertex format: Rg8Snorm | vertex-formats | WARP |
| vertex format: R16Float | vertex-formats | WARP |
| vertex format: R16Unorm | vertex-formats | WARP |
| vertex format: R16Snorm | vertex-formats | WARP |
| vertex format: R8Unorm | vertex-formats | WARP |
| vertex format: R8Snorm | vertex-formats | WARP |
| vertex format: Bgra8Unorm | vertex-formats | WARP |
| vertex format: Bgrx8Unorm | vertex-formats | WARP |
| vertex format: Rgba32Uint | vertex-formats | WARP |
| vertex format: Rgb32Uint | vertex-formats | WARP |
| vertex format: Rgba16Uint | vertex-formats | WARP |
| vertex format: Rg32Uint | vertex-formats | WARP |
| vertex format: Rgb10a2Uint | vertex-formats | WARP |
| vertex format: Rgba8Uint | vertex-formats | WARP |
| vertex format: Rg16Uint | vertex-formats | WARP |
| vertex format: R32Uint | vertex-formats | WARP |
| vertex format: Rg8Uint | vertex-formats | WARP |
| vertex format: R16Uint | vertex-formats | WARP |
| vertex format: R8Uint | vertex-formats | WARP |
| vertex format: Rgba32Sint | vertex-formats | WARP |
| vertex format: Rgb32Sint | vertex-formats | WARP |
| vertex format: Rgba16Sint | vertex-formats | WARP |
| vertex format: Rg32Sint | vertex-formats | WARP |
| vertex format: Rgba8Sint | vertex-formats | WARP |
| vertex format: Rg16Sint | vertex-formats | WARP |
| vertex format: R32Sint | vertex-formats | WARP |
| vertex format: Rg8Sint | vertex-formats | WARP |
| vertex format: R16Sint | vertex-formats | WARP |
| vertex format: R8Sint | vertex-formats | WARP |
| sampled format: Rgba32Float | texture-formats, target-formats, storage-formats | WARP |
| sampled format: Rgb32Float | texture-formats, uploads | WARP |
| sampled format: Rgba16Float | targets, texture-formats, target-formats, storage-formats | WARP |
| sampled format: Rgba16Unorm | texture-formats, target-formats, storage-formats | WARP |
| sampled format: Rgba16Snorm | texture-formats, target-formats, storage-formats | WARP |
| sampled format: Rg32Float | texture-formats, target-formats, storage-formats | WARP |
| sampled format: Rgb10a2Unorm | texture-formats, target-formats, storage-formats | WARP |
| sampled format: R11g11b10Float | texture-formats, target-formats, storage-formats | WARP |
| sampled format: Rgba8Unorm | ways, layers, height, depth-formats and 27 more | WARP |
| sampled format: Rgba8Snorm | texture-formats, target-formats, storage-formats, clears and 1 more | WARP |
| sampled format: Rg16Float | texture-formats, target-formats, storage-formats | WARP |
| sampled format: Rg16Unorm | texture-formats, target-formats, storage-formats | WARP |
| sampled format: Rg16Snorm | texture-formats, target-formats, storage-formats | WARP |
| sampled format: R32Float | depth-formats, compared, gathers, depth-read and 3 more | WARP |
| sampled format: Rg8Unorm | targets, texture-formats, target-formats, storage-formats | WARP |
| sampled format: Rg8Snorm | texture-formats, target-formats, storage-formats | WARP |
| sampled format: R16Float | targets, texture-formats, target-formats, storage-formats | WARP |
| sampled format: R16Unorm | depth-formats, compared, texture-formats, target-formats and 1 more | WARP |
| sampled format: R16Snorm | texture-formats, target-formats, storage-formats | WARP |
| sampled format: R8Unorm | texture-formats, target-formats, storage-formats | WARP |
| sampled format: R8Snorm | texture-formats, target-formats, storage-formats | WARP |
| sampled format: Bgra8Unorm | targets, texture-formats, target-formats, storage-formats | WARP |
| sampled format: Bgrx8Unorm | texture-formats, target-formats, storage-formats | WARP |
| sampled format: Rgba32Uint | texture-formats, target-formats, storage-formats | WARP |
| sampled format: Rgb32Uint | texture-formats | WARP |
| sampled format: Rgba16Uint | texture-formats, target-formats, storage-formats, clears | WARP |
| sampled format: Rg32Uint | texture-formats, target-formats, storage-formats | WARP |
| sampled format: Rgb10a2Uint | texture-formats, target-formats, storage-formats, clears | WARP |
| sampled format: Rgba8Uint | logic, swizzles, texture-formats, target-formats and 2 more | WARP |
| sampled format: Rg16Uint | texture-formats, target-formats, storage-formats | WARP |
| sampled format: R32Uint | targets, texture-formats, target-formats, storage-formats | WARP |
| sampled format: Rg8Uint | texture-formats, target-formats, storage-formats | WARP |
| sampled format: R16Uint | texture-formats, target-formats, storage-formats | WARP |
| sampled format: R8Uint | texture-formats, target-formats, storage-formats | WARP |
| sampled format: Rgba32Sint | texture-formats, target-formats, storage-formats | WARP |
| sampled format: Rgb32Sint | texture-formats | WARP |
| sampled format: Rgba16Sint | targets, texture-formats, target-formats, storage-formats | WARP |
| sampled format: Rg32Sint | texture-formats, target-formats, storage-formats | WARP |
| sampled format: Rgba8Sint | texture-formats, target-formats, storage-formats, clears | WARP |
| sampled format: Rg16Sint | texture-formats, target-formats, storage-formats | WARP |
| sampled format: R32Sint | texture-formats, target-formats, storage-formats | WARP |
| sampled format: Rg8Sint | texture-formats, target-formats, storage-formats | WARP |
| sampled format: R16Sint | texture-formats, target-formats, storage-formats | WARP |
| sampled format: R8Sint | texture-formats, target-formats, storage-formats | WARP |
| sampled format: A8Unorm | texture-formats, target-formats, storage-formats | WARP |
| sampled format: B5g6r5Unorm | texture-formats, target-formats, storage-formats | WARP |
| sampled format: B5g5r5a1Unorm | texture-formats, target-formats, storage-formats | WARP |
| sampled format: Bgra4Unorm | texture-formats, target-formats, storage-formats | WARP |
| sampled format: Rgba8Srgb | texture-formats, target-formats | WARP |
| sampled format: Bgra8Srgb | texture-formats, target-formats, clears | WARP |
| sampled format: Bgrx8Srgb | texture-formats, target-formats | WARP |
| sampled format: Rgb9e5 | texture-formats | WARP |
| sampled format: Bc1Unorm | blocks | WARP |
| sampled format: Bc1Srgb | blocks, copies | WARP |
| sampled format: Bc2Unorm | blocks | WARP |
| sampled format: Bc2Srgb | blocks | WARP |
| sampled format: Bc3Unorm | blocks | WARP |
| sampled format: Bc3Srgb | blocks | WARP |
| sampled format: Bc4Unorm | blocks, uploads | WARP |
| sampled format: Bc4Snorm | blocks | WARP |
| sampled format: Bc5Unorm | blocks | WARP |
| sampled format: Bc5Snorm | blocks | WARP |
| sampled format: Bc6hUf16 | blocks | WARP |
| sampled format: Bc6hSf16 | blocks | WARP |
| sampled format: Bc7Unorm | blocks | WARP |
| sampled format: Bc7Srgb | blocks | WARP |
| sampled format: R32FloatX8 | depth-formats | WARP |
| sampled format: X32G8Uint | depth-formats, stencil-tests, uploads | WARP |
| sampled format: R24UnormX8 | depth-formats, compared, copies | WARP |
| sampled format: X24G8Uint | depth-formats, stencil-ops, copies | WARP |
| target format: Rgba32Float | vertex-formats, texture-formats, target-formats, storage-formats and 3 more | WARP |
| target format: Rgba16Float | targets, target-formats | WARP |
| target format: Rgba16Unorm | target-formats | WARP |
| target format: Rgba16Snorm | target-formats | WARP |
| target format: Rg32Float | target-formats | WARP |
| target format: Rgb10a2Unorm | target-formats | WARP |
| target format: R11g11b10Float | target-formats | WARP |
| target format: Rgba8Unorm | triangle, strips, fan, lines and 62 more | WARP |
| target format: Rgba8Snorm | target-formats | WARP |
| target format: Rg16Float | target-formats | WARP |
| target format: Rg16Unorm | target-formats | WARP |
| target format: Rg16Snorm | target-formats | WARP |
| target format: R32Float | target-formats | WARP |
| target format: Rg8Unorm | targets, target-formats | WARP |
| target format: Rg8Snorm | target-formats | WARP |
| target format: R16Float | targets, target-formats | WARP |
| target format: R16Unorm | target-formats | WARP |
| target format: R16Snorm | target-formats | WARP |
| target format: R8Unorm | target-formats | WARP |
| target format: R8Snorm | target-formats | WARP |
| target format: Bgra8Unorm | targets, target-formats | WARP |
| target format: Bgrx8Unorm | target-formats | WARP |
| target format: Rgba32Uint | target-formats, whole, wide | WARP |
| target format: Rgba16Uint | target-formats | WARP |
| target format: Rg32Uint | target-formats | WARP |
| target format: Rgb10a2Uint | target-formats | WARP |
| target format: Rgba8Uint | logic, target-formats | WARP |
| target format: Rg16Uint | target-formats | WARP |
| target format: R32Uint | targets, target-formats | WARP |
| target format: Rg8Uint | target-formats | WARP |
| target format: R16Uint | target-formats | WARP |
| target format: R8Uint | target-formats | WARP |
| target format: Rgba32Sint | target-formats | WARP |
| target format: Rgba16Sint | targets, target-formats | WARP |
| target format: Rg32Sint | target-formats | WARP |
| target format: Rgba8Sint | target-formats | WARP |
| target format: Rg16Sint | target-formats | WARP |
| target format: R32Sint | target-formats | WARP |
| target format: Rg8Sint | target-formats | WARP |
| target format: R16Sint | target-formats | WARP |
| target format: R8Sint | target-formats | WARP |
| target format: A8Unorm | target-formats | WARP |
| target format: B5g6r5Unorm | target-formats | WARP |
| target format: B5g5r5a1Unorm | target-formats | WARP |
| target format: Bgra4Unorm | target-formats | WARP |
| target format: Rgba8Srgb | target-formats | WARP |
| target format: Bgra8Srgb | target-formats | WARP |
| target format: Bgrx8Srgb | target-formats | WARP |
| storage format: Rgba32Float | storage-formats | WARP |
| storage format: Rgba16Float | storage-formats | WARP |
| storage format: Rgba16Unorm | storage-formats | WARP |
| storage format: Rgba16Snorm | storage-formats | WARP |
| storage format: Rg32Float | storage-formats | WARP |
| storage format: Rgb10a2Unorm | storage-formats | WARP |
| storage format: R11g11b10Float | storage-formats | WARP |
| storage format: Rgba8Unorm | storage-formats, groups, storage, written-by-pixels and 1 more | WARP |
| storage format: Rgba8Snorm | storage-formats | WARP |
| storage format: Rg16Float | storage-formats | WARP |
| storage format: Rg16Unorm | storage-formats | WARP |
| storage format: Rg16Snorm | storage-formats | WARP |
| storage format: R32Float | storage-formats | WARP |
| storage format: Rg8Unorm | storage-formats | WARP |
| storage format: Rg8Snorm | storage-formats | WARP |
| storage format: R16Float | storage-formats | WARP |
| storage format: R16Unorm | storage-formats | WARP |
| storage format: R16Snorm | storage-formats | WARP |
| storage format: R8Unorm | storage-formats | WARP |
| storage format: R8Snorm | storage-formats | WARP |
| storage format: Bgra8Unorm | storage-formats | WARP |
| storage format: Bgrx8Unorm | storage-formats | by hand: written as floats, then drawn |
| storage format: Rgba32Uint | storage-formats | WARP |
| storage format: Rgba16Uint | storage-formats | WARP |
| storage format: Rg32Uint | storage-formats | WARP |
| storage format: Rgb10a2Uint | storage-formats | WARP |
| storage format: Rgba8Uint | storage-formats | WARP |
| storage format: Rg16Uint | storage-formats | WARP |
| storage format: R32Uint | storage-formats, atomics | WARP |
| storage format: Rg8Uint | storage-formats | WARP |
| storage format: R16Uint | storage-formats | WARP |
| storage format: R8Uint | storage-formats | WARP |
| storage format: Rgba32Sint | storage-formats | WARP |
| storage format: Rgba16Sint | storage-formats | WARP |
| storage format: Rg32Sint | storage-formats | WARP |
| storage format: Rgba8Sint | storage-formats | WARP |
| storage format: Rg16Sint | storage-formats | WARP |
| storage format: R32Sint | storage-formats | WARP |
| storage format: Rg8Sint | storage-formats | WARP |
| storage format: R16Sint | storage-formats | WARP |
| storage format: R8Sint | storage-formats | WARP |
| storage format: A8Unorm | storage-formats | WARP |
| storage format: B5g6r5Unorm | storage-formats | WARP |
| storage format: B5g5r5a1Unorm | storage-formats | WARP |
| storage format: Bgra4Unorm | storage-formats | WARP |
| depth format: D16Unorm | bias, depth-formats | WARP |
| depth format: D24UnormS8 | bias, depth-formats, depth-shader, stencil-ops | WARP |
| depth format: D32Float | bias, depth-tests, depth-formats, samples and 2 more | WARP |
| depth format: D32FloatS8 | bias, depth-formats, stencil-tests | WARP |
| buffer format: Rgba32Float | buffer-formats | WARP |
| buffer format: Rgb32Float | buffer-formats | WARP, on a copy of the buffer |
| buffer format: Rgba16Float | buffer-formats | WARP |
| buffer format: Rgba16Unorm | buffer-formats | WARP |
| buffer format: Rgba16Snorm | buffer-formats | WARP |
| buffer format: Rg32Float | buffer-formats | WARP |
| buffer format: Rgb10a2Unorm | buffer-formats | WARP |
| buffer format: R11g11b10Float | buffer-formats | WARP |
| buffer format: Rgba8Unorm | sizes, buffer-formats, storage | WARP |
| buffer format: Rgba8Snorm | buffer-formats | WARP |
| buffer format: Rg16Float | buffer-formats | WARP |
| buffer format: Rg16Unorm | buffer-formats | WARP |
| buffer format: Rg16Snorm | buffer-formats | WARP |
| buffer format: R32Float | buffer-formats | WARP |
| buffer format: Rg8Unorm | buffer-formats | WARP |
| buffer format: Rg8Snorm | buffer-formats | WARP |
| buffer format: R16Float | buffer-formats | WARP |
| buffer format: R16Unorm | buffer-formats | WARP |
| buffer format: R16Snorm | buffer-formats | WARP |
| buffer format: R8Unorm | buffer-formats | WARP |
| buffer format: R8Snorm | buffer-formats | WARP |
| buffer format: Bgra8Unorm | buffer-formats | WARP |
| buffer format: Bgrx8Unorm | buffer-formats | WARP |
| buffer format: Rgba32Uint | buffer-formats | WARP |
| buffer format: Rgb32Uint | buffer-formats | WARP, on a copy of the buffer |
| buffer format: Rgba16Uint | buffer-formats | WARP |
| buffer format: Rg32Uint | buffer-formats | WARP |
| buffer format: Rgb10a2Uint | buffer-formats | WARP |
| buffer format: Rgba8Uint | buffer-formats | WARP |
| buffer format: Rg16Uint | buffer-formats | WARP |
| buffer format: R32Uint | buffer-formats | WARP |
| buffer format: Rg8Uint | buffer-formats | WARP |
| buffer format: R16Uint | buffer-formats | WARP |
| buffer format: R8Uint | buffer-formats | WARP |
| buffer format: Rgba32Sint | buffer-formats | WARP |
| buffer format: Rgb32Sint | buffer-formats | WARP, on a copy of the buffer |
| buffer format: Rgba16Sint | buffer-formats | WARP |
| buffer format: Rg32Sint | buffer-formats | WARP |
| buffer format: Rgba8Sint | buffer-formats | WARP |
| buffer format: Rg16Sint | buffer-formats | WARP |
| buffer format: R32Sint | buffer-formats | WARP |
| buffer format: Rg8Sint | buffer-formats | WARP |
| buffer format: R16Sint | buffer-formats | WARP |
| buffer format: R8Sint | buffer-formats | WARP |
| raster: wire | wire | WARP |
| raster: cull-None | triangle, strips, fan, lines and 70 more | WARP |
| raster: cull-Front | sides | WARP |
| raster: cull-Back | sides, queries | WARP |
| raster: front-ccw | sides | WARP |
| raster: bias | bias | WARP |
| raster: bias-clamp | bias | WARP |
| raster: bias-slope | bias | WARP |
| raster: clip-depth | triangle, strips, fan, lines and 70 more | WARP |
| raster: no-clip-depth | behind | WARP |
| viewports: many | viewports | WARP |
| viewports: fractions | viewports | WARP |
| viewports: from-far-to-near | viewports | by hand: the vertex shader turns depth round |
| viewports: depth-range | viewports | WARP |
| scissors: many | viewports | WARP |
| depth test: Never | depth-tests | WARP |
| depth test: Less | bias, depth-tests, depth-shader, samples and 2 more | WARP |
| depth test: Equal | depth-tests | WARP |
| depth test: LessEqual | depth-tests, depth-formats | WARP |
| depth test: Greater | depth-tests, stencil-ops | WARP |
| depth test: NotEqual | depth-tests | WARP |
| depth test: GreaterEqual | depth-tests | WARP |
| depth test: Always | depth-tests, stencil-ops | WARP |
| depth: write | bias, depth-formats, depth-shader, samples and 1 more | WARP |
| depth: read-only | depth-tests, stencil-ops, depth-read, queries | WARP |
| stencil test: Never | stencil-ops, stencil-tests | WARP |
| stencil test: Less | stencil-tests | WARP |
| stencil test: Equal | stencil-tests | WARP |
| stencil test: LessEqual | stencil-tests | WARP |
| stencil test: Greater | stencil-tests | WARP |
| stencil test: NotEqual | stencil-tests | WARP |
| stencil test: GreaterEqual | stencil-tests | WARP |
| stencil test: Always | depth-formats, stencil-ops, stencil-tests | WARP |
| stencil: read-mask | stencil-tests | WARP |
| stencil: write-mask | stencil-tests | WARP |
| stencil: faces-differ | depth-formats, stencil-tests | WARP |
| stencil fails: Keep | depth-formats, stencil-ops, stencil-tests | WARP |
| stencil fails: Zero | stencil-ops | WARP |
| stencil fails: Replace | stencil-ops | WARP |
| stencil fails: IncClamp | stencil-ops | WARP |
| stencil fails: DecClamp | stencil-ops | WARP |
| stencil fails: Invert | stencil-ops | WARP |
| stencil fails: IncWrap | stencil-ops | WARP |
| stencil fails: DecWrap | stencil-ops | WARP |
| stencil: depth fails: Keep | depth-formats, stencil-ops, stencil-tests | WARP |
| stencil: depth fails: Zero | stencil-ops | WARP |
| stencil: depth fails: Replace | stencil-ops | WARP |
| stencil: depth fails: IncClamp | stencil-ops | WARP |
| stencil: depth fails: DecClamp | stencil-ops | WARP |
| stencil: depth fails: Invert | stencil-ops | WARP |
| stencil: depth fails: IncWrap | stencil-ops | WARP |
| stencil: depth fails: DecWrap | stencil-ops | WARP |
| stencil passes: Keep | stencil-ops, stencil-tests | WARP |
| stencil passes: Zero | stencil-ops | WARP |
| stencil passes: Replace | depth-formats, stencil-ops, stencil-tests | WARP |
| stencil passes: IncClamp | depth-formats, stencil-ops | WARP |
| stencil passes: DecClamp | stencil-ops | WARP |
| stencil passes: Invert | stencil-ops, stencil-tests | WARP |
| stencil passes: IncWrap | stencil-ops | WARP |
| stencil passes: DecWrap | stencil-ops | WARP |
| blend new colour: Zero | blend-factors | WARP |
| blend new colour: One | blend-factors, blend-ops | WARP |
| blend new colour: SrcAlpha | blend-factors, target-formats | WARP |
| blend new colour: InvSrcAlpha | blend-factors | WARP |
| blend new colour: DstAlpha | blend-factors | WARP |
| blend new colour: InvDstAlpha | blend-factors | WARP |
| blend new colour: SrcAlphaSat | blend-factors | WARP |
| blend new colour: Constant | blend-factors, targets | WARP |
| blend new colour: InvConstant | blend-factors | WARP |
| blend new colour: Src1Alpha | blend-factors | WARP |
| blend new colour: InvSrc1Alpha | blend-factors | WARP |
| blend new colour: Src | blend-factors | WARP |
| blend new colour: InvSrc | blend-factors | WARP |
| blend new colour: Dst | blend-factors | WARP |
| blend new colour: InvDst | blend-factors | WARP |
| blend new colour: Src1 | blend-factors | WARP |
| blend new colour: InvSrc1 | blend-factors | WARP |
| blend old colour: Zero | blend-factors | WARP |
| blend old colour: One | blend-factors, blend-ops | WARP |
| blend old colour: SrcAlpha | blend-factors | WARP |
| blend old colour: InvSrcAlpha | blend-factors, target-formats | WARP |
| blend old colour: DstAlpha | blend-factors | WARP |
| blend old colour: InvDstAlpha | blend-factors | WARP |
| blend old colour: SrcAlphaSat | blend-factors | WARP |
| blend old colour: Constant | blend-factors | WARP |
| blend old colour: InvConstant | blend-factors, targets | WARP |
| blend old colour: Src1Alpha | blend-factors | WARP |
| blend old colour: InvSrc1Alpha | blend-factors | WARP |
| blend old colour: Src | blend-factors | WARP |
| blend old colour: InvSrc | blend-factors | WARP |
| blend old colour: Dst | blend-factors | WARP |
| blend old colour: InvDst | blend-factors | WARP |
| blend old colour: Src1 | blend-factors | WARP |
| blend old colour: InvSrc1 | blend-factors | WARP |
| blend new alpha: Zero | blend-factors | WARP |
| blend new alpha: One | blend-factors, blend-ops, targets, target-formats | WARP |
| blend new alpha: SrcAlpha | blend-factors | WARP |
| blend new alpha: InvSrcAlpha | blend-factors | WARP |
| blend new alpha: DstAlpha | blend-factors | WARP |
| blend new alpha: InvDstAlpha | blend-factors | WARP |
| blend new alpha: SrcAlphaSat | blend-factors | WARP |
| blend new alpha: Constant | blend-factors | WARP |
| blend new alpha: InvConstant | blend-factors | WARP |
| blend new alpha: Src1Alpha | blend-factors | WARP |
| blend new alpha: InvSrc1Alpha | blend-factors | WARP |
| blend old alpha: Zero | blend-factors, targets | WARP |
| blend old alpha: One | blend-factors, blend-ops | WARP |
| blend old alpha: SrcAlpha | blend-factors | WARP |
| blend old alpha: InvSrcAlpha | blend-factors, target-formats | WARP |
| blend old alpha: DstAlpha | blend-factors | WARP |
| blend old alpha: InvDstAlpha | blend-factors | WARP |
| blend old alpha: SrcAlphaSat | blend-factors | WARP |
| blend old alpha: Constant | blend-factors | WARP |
| blend old alpha: InvConstant | blend-factors | WARP |
| blend old alpha: Src1Alpha | blend-factors | WARP |
| blend old alpha: InvSrc1Alpha | blend-factors | WARP |
| blend colours: Add | blend-factors, blend-ops, targets, target-formats | WARP |
| blend colours: Sub | blend-ops | WARP |
| blend colours: RevSub | blend-ops | WARP |
| blend colours: Min | blend-ops | WARP |
| blend colours: Max | blend-ops | WARP |
| blend alphas: Add | blend-factors, blend-ops, targets, target-formats | WARP |
| blend alphas: Sub | blend-ops | WARP |
| blend alphas: RevSub | blend-ops | WARP |
| blend alphas: Min | blend-ops | WARP |
| blend alphas: Max | blend-ops | WARP |
| logic: 0 | logic | WARP |
| logic: 1 | logic | WARP |
| logic: 2 | logic | WARP |
| logic: 3 | logic | WARP |
| logic: 4 | logic | WARP |
| logic: 5 | logic | WARP |
| logic: 6 | logic | WARP |
| logic: 7 | logic | WARP |
| logic: 8 | logic | WARP |
| logic: 9 | logic | WARP |
| logic: 10 | logic | WARP |
| logic: 11 | logic | WARP |
| logic: 12 | logic | WARP |
| logic: 13 | logic | WARP |
| logic: 14 | logic | WARP |
| logic: 15 | logic | WARP |
| write mask: 0 | masks | WARP |
| write mask: 1 | masks | WARP |
| write mask: 2 | masks | WARP |
| write mask: 3 | masks | WARP |
| write mask: 4 | masks | WARP |
| write mask: 5 | masks | WARP |
| write mask: 6 | masks | WARP |
| write mask: 7 | masks | WARP |
| write mask: 8 | masks | WARP |
| write mask: 9 | masks | WARP |
| write mask: 10 | masks, targets | WARP |
| write mask: 11 | masks | WARP |
| write mask: 12 | masks | WARP |
| write mask: 13 | masks | WARP |
| write mask: 14 | masks | WARP |
| write mask: 15 | triangle, strips, fan, lines and 70 more | WARP |
| targets: none | stencil-ops | WARP |
| targets: eight | targets | WARP |
| targets: a-hole | targets | WARP |
| targets: a-mip | clears, into-mips | WARP |
| targets: a-layer | layers, clears, into-mips | WARP |
| targets: some-layers | layers, clears, into-mips | WARP |
| targets: a-slice | layers, clears | WARP |
| samples: 1 | triangle, strips, fan, lines and 70 more | WARP |
| samples: 2 | samples, fades | WARP |
| samples: 4 | ways, samples, sampling, fades and 1 more | WARP |
| samples: 8 | samples, fades | WARP |
| samples: mask | sampling | WARP |
| samples: alpha-to-coverage | fades | by hand: the shader covers the first round(alpha * samples) samples |
| command: Pipeline | triangle, strips, fan, lines and 70 more | WARP |
| command: Heaps | triangle, strips, fan, lines and 70 more | WARP |
| command: Root | points, ways, viewports, layers and 55 more | WARP |
| command: Vertices | triangle, strips, fan, lines and 23 more | WARP |
| command: Indices | strips, fan, numbers, primitives and 4 more | WARP |
| command: Viewports | triangle, strips, fan, lines and 70 more | WARP |
| command: Scissors | triangle, strips, fan, lines and 70 more | WARP |
| command: BlendConstant | blend-factors, targets | WARP |
| command: StencilRef | depth-formats, stencil-ops, stencil-tests | WARP |
| command: Targets | triangle, strips, fan, lines and 70 more | WARP |
| command: ClearColor | triangle, strips, fan, lines and 70 more | WARP |
| command: ClearDepth | bias, depth-tests, depth-formats, depth-shader and 7 more | WARP |
| command: Draw | triangle, fan, lines, points and 68 more | WARP |
| command: DrawIndexed | strips, fan, numbers, primitives and 2 more | WARP |
| command: Dispatch | storage-formats, groups, atomics, counters and 4 more | WARP |
| command: Indirect | indirect, indirect-sets | by hand: the processor reads the numbers, WARP draws |
| command: FillBuffer | buffers, conditions | by hand: written by the processor |
| command: CopyBuffer | buffers, copied-input, queries, conditions | WARP |
| command: CopyTexture | copies | by hand: copied by the processor (samples by WARP) |
| command: Upload | height, filters, wraps, anisotropy and 17 more | by hand: copied by the processor (samples by WARP) |
| command: Download | atomics, uploads | by hand: copied by the processor (samples by WARP) |
| command: Resolve | ways, samples, fades, copies | WARP |
| command: Barrier | ways, layers, height, depth-formats and 40 more | WARP, which needs none |
| command: QueryBegin | queries, conditions | WARP |
| command: QueryEnd | queries, conditions | WARP |
| command: Predicate | conditions | by hand: the processor reads the numbers, WARP draws |
| command: Marker | bias, depth-tests, stencil-ops, stencil-tests and 4 more | WARP |
| draw: instances | instances, numbers, viewports, layers and 3 more | WARP |
| draw: first | numbers | WARP |
| draw: first-instance | instances, numbers | WARP |
| clear: areas | clears, conditions | WARP |
| clear: layers | layers, clears, into-mips | WARP |
| clear: depth-alone | bias, depth-tests, depth-formats, samples and 2 more | WARP |
| clear: stencil-alone | stencil-ops | WARP |
| clear: depth-areas | depth-tests, stencil-ops, stencil-tests, copies | by hand: drawn as rectangles |
| clear: a-slice | layers, clears | WARP |
| copy: between-mips | copies | by hand: copied by the processor (samples by WARP) |
| copy: between-layers | copies | by hand: copied by the processor (samples by WARP) |
| copy: a-slice | copies | by hand: copied by the processor (samples by WARP) |
| copy: of-blocks | copies | by hand: copied by the processor (samples by WARP) |
| copy: of-stencil | copies | by hand: copied by the processor (samples by WARP) |
| copy: of-samples | copies | by hand: copied by the processor (samples by WARP) |
| copy: of-lines | copies | by hand: copied by the processor (samples by WARP) |
| copy: rows-apart | uploads, conditions | by hand: copied by the processor (samples by WARP) |
| copy: slices-apart | uploads | by hand: copied by the processor (samples by WARP) |
| copy: from-within-a-buffer | uploads | by hand: copied by the processor (samples by WARP) |
| copy: upload-stencil | uploads | by hand: copied by the processor (samples by WARP) |
| copy: download-within | uploads | by hand: copied by the processor (samples by WARP) |
| barrier before: Target | ways, layers, depth-formats, logic and 8 more | WARP, which needs none |
| barrier before: DepthWrite | depth-formats, stencil-ops, stencil-tests, depth-read and 2 more | WARP, which needs none |
| barrier before: Storage | depth-shader, storage-formats, groups, atomics and 6 more | WARP, which needs none |
| barrier before: CopyTo | ways, height, samples, fades and 23 more | WARP, which needs none |
| barrier before: Sampled | storage, written-by-pixels, into-mips, copies and 3 more | WARP, which needs none |
| barrier before: CopyFrom | samples, uploads, buffers | WARP, which needs none |
| barrier after: Target | into-mips | WARP, which needs none |
| barrier after: DepthRead | depth-read | WARP, which needs none |
| barrier after: Sampled | ways, layers, height, depth-formats and 38 more | WARP, which needs none |
| barrier after: Storage | atomics, counters, storage, written-by-pixels and 1 more | WARP, which needs none |
| barrier after: CopyFrom | ways, samples, fades, atomics and 3 more | WARP, which needs none |
| barrier after: CopyTo | copies, uploads, buffers, conditions | WARP, which needs none |
| barrier after: Vertex | copied-input | WARP, which needs none |
| barrier after: Index | copied-input | WARP, which needs none |
| barrier after: Constant | copied-input | WARP, which needs none |
| barrier after: Indirect | conditions, indirect | WARP, which needs none |
| query: Samples | queries | WARP |
| query: AnySample | queries, conditions | WARP |
| query: Time | conditions | WARP |
| query: Statistics | queries | WARP |
| predicate: while-zero | conditions | by hand: the processor reads the numbers, WARP draws |
| predicate: while-not-zero | conditions | by hand: the processor reads the numbers, WARP draws |
| indirect: Draw | indirect, indirect-sets | by hand: the processor reads the numbers, WARP draws |
| indirect: DrawIndexed | indirect, indirect-sets | by hand: the processor reads the numbers, WARP draws |
| indirect: Dispatch | indirect-sets | by hand: the processor reads the numbers, WARP draws |
| indirect: Root-graphics | indirect-sets | by hand: the processor reads the numbers, WARP draws |
| indirect: Root-compute | indirect-sets | by hand: the processor reads the numbers, WARP draws |
| indirect: Vertices | indirect-sets | by hand: the processor reads the numbers, WARP draws |
| indirect: Indices | indirect-sets | by hand: the processor reads the numbers, WARP draws |
| indirect: counter | indirect | by hand: the processor reads the numbers, WARP draws |
| indirect: no-counter | indirect, indirect-sets | by hand: the processor reads the numbers, WARP draws |
| texture: D1 | volume, sizes, storage, copies | WARP |
| texture: D2 | triangle, strips, fan, lines and 70 more | WARP |
| texture: D3 | layers, wraps, volume, sizes and 4 more | WARP |
| texture: Cube | cube, arrays, sizes | WARP |
| texture: layers-of-D1 | volume, sizes, storage, copies | WARP |
| texture: layers-of-D2 | layers, arrays, sizes, storage and 3 more | WARP |
| texture: cubes | cube, sizes | WARP |
| texture: mips | filters, anisotropy, lods, cube and 7 more | WARP |
| texture: samples | ways, samples, sampling, fades and 1 more | WARP |
| view: null-D1 | nothing | WARP |
| view: null-D2 | nothing, written-by-pixels | WARP |
| view: null-D3 | nothing | WARP |
| view: null-Cube | nothing | WARP |
| view: raw | depth-shader, sizes, atomics, counters and 6 more | WARP |
| view: typed | sizes, buffer-formats | WARP |
| view: structured | pull, memory, copied-input | WARP, on a copy of the buffer |
| view: raw-written | atomics, memory, queries, indirect | WARP |
| view: typed-written | storage | WARP |
| view: structured-written | counters | WARP, on a copy of the buffer |
| view: counter | counters | WARP, on a copy of the buffer |
| view: D1 | volume, sizes, storage, copies | WARP |
| view: D2 | ways, layers, height, depth-formats and 31 more | WARP |
| view: D3 | layers, wraps, volume, sizes and 3 more | WARP |
| view: Cube | cube, sizes | WARP |
| view: D1-written | storage | WARP |
| view: D2-written | storage-formats, groups, atomics, storage and 2 more | WARP |
| view: D3-written | storage | WARP |
| view: some-mips | arrays, into-mips | WARP |
| view: some-layers | arrays, into-mips | WARP |
| view: a-cube-as-layers | arrays | WARP |
| view: stencil | depth-formats, stencil-ops, stencil-tests, copies and 1 more | WARP |
| view: a-mip-written | storage | WARP |
| view: some-slices-written | storage | WARP |
| swizzle: 0 | swizzles | by hand: the shader turns the channels round |
| swizzle: 1 | stencil-ops, swizzles | by hand: the shader turns the channels round |
| swizzle: 2 | swizzles | by hand: the shader turns the channels round |
| swizzle: 3 | swizzles | by hand: the shader turns the channels round |
| swizzle: 4 | swizzles | by hand: the shader turns the channels round |
| swizzle: 5 | stencil-ops, swizzles | by hand: the shader turns the channels round |
| min: Point | layers, height, filters, wraps and 5 more | WARP |
| min: Linear | filters, wraps, anisotropy, lods and 10 more | WARP |
| mag: Point | layers, height, filters, wraps and 5 more | WARP |
| mag: Linear | filters, wraps, anisotropy, lods and 10 more | WARP |
| mip: Point | layers, height, filters, choices and 3 more | WARP |
| mip: Linear | filters, wraps, anisotropy, lods and 10 more | WARP |
| wrap u: Repeat | filters, wraps, anisotropy, lods and 7 more | WARP |
| wrap u: Mirror | wraps, choices | WARP |
| wrap u: Clamp | layers, height, wraps, volume and 5 more | WARP |
| wrap u: Border | wraps | WARP |
| wrap u: MirrorOnce | wraps | WARP |
| wrap v: Repeat | filters, wraps, anisotropy, lods and 7 more | WARP |
| wrap v: Mirror | wraps, choices | WARP |
| wrap v: Clamp | layers, height, wraps, volume and 5 more | WARP |
| wrap v: Border | wraps | WARP |
| wrap v: MirrorOnce | wraps | WARP |
| wrap w: Repeat | filters, wraps, anisotropy, lods and 7 more | WARP |
| wrap w: Mirror | wraps, choices | WARP |
| wrap w: Clamp | layers, height, wraps, volume and 5 more | WARP |
| wrap w: Border | wraps | WARP |
| wrap w: MirrorOnce | wraps | WARP |
| sampler: anisotropy | anisotropy | WARP |
| sampler: bias | lods | WARP |
| sampler: min-lod | lods | WARP |
| sampler: max-lod | lods | WARP |
| sampler: border | wraps | WARP |
| sampler compares: Never | compared | WARP |
| sampler compares: Less | compared, gathers | WARP |
| sampler compares: Equal | compared | WARP |
| sampler compares: LessEqual | compared | WARP |
| sampler compares: Greater | compared | WARP |
| sampler compares: NotEqual | compared | WARP |
| sampler compares: GreaterEqual | compared | WARP |
| sampler compares: Always | compared | WARP |
| shader: Vertex | triangle, strips, fan, lines and 70 more | WARP |
| shader: Pixel | triangle, strips, fan, lines and 70 more | WARP |
| shader: Compute | storage-formats, groups, atomics, counters and 5 more | WARP |
| shader: early | depth-shader | WARP |
| shader: per-sample | sampling | WARP |
| shader: shared | groups, atomics | WARP |
| shader: scratch | memory | WARP |
| shader: double | wide | by hand: numbers of 64 bits in two halves |
| shader: long | wide | by hand: numbers of 64 bits in two halves |
| shader: discard | depth-shader | WARP |
| shader: none-for-pixels | stencil-ops | WARP |
| input: Flat | fan, numbers, ways, viewports and 2 more | WARP |
| input: Smooth | triangle, strips, fan, lines and 48 more | WARP |
| input: Linear | ways | WARP |
| input: Centroid | ways | WARP |
| input: LinearCentroid | ways | WARP |
| input: Sample | ways | WARP |
| input: LinearSample | ways | WARP |
| output: Position | triangle, strips, fan, lines and 70 more | WARP |
| output: ClipDistance | distances | WARP |
| output: CullDistance | distances | WARP |
| output: PointSize | points | by hand: a geometry shader makes squares |
| output: Layer | layers | WARP |
| output: ViewportIndex | viewports | WARP |
| output: depth | depth-shader, depth-read | WARP |
| output: coverage | sampling | WARP |
| output: second-colour | blend-factors, targets | WARP |
| value: VertexId | numbers, ways, viewports, layers and 55 more | WARP |
| value: InstanceId | instances, numbers, viewports, layers and 3 more | WARP |
| value: PositionX | ways, viewports, layers, position and 37 more | WARP |
| value: PositionY | ways, viewports, layers, position and 37 more | WARP |
| value: PositionZ | viewports, position | WARP |
| value: PositionW | viewports, position | WARP |
| value: FrontFace | sides | WARP |
| value: SampleIndex | sampling | WARP |
| value: Coverage | sampling | WARP |
| value: PrimitiveId | primitives | WARP |
| value: GroupX | storage-formats, groups, memory, storage and 1 more | WARP |
| value: GroupY | storage-formats, groups, memory, storage and 1 more | WARP |
| value: GroupZ | storage-formats, groups, memory, storage and 1 more | WARP |
| value: LocalX | storage-formats, groups, atomics, memory and 4 more | WARP |
| value: LocalY | storage-formats, groups, atomics, memory and 2 more | WARP |
| value: LocalZ | storage-formats, groups, memory, storage and 1 more | WARP |
| value: LaneAlive | slopes | WARP |
| operation: Neg | floats, whole, wide | WARP |
| operation: Abs | floats, whole, wide | WARP |
| operation: Not | atomics, whole, wide | WARP |
| operation: Sqrt | floats | WARP |
| operation: Rsqrt | floats | WARP |
| operation: Rcp | floats, wide | WARP |
| operation: Exp2 | floats | WARP |
| operation: Log2 | floats | WARP |
| operation: Sin | floats | WARP |
| operation: Cos | floats | WARP |
| operation: Fract | floats | WARP |
| operation: Floor | floats | WARP |
| operation: Ceil | floats | WARP |
| operation: Trunc | floats | WARP |
| operation: RoundEven | floats | WARP |
| operation: Saturate | floats | WARP |
| operation: CountBits | whole | WARP |
| operation: FirstLow | whole | WARP |
| operation: FirstHigh | whole | WARP |
| operation: FirstHighSigned | whole | WARP |
| operation: ReverseBits | whole | WARP |
| operation: Add | instances, numbers, ways, viewports and 58 more | WARP |
| operation: Sub | ways, layers, depth-tests, depth-formats and 41 more | WARP |
| operation: Mul | sides, instances, numbers, ways and 60 more | WARP |
| operation: MulLegacy | floats | WARP |
| operation: MulHigh | whole | WARP |
| operation: MulHighU | whole | WARP |
| operation: Div | floats, whole, wide | WARP |
| operation: DivU | whole | WARP |
| operation: RemU | whole | WARP |
| operation: Rem | whole | WARP |
| operation: Min | floats, whole, wide | WARP |
| operation: Max | floats, whole, wide | WARP |
| operation: MinU | whole | WARP |
| operation: MaxU | whole | WARP |
| operation: And | instances, numbers, ways, viewports and 55 more | WARP |
| operation: Or | atomics, whole, mandelbrot | WARP |
| operation: Xor | depth-shader, logic, target-formats, storage-formats and 2 more | WARP |
| operation: Shl | whole, wide | WARP |
| operation: Shr | ways, layers, depth-formats, stencil-ops and 23 more | WARP |
| operation: ShrU | instances, numbers, ways, viewports and 55 more | WARP |
| operation: Mad | floats, whole | WARP |
| operation: Fma | floats, wide | WARP |
| operation: BitsU | whole | WARP |
| operation: Bits | whole | WARP |
| operation: Select | sides, ways, lods, gathers and 7 more | WARP |
| comparison: Eq | ways, depth-shader, lods, gathers and 10 more | WARP |
| comparison: Ne | whole | WARP |
| comparison: Lt | floats, whole, wide, mandelbrot and 1 more | WARP |
| comparison: Le | whole | WARP |
| comparison: LtU | atomics, whole, flow, queries and 1 more | WARP |
| comparison: LeU | whole | WARP |
| conversion: Bits | viewports, layers, vertex-formats, whole and 1 more | WARP |
| conversion: FloatToInt | ways, layers, depth-formats, depth-shader and 35 more | WARP |
| conversion: FloatToUint | whole, wide | WARP |
| conversion: IntToFloat | instances, numbers, ways, viewports and 57 more | WARP |
| conversion: UintToFloat | depth-formats, stencil-ops, stencil-tests, logic and 13 more | WARP |
| conversion: Widen | wide | by hand: numbers of 64 bits in two halves |
| conversion: WidenU | wide | by hand: numbers of 64 bits in two halves |
| conversion: Narrow | wide | by hand: numbers of 64 bits in two halves |
| conversion: HalfToFloat | floats | WARP |
| conversion: FloatToHalf | whole | WARP |
| conversion: BoolToInt | whole, wide | WARP |
| atomic in a view: Add | atomics | WARP |
| atomic in a view: And | atomics | WARP |
| atomic in a view: Or | atomics | WARP |
| atomic in a view: Xor | atomics | WARP |
| atomic in a view: Min | atomics | WARP |
| atomic in a view: Max | atomics | WARP |
| atomic in a view: MinU | atomics | WARP |
| atomic in a view: MaxU | atomics | WARP |
| atomic in a view: Swap | atomics | WARP |
| atomic in a view: CompareSwap | atomics | WARP |
| atomic behind an address: Add | depth-shader, atomics | WARP, through a raw view |
| atomic behind an address: And | atomics | WARP, through a raw view |
| atomic behind an address: Or | atomics | WARP, through a raw view |
| atomic behind an address: Xor | atomics | WARP, through a raw view |
| atomic behind an address: Min | atomics | WARP, through a raw view |
| atomic behind an address: Max | atomics | WARP, through a raw view |
| atomic behind an address: MinU | atomics | WARP, through a raw view |
| atomic behind an address: MaxU | atomics | WARP, through a raw view |
| atomic behind an address: Swap | atomics | WARP, through a raw view |
| atomic behind an address: CompareSwap | atomics | WARP, through a raw view |
| atomic in shared memory: Add | atomics | WARP |
| atomic in shared memory: And | atomics | WARP |
| atomic in shared memory: Or | atomics | WARP |
| atomic in shared memory: Xor | atomics | WARP |
| atomic in shared memory: Min | atomics | WARP |
| atomic in shared memory: Max | atomics | WARP |
| atomic in shared memory: MinU | atomics | WARP |
| atomic in shared memory: MaxU | atomics | WARP |
| atomic in shared memory: Swap | atomics | WARP |
| atomic in shared memory: CompareSwap | atomics | WARP |
| atomic in a texture: Add | atomics | WARP |
| atomic in a texture: And | atomics | WARP |
| atomic in a texture: Or | atomics | WARP |
| atomic in a texture: Xor | atomics | WARP |
| atomic in a texture: Min | atomics | by hand: a loop of CompareSwap |
| atomic in a texture: Max | atomics | by hand: a loop of CompareSwap |
| atomic in a texture: MinU | atomics | WARP |
| atomic in a texture: MaxU | atomics | WARP |
| atomic in a texture: Swap | atomics | WARP |
| atomic in a texture: CompareSwap | atomics | WARP |
| load: View | pull, depth-shader, atomics, counters and 7 more | WARP |
| load: Root | pull, memory, copied-input | WARP, through a raw view |
| load: Shared | groups, atomics | WARP |
| load: Scratch | memory | WARP |
| store: View | atomics, counters, memory, queries and 1 more | WARP |
| store: Root | memory | WARP, through a raw view |
| store: Shared | groups, atomics | WARP |
| store: Scratch | memory | WARP |
| sample: Auto | filters, wraps, anisotropy, lods and 8 more | WARP |
| sample: Bias | lods | WARP |
| sample: Exact | layers, height, wraps, lods and 8 more | WARP |
| sample: Gradient | lods | WARP |
| sample: compared | compared | WARP |
| sample: moved | gathers | WARP |
| gather: red | gathers | WARP |
| gather: green | gathers | WARP |
| gather: blue | gathers | WARP |
| gather: alpha | gathers | WARP |
| gather: compared | gathers | WARP |
| gather: moved | gathers | WARP |
| texel: Fetch | ways, layers, depth-formats, stencil-ops and 25 more | WARP |
| texel: Write | storage-formats, groups, storage, written-by-pixels and 1 more | WARP |
| texel: Counter-up | counters | WARP |
| texel: Counter-down | counters | WARP |
| texel: Size | sizes | WARP |
| texel: LodOf | lods | WARP |
| texel: varying-view | choices | WARP |
| texel: varying-sampler | choices | WARP |
| slope: x-coarse | slopes | WARP |
| slope: y-coarse | slopes | WARP |
| slope: x-fine | slopes | WARP |
| slope: y-fine | slopes | WARP |
| shader barrier: group | groups, atomics | WARP |
| shader barrier: memory | groups, atomics, memory | WARP |
| flow: If | atomics, flow, mandelbrot, queries and 1 more | WARP |
| flow: Else | flow | WARP |
| flow: Loop | flow, mandelbrot | WARP |
| flow: Break | flow, mandelbrot | WARP |
| flow: Continue | flow | WARP |
| flow: Return | flow | WARP |
