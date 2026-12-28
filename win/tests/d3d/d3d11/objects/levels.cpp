// Direct3D 11: what devices of the lower feature levels take, and what not.
// waits: 114
// shader: vertex91 vs_4_0_level_9_1
// shader: pixel91 ps_4_0_level_9_1
// shader: vertex93 vs_4_0_level_9_3
// shader: pixel93 ps_4_0_level_9_3
// shader: vertex40 vs_4_0
// shader: pixel40 ps_4_0
// shader: compute40 cs_4_0
// shader: geometry40 gs_4_0
// shader: vertex41 vs_4_1
// shader: pixel41 ps_4_1
// shader: compute41 cs_4_1
// shader: geometry41 gs_4_1
// shader: vertex50 vs_5_0
// shader: pixel50 ps_5_0
// shader: compute50 cs_5_0
// shader: geometry50 gs_5_0
#include "grid.h"
#include <shaders.h>

static ID3D11Device *device;
static const D3D_FEATURE_LEVEL LEVELS[] = {D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_9_3, D3D_FEATURE_LEVEL_9_2, D3D_FEATURE_LEVEL_9_1};
static const BYTE zeros[4096] = {};
static const D3D11_SUBRESOURCE_DATA FIRST[1] = {{zeros, 1024, 4096}};

static bool lacks(UINT f) { return f == 68 || f == 69 || f == 89 || (f >= 100 && f <= 114); }
static HRESULT two(D3D11_TEXTURE2D_DESC d) { return device->CreateTexture2D(&d, d.Usage == D3D11_USAGE_IMMUTABLE ? FIRST : nullptr, nullptr); }
static HRESULT buffer(D3D11_BUFFER_DESC d) { return device->CreateBuffer(&d, d.Usage == D3D11_USAGE_IMMUTABLE ? FIRST : nullptr, nullptr); }

static void textures(UINT level) {
    const auto RGBA8 = DXGI_FORMAT_R8G8B8A8_UNORM;
    const UINT CUBE = D3D11_RESOURCE_MISC_TEXTURECUBE;
    {
        Line line("%x sizes, 1D, 2D, 3D, cube: ", level);
        for (UINT n : {256u, 257u, 512u, 513u, 2048u, 2049u, 4096u, 4097u, 8192u, 8193u, 16384u}) {
            const D3D11_TEXTURE1D_DESC a = {n, 1, 1, RGBA8, D3D11_USAGE_DEFAULT, 8};
            const D3D11_TEXTURE3D_DESC c = {4, 4, n, 1, RGBA8, D3D11_USAGE_DEFAULT, 8};
            line.add(device->CreateTexture1D(&a, nullptr, nullptr)), line.add(two({n, 4, 1, 1, RGBA8, {1, 0}, D3D11_USAGE_DEFAULT, 8}));
            line.add(device->CreateTexture3D(&c, nullptr, nullptr)), line.add(two({n, n, 1, 6, RGBA8, {1, 0}, D3D11_USAGE_DEFAULT, 8, 0, CUBE})), line.add(' ');
        }
        for (UINT n : {2u, 6u, 512u, 513u, 2048u}) {
            const D3D11_TEXTURE1D_DESC a = {4, 1, n, RGBA8, D3D11_USAGE_DEFAULT, 8};
            line.add(device->CreateTexture1D(&a, nullptr, nullptr)), line.add(two({4, 4, 1, n, RGBA8, {1, 0}, D3D11_USAGE_DEFAULT, 8})), line.add(' ');
        }
        line.add(two({4, 4, 1, 12, RGBA8, {1, 0}, D3D11_USAGE_DEFAULT, 8, 0, CUBE}));
        // No powers of two, with mips and without.
        for (UINT mips = 0; mips < 3; mips++) {
            const D3D11_TEXTURE3D_DESC c = {5, 7, 3, mips, RGBA8, D3D11_USAGE_DEFAULT, 8};
            line.add(device->CreateTexture3D(&c, nullptr, nullptr));
        }
        for (UINT n : {7u, 11u, 18u, 510u, 512u, 516u}) line.add(two({4, 4, 1, n, RGBA8, {1, 0}, D3D11_USAGE_DEFAULT, 8, 0, CUBE}));
        line.add(' ');
        for (UINT mips = 0; mips < 3; mips++) line.add(two({5, 7, mips, 1, RGBA8, {1, 0}, D3D11_USAGE_DEFAULT, 8}));
    }
    for (UINT f = 0; f < 116; f++) {
        if (lacks(f)) continue;
        const auto format = (DXGI_FORMAT)f;
        // Three channels of 32 bits, and RGB9E5, are no targets of ours.
        const bool target = !(f >= 5 && f <= 8) && f != 67;
        Line line("%x format %3u: ", level, f);
        for (UINT bind : {0u, 8u, 0x40u, 0x48u}) line.add(two({16, 16, 1, 1, format, {1, 0}, D3D11_USAGE_DEFAULT, bind}));
        if (target) for (UINT bind : {0x20u, 0x28u, 0x80u, 0xa8u}) line.add(two({16, 16, 1, 1, format, {1, 0}, D3D11_USAGE_DEFAULT, bind}));
        line.add(' ');
        if (target) line.add(two({16, 16, 0, 1, format, {1, 0}, D3D11_USAGE_DEFAULT, 0x28, 0, 1}));
        line.add(two({16, 16, 1, 1, format, {1, 0}, D3D11_USAGE_STAGING, 0, 0x20000}));
        line.add(two({16, 16, 1, 1, format, {1, 0}, D3D11_USAGE_DYNAMIC, 8, 0x10000}));
        line.add(two({16, 16, 1, 6, format, {1, 0}, D3D11_USAGE_DEFAULT, 8, 0, CUBE}));
        const D3D11_TEXTURE1D_DESC a = {16, 1, 1, format, D3D11_USAGE_DEFAULT, 8};
        const D3D11_TEXTURE3D_DESC c = {16, 16, 4, 1, format, D3D11_USAGE_DEFAULT, 8};
        line.add(device->CreateTexture1D(&a, nullptr, nullptr)), line.add(device->CreateTexture3D(&c, nullptr, nullptr)), line.add(' ');
        if (target) for (UINT bind : {0x20u, 0x28u, 0x40u, 0x48u}) line.add(two({16, 16, 1, 1, format, {4, 0}, D3D11_USAGE_DEFAULT, bind}));
        // An index or a vertex, and a view of a buffer.
        const D3D11_INPUT_ELEMENT_DESC e = {"POSITION", 0, format, 0, 0, D3D11_INPUT_PER_VERTEX_DATA, 0};
        if (f != 85 && f != 86 && f != 115) line.add(' '), line.add(device->CreateInputLayout(&e, 1, vertex91, sizeof vertex91, nullptr));
    }
    {
        Line line("%x processor access, misc: ", level);
        for (UINT cpu : {0x10000u, 0x20000u, 0x30000u}) for (UINT bind : {0u, 8u, 0x28u}) line.add(two({16, 16, 1, 1, RGBA8, {1, 0}, D3D11_USAGE_DEFAULT, bind, cpu}));
        for (UINT bit = 0; bit < 20; bit++) if (bit != 18) line.add(two({16, 16, 1, 1, DXGI_FORMAT_B8G8R8A8_UNORM, {1, 0}, D3D11_USAGE_DEFAULT, 0x28, 0, 1u << bit}));
    }
}

static void buffers(UINT level) {
    for (UINT usage = 0; usage < 4; usage++) {
        const UINT cpu = usage == 2 ? 0x10000 : usage == 3 ? 0x20000 : 0;
        Line line("%x buffers of usage %u, each bind, each misc for views: ", level, usage);
        for (UINT bind = 0; bind < 256; bind++) line.add(buffer({256, (D3D11_USAGE)usage, bind, cpu}));
        line.add(' ');
        for (UINT bind : {0u, 8u, 0x80u, 0x88u}) for (UINT bit = 0; bit < 20; bit++) if (bit != 18) line.add(buffer({256, (D3D11_USAGE)usage, bind, cpu, 1u << bit, 16}));
    }
    Line line("%x constants of 64 KiB, more; access to default ones; indices: ", level);
    line.add(buffer({65536, D3D11_USAGE_DEFAULT, 4})), line.add(buffer({65552, D3D11_USAGE_DEFAULT, 4}));
    for (UINT bind : {0u, 1u, 8u, 0x80u}) line.add(buffer({256, D3D11_USAGE_DEFAULT, bind, 0x20000}));
}

#define TAKES(kind, code) line.add(device->Create##kind##Shader(code, sizeof code, nullptr, nullptr));

static void shaders(UINT level) {
    Line line("%x shaders 9_1, 9_3, 4_0, 4_1, 5_0; vertex, pixel, geometry, compute: ", level);
    TAKES(Vertex, vertex91) TAKES(Vertex, vertex93) TAKES(Vertex, vertex40) TAKES(Vertex, vertex41) TAKES(Vertex, vertex50) line.add(' ');
    TAKES(Pixel, pixel91) TAKES(Pixel, pixel93) TAKES(Pixel, pixel40) TAKES(Pixel, pixel41) TAKES(Pixel, pixel50) line.add(' ');
    TAKES(Geometry, geometry40) TAKES(Geometry, geometry41) TAKES(Geometry, geometry50) line.add(' ');
    TAKES(Compute, compute40) TAKES(Compute, compute41) TAKES(Compute, compute50) line.add(' ');
    const D3D11_SO_DECLARATION_ENTRY e = {0, "SV_Position", 0, 0, 4, 0};
    const UINT stride = 16;
    line.add(device->CreateGeometryShaderWithStreamOutput(geometry40, sizeof geometry40, &e, 1, &stride, 1, 0, nullptr, nullptr));
    line.add(device->CreateGeometryShaderWithStreamOutput(geometry40, sizeof geometry40, &e, 1, &stride, 1, D3D11_SO_NO_RASTERIZED_STREAM, nullptr, nullptr));
    ID3D11ClassLinkage *linkage = nullptr;
    ID3D11DeviceContext *deferred = nullptr;
    line.add(' '), line.add(device->CreateClassLinkage(&linkage)), line.add(device->CreateDeferredContext(0, &deferred));
    grid::drop(linkage), grid::drop(deferred);
    // Which WARP does not live through below 10_0.
    if (level < D3D_FEATURE_LEVEL_10_0) return;
    line.add(' ');
    // Two places in one buffer, one in each of two, and more in the first of two.
    const D3D11_SO_DECLARATION_ENTRY same[] = {{0, "SV_Position", 0, 0, 4, 0}, {0, "MORE", 0, 0, 4, 0}}, apart[] = {{0, "SV_Position", 0, 0, 4, 0}, {0, "MORE", 0, 0, 4, 1}}, two[] = {{0, "SV_Position", 0, 0, 2, 0}, {0, "SV_Position", 0, 2, 2, 1}}, more[] = {{0, "SV_Position", 0, 0, 1, 0}, {0, "SV_Position", 0, 1, 1, 0}, {0, "SV_Position", 0, 2, 2, 1}};
    const UINT strides[] = {32, 16};
    line.add(device->CreateGeometryShaderWithStreamOutput(geometry40, sizeof geometry40, apart, 2, strides, 2, 0, nullptr, nullptr));
    line.add(device->CreateGeometryShaderWithStreamOutput(geometry40, sizeof geometry40, same, 2, strides, 1, 0, nullptr, nullptr));
    line.add(device->CreateGeometryShaderWithStreamOutput(geometry40, sizeof geometry40, two, 2, strides, 2, 0, nullptr, nullptr));
    line.add(device->CreateGeometryShaderWithStreamOutput(geometry40, sizeof geometry40, more, 3, strides, 2, 0, nullptr, nullptr));
    line.add(device->CreateGeometryShaderWithStreamOutput(vertex40, sizeof vertex40, &e, 1, &stride, 1, 0, nullptr, nullptr));
}

static void states(UINT level) {
    const auto DEFAULT = CD3D11_DEFAULT();
    ID3D11Device1 *first = nullptr;
    need("ID3D11Device1", device->QueryInterface(&first));
    {
        Line line("%x blending: ", level);
        CD3D11_BLEND_DESC1 plain(DEFAULT);
        auto take = [&](auto change) { auto d = plain; change(d); line.add(first->CreateBlendState1(&d, nullptr)); };
        take([](auto &) {});
        take([](auto &d) { d.AlphaToCoverageEnable = TRUE; });
        take([](auto &d) { d.IndependentBlendEnable = TRUE; });
        take([](auto &d) { d.IndependentBlendEnable = TRUE, d.RenderTarget[1].BlendEnable = TRUE; });
        take([](auto &d) { d.IndependentBlendEnable = TRUE, d.RenderTarget[1].RenderTargetWriteMask = 1; });
        take([](auto &d) { d.IndependentBlendEnable = TRUE, d.RenderTarget[1].BlendEnable = TRUE, d.RenderTarget[1].SrcBlend = D3D11_BLEND_SRC_ALPHA; });
        take([](auto &d) { d.RenderTarget[0].LogicOpEnable = TRUE; });
        // (WARP does not live through 12 and 13, which are no factors.)
        for (UINT f = 1; f < 20; f++) if (f != 12 && f != 13) take([&](auto &d) { d.RenderTarget[0].BlendEnable = TRUE, d.RenderTarget[0].SrcBlend = (D3D11_BLEND)f; });
        for (UINT f = 1; f < 20; f++) if (f != 12 && f != 13) take([&](auto &d) { d.RenderTarget[0].BlendEnable = TRUE, d.RenderTarget[0].DestBlend = (D3D11_BLEND)f; });
        for (UINT f = 1; f < 20; f++) if (f != 12 && f != 13) take([&](auto &d) { d.RenderTarget[0].BlendEnable = TRUE, d.RenderTarget[0].SrcBlendAlpha = (D3D11_BLEND)f; });
        for (UINT o = 1; o < 6; o++) take([&](auto &d) { d.RenderTarget[0].BlendEnable = TRUE, d.RenderTarget[0].BlendOp = (D3D11_BLEND_OP)o; });
    }
    {
        Line line("%x samplers: ", level);
        CD3D11_SAMPLER_DESC plain(DEFAULT);
        auto take = [&](auto change) { auto d = plain; change(d); line.add(device->CreateSamplerState(&d, nullptr)); };
        for (UINT f : {0u, 1u, 4u, 5u, 0x10u, 0x11u, 0x14u, 0x15u, 0x55u, 0x80u, 0x94u, 0x95u, 0xd5u}) take([&](auto &d) { d.Filter = (D3D11_FILTER)f, d.MaxAnisotropy = 2; });
        line.add(' ');
        for (UINT n : {0u, 1u, 2u, 3u, 4u, 8u, 16u}) take([&](auto &d) { d.Filter = D3D11_FILTER_ANISOTROPIC, d.MaxAnisotropy = n; });
        line.add(' ');
        for (UINT n = 1; n < 6; n++) take([&](auto &d) { d.AddressU = (D3D11_TEXTURE_ADDRESS_MODE)n; }), take([&](auto &d) { d.AddressW = (D3D11_TEXTURE_ADDRESS_MODE)n; });
        for (float colour : {0.0f, 0.5f, 1.0f, 2.0f}) take([&](auto &d) { d.AddressU = D3D11_TEXTURE_ADDRESS_BORDER, d.BorderColor[0] = colour; });
        line.add(' ');
        for (UINT n = 1; n < 9; n++) take([&](auto &d) { d.Filter = D3D11_FILTER_COMPARISON_MIN_MAG_LINEAR_MIP_POINT, d.ComparisonFunc = (D3D11_COMPARISON_FUNC)n; });
        for (float lod : {0.0f, 1.0f, 1.5f, -1.0f}) take([&](auto &d) { d.MinLOD = lod; }), take([&](auto &d) { d.MaxLOD = lod; }), take([&](auto &d) { d.MipLODBias = lod; });
    }
    {
        Line line("%x rasterizers, depths: ", level);
        CD3D11_RASTERIZER_DESC1 plain(DEFAULT);
        auto take = [&](auto change) { auto d = plain; change(d); line.add(first->CreateRasterizerState1(&d, nullptr)); };
        take([](auto &) {});
        take([](auto &d) { d.DepthClipEnable = FALSE; });
        take([](auto &d) { d.DepthBiasClamp = 1; });
        take([](auto &d) { d.DepthBias = 1, d.SlopeScaledDepthBias = 1; });
        take([](auto &d) { d.FillMode = D3D11_FILL_WIREFRAME; });
        take([](auto &d) { d.MultisampleEnable = TRUE; });
        take([](auto &d) { d.AntialiasedLineEnable = TRUE; });
        take([](auto &d) { d.ScissorEnable = TRUE; });
        // 16 samples are WARP's alone.
        for (UINT n : {1u, 2u, 3u, 4u, 5u, 8u, 9u, 17u}) take([&](auto &d) { d.ForcedSampleCount = n; });
        CD3D11_DEPTH_STENCIL_DESC deep(DEFAULT);
        auto also = [&](auto change) { auto d = deep; d.StencilEnable = TRUE; change(d); line.add(device->CreateDepthStencilState(&d, nullptr)); };
        line.add(' ');
        also([](auto &) {});
        also([](auto &d) { d.FrontFace.StencilPassOp = D3D11_STENCIL_OP_INCR; });
        also([](auto &d) { d.StencilReadMask = 1; });
        also([](auto &d) { d.DepthFunc = D3D11_COMPARISON_NOT_EQUAL; });
    }
    first->Release();
}

static void rest(UINT level) {
    {
        Line line("%x queries, predicates: ", level);
        for (UINT kind = 0; kind < 16; kind++) {
            const D3D11_QUERY_DESC d = {(D3D11_QUERY)kind, 0};
            line.add(device->CreateQuery(&d, nullptr)), line.add(device->CreatePredicate(&d, nullptr));
        }
    }
    ID3D11Texture2D *array = nullptr, *cubes = nullptr, *deep = nullptr;
    D3D11_TEXTURE2D_DESC d = {16, 16, 2, 6, DXGI_FORMAT_R8G8B8A8_UNORM, {1, 0}, D3D11_USAGE_DEFAULT, 0x28};
    say("%x six layers %08lx", level, device->CreateTexture2D(&d, nullptr, &array));
    d.MiscFlags = D3D11_RESOURCE_MISC_TEXTURECUBE;
    say("%x a cube %08lx", level, device->CreateTexture2D(&d, nullptr, &cubes));
    d = {16, 16, 1, 1, DXGI_FORMAT_D24_UNORM_S8_UINT, {1, 0}, D3D11_USAGE_DEFAULT, 0x40};
    say("%x depth %08lx", level, device->CreateTexture2D(&d, nullptr, &deep));
    {
        Line line("%x views of three mips; of raw and structured buffers: ", level);
        ID3D11Texture2D *chain = nullptr;
        d = {16, 16, 3, 1, DXGI_FORMAT_R8G8B8A8_UNORM, {1, 0}, D3D11_USAGE_DEFAULT, 0x28};
        need("CreateTexture2D", device->CreateTexture2D(&d, nullptr, &chain));
        for (UINT mip = 0; mip < 3; mip++) {
            for (UINT mips : {1u, 2u, 3u, ~0u}) {
                D3D11_SHADER_RESOURCE_VIEW_DESC v = {DXGI_FORMAT_R8G8B8A8_UNORM, D3D11_SRV_DIMENSION_TEXTURE2D};
                v.Texture2D = {mip, mips};
                line.add(device->CreateShaderResourceView(chain, &v, nullptr));
            }
            D3D11_RENDER_TARGET_VIEW_DESC v = {DXGI_FORMAT_R8G8B8A8_UNORM, D3D11_RTV_DIMENSION_TEXTURE2D};
            v.Texture2D = {mip};
            line.add(device->CreateRenderTargetView(chain, &v, nullptr)), line.add(' ');
        }
        chain->Release();
        for (UINT misc : {D3D11_RESOURCE_MISC_BUFFER_ALLOW_RAW_VIEWS, D3D11_RESOURCE_MISC_BUFFER_STRUCTURED}) {
            const bool raw = misc == D3D11_RESOURCE_MISC_BUFFER_ALLOW_RAW_VIEWS;
            for (UINT bind : {0x81u, 0x82u, 0x90u, 0xa0u, 0x88u}) {
                const D3D11_BUFFER_DESC b = {256, D3D11_USAGE_DEFAULT, bind, 0, misc, raw ? 0u : 16u};
                ID3D11Buffer *made = nullptr;
                line.add(device->CreateBuffer(&b, nullptr, &made));
                if (!made) continue;
                for (UINT flags = 0; flags < 5; flags++) {
                    D3D11_UNORDERED_ACCESS_VIEW_DESC v = {flags & 1 ? DXGI_FORMAT_R32_TYPELESS : raw ? DXGI_FORMAT_R32_UINT : DXGI_FORMAT_UNKNOWN, D3D11_UAV_DIMENSION_BUFFER};
                    v.Buffer = {0, 4, flags};
                    line.add(device->CreateUnorderedAccessView(made, &v, nullptr));
                }
                made->Release();
            }
            line.add(' ');
        }
    }
    Line line("%x views, 0 to 12 dimensions; targets; depth, flags: ", level);
    for (ID3D11Texture2D *t : {array, cubes}) {
        if (!t) continue;
        for (UINT kind = 0; kind < 13; kind++) {
            D3D11_SHADER_RESOURCE_VIEW_DESC v = {DXGI_FORMAT_R8G8B8A8_UNORM, (D3D11_SRV_DIMENSION)kind};
            v.Texture2DArray = {0, (UINT)-1, 0, kind == 10 ? 1u : 6u};
            line.add(device->CreateShaderResourceView(t, &v, nullptr));
        }
        // Fewer mips, one mip that is not the first.
        for (UINT mip : {0u, 1u}) {
            D3D11_SHADER_RESOURCE_VIEW_DESC v = {DXGI_FORMAT_R8G8B8A8_UNORM, D3D11_SRV_DIMENSION_TEXTURE2D};
            v.Texture2D = {mip, 1};
            line.add(device->CreateShaderResourceView(t, &v, nullptr));
        }
        for (UINT kind = 0; kind < 9; kind++) {
            D3D11_RENDER_TARGET_VIEW_DESC v = {DXGI_FORMAT_R8G8B8A8_UNORM, (D3D11_RTV_DIMENSION)kind};
            v.Texture2DArray = {0, 1, 1};
            line.add(device->CreateRenderTargetView(t, &v, nullptr));
        }
        line.add(device->CreateShaderResourceView(t, nullptr, nullptr)), line.add(device->CreateRenderTargetView(t, nullptr, nullptr)), line.add(' ');
    }
    if (deep)
        for (UINT flags = 0; flags < 4; flags++) {
            D3D11_DEPTH_STENCIL_VIEW_DESC v = {DXGI_FORMAT_D24_UNORM_S8_UINT, D3D11_DSV_DIMENSION_TEXTURE2D, flags};
            line.add(device->CreateDepthStencilView(deep, &v, nullptr));
        }
    grid::drop(array), grid::drop(cubes), grid::drop(deep);
}

int main() {
    for (D3D_FEATURE_LEVEL level : LEVELS) {
        need("D3D11CreateDevice", D3D11CreateDevice(nullptr, D3D_DRIVER_TYPE_WARP, nullptr, 0, &level, 1, D3D11_SDK_VERSION, &device, nullptr, nullptr));
        textures(level), buffers(level), shaders(level), states(level), rest(level);
        device->Release();
    }
}
