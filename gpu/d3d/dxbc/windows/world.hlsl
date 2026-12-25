// What every test shader finds bound, whatever its stage. `judge.cpp` makes it
// on WARP, `tests/common` makes the same for OpOS's interpreter.
#if !defined(NO_WORLD)
cbuffer B0 : register(b0) { float4 f[16]; };  // small numbers, halves and quarters, of both signs
cbuffer B1 : register(b1) { int4 n[16]; };    // integers of all sizes, of both signs
cbuffer B2 : register(b2) { float4 g[4]; };   // f[k] * 2 + 1

Buffer<float4> tb : register(t0);             // R32G32B32A32_FLOAT, 64 elements
#if __SHADER_TARGET_MAJOR >= 5
struct Thing { float4 a; uint3 b; float c; };
StructuredBuffer<Thing> ts : register(t1);    // 32 bytes each, 32 elements
ByteAddressBuffer tr : register(t2);          // 1024 bytes
#endif
Texture2D<float4> t2 : register(t3);          // R8G8B8A8_UNORM, 16 x 8, 5 mips
Texture2DArray<float4> t2a : register(t4);    // R32G32B32A32_FLOAT, 8 x 8, 3 layers, 4 mips
Texture3D<float4> t3 : register(t5);          // R16G16B16A16_FLOAT, 8 x 4 x 4, 4 mips
TextureCube<float4> tc : register(t6);        // R8G8B8A8_UNORM, 8 x 8, 4 mips
#if __SHADER_TARGET_MAJOR >= 5 || __SHADER_TARGET_MINOR >= 1
TextureCubeArray<float4> tca : register(t7);  // the same, 2 cubes
#endif
Texture2D<uint4> tu : register(t8);           // R32G32B32A32_UINT, 8 x 8, 1 mip
Texture2DMS<float4, 4> tm : register(t9);     // R8G8B8A8_UNORM, 8 x 8, 4 samples
Texture1D<float> t1 : register(t10);          // R32_FLOAT, 16, 5 mips
Texture1DArray<float> t1a : register(t11);    // R32_FLOAT, 16, 3 layers, 5 mips
Texture2D<float> td : register(t12);          // R32_FLOAT, 16 x 16, 5 mips, 0 to 1, for comparisons
Texture2D<int4> ti : register(t13);           // R8G8B8A8_SINT, 8 x 8, 1 mip
Texture2DMSArray<float4, 4> tma : register(t14); // R8G8B8A8_UNORM, 8 x 8, 2 layers, 4 samples
Buffer<uint4> tbu : register(t15);            // R8G8B8A8_UINT, 32 elements

SamplerState sp : register(s0);               // point, wrap
SamplerState sl : register(s1);               // bilinear, nearest mip, clamp
SamplerState st : register(s2);               // trilinear, wrap in u, mirror in v, clamp in w
SamplerComparisonState sc : register(s3);     // bilinear, nearest mip, clamp, passes if the reference is <= the texel
SamplerComparisonState sg : register(s4);     // point, wrap, passes if the reference is > the texel
#endif

// Pixel shaders take this, all of it, in this order.
struct Pixel {
    float4 at : SV_Position;
    float4 a : A;                    // 0 to 1 across and down in xy, more in zw
    noperspective float4 b : B;      // -4 to 4
    nointerpolation uint4 n : N;
    centroid float4 c : C;
    sample float4 d : D;
};

// Vertex shaders take this, with SV_VertexID (0 to 31) and SV_InstanceID (0 to 1) after it if they like.
struct Vertex {
    float4 p : P;                    // R32G32B32A32_FLOAT, small numbers of both signs
    uint4 n : N;                     // R32G32B32A32_UINT, of all sizes
};
