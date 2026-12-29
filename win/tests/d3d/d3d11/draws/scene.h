// What the programs that draw share: one device, and objects made in a line.
// Nothing is given back: a program ends soon enough.
#pragma once
#include "../../helpers/eleven.h"
#include <d3d11_4.h>
#include <initializer_list>
#include <vector>

namespace scene {

inline ID3D11DeviceContext *context = nullptr;
inline ID3D11Device *device = nullptr;

struct Start {
    Start() { device = judge::eleven(&context); }
};

// The same numbers in every run.
struct Random {
    UINT64 state;
    UINT next(UINT below) {
        state = state * 6364136223846793005u + 1442695040888963407u;
        return (UINT)(state >> 33) % below;
    }
};

template <class T> T *also(IUnknown *object) {
    T *other = nullptr;
    need("QueryInterface", object->QueryInterface(IID_PPV_ARGS(&other)));
    return other;
}

inline ID3D11Buffer *buffer(UINT size, UINT bind, const void *data = nullptr, D3D11_USAGE usage = D3D11_USAGE_DEFAULT, UINT misc = 0, UINT stride = 0) {
    const UINT cpu = usage == D3D11_USAGE_DYNAMIC ? D3D11_CPU_ACCESS_WRITE : usage == D3D11_USAGE_STAGING ? D3D11_CPU_ACCESS_READ | D3D11_CPU_ACCESS_WRITE : 0;
    const D3D11_BUFFER_DESC desc = {size, usage, bind, cpu, misc, stride};
    const D3D11_SUBRESOURCE_DATA first = {data};
    ID3D11Buffer *made = nullptr;
    need("CreateBuffer", device->CreateBuffer(&desc, data ? &first : nullptr, &made));
    return made;
}

template <class T, size_t N> ID3D11Buffer *buffer(const T (&data)[N], UINT bind, D3D11_USAGE usage = D3D11_USAGE_DEFAULT, UINT misc = 0, UINT stride = 0) {
    return buffer(sizeof data, bind, data, usage, misc, stride);
}

struct Kind {
    DXGI_FORMAT format = DXGI_FORMAT_R8G8B8A8_UNORM;
    UINT bind = D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE;
    UINT mips = 1, layers = 1, samples = 1;
    D3D11_USAGE usage = D3D11_USAGE_DEFAULT;
    UINT misc = 0;
};

inline ID3D11Texture2D *texture(UINT width, UINT height, Kind k = {}, const D3D11_SUBRESOURCE_DATA *data = nullptr) {
    const UINT cpu = k.usage == D3D11_USAGE_DYNAMIC ? D3D11_CPU_ACCESS_WRITE : k.usage == D3D11_USAGE_STAGING ? D3D11_CPU_ACCESS_READ | D3D11_CPU_ACCESS_WRITE : 0;
    const D3D11_TEXTURE2D_DESC desc = {width, height, k.mips, k.layers, k.format, {k.samples, 0}, k.usage, k.bind, cpu, k.misc};
    ID3D11Texture2D *made = nullptr;
    need("CreateTexture2D", device->CreateTexture2D(&desc, data, &made));
    return made;
}

inline ID3D11RenderTargetView *target(ID3D11Resource *of, const D3D11_RENDER_TARGET_VIEW_DESC *desc = nullptr) {
    ID3D11RenderTargetView *made = nullptr;
    need("CreateRenderTargetView", device->CreateRenderTargetView(of, desc, &made));
    return made;
}

inline ID3D11ShaderResourceView *shown(ID3D11Resource *of, const D3D11_SHADER_RESOURCE_VIEW_DESC *desc = nullptr) {
    ID3D11ShaderResourceView *made = nullptr;
    need("CreateShaderResourceView", device->CreateShaderResourceView(of, desc, &made));
    return made;
}

inline ID3D11DepthStencilView *depth(ID3D11Resource *of, const D3D11_DEPTH_STENCIL_VIEW_DESC *desc = nullptr) {
    ID3D11DepthStencilView *made = nullptr;
    need("CreateDepthStencilView", device->CreateDepthStencilView(of, desc, &made));
    return made;
}

inline ID3D11UnorderedAccessView *storage(ID3D11Resource *of, const D3D11_UNORDERED_ACCESS_VIEW_DESC *desc = nullptr) {
    ID3D11UnorderedAccessView *made = nullptr;
    need("CreateUnorderedAccessView", device->CreateUnorderedAccessView(of, desc, &made));
    return made;
}

template <size_t N> ID3D11VertexShader *vertex(const BYTE (&code)[N]) {
    ID3D11VertexShader *made = nullptr;
    need("CreateVertexShader", device->CreateVertexShader(code, N, nullptr, &made));
    return made;
}

template <size_t N> ID3D11PixelShader *pixel(const BYTE (&code)[N]) {
    ID3D11PixelShader *made = nullptr;
    need("CreatePixelShader", device->CreatePixelShader(code, N, nullptr, &made));
    return made;
}

template <size_t N> ID3D11ComputeShader *compute(const BYTE (&code)[N]) {
    ID3D11ComputeShader *made = nullptr;
    need("CreateComputeShader", device->CreateComputeShader(code, N, nullptr, &made));
    return made;
}

template <size_t N> ID3D11InputLayout *layout(std::initializer_list<D3D11_INPUT_ELEMENT_DESC> elements, const BYTE (&code)[N]) {
    ID3D11InputLayout *made = nullptr;
    need("CreateInputLayout", device->CreateInputLayout(elements.begin(), (UINT)elements.size(), code, N, &made));
    return made;
}

inline ID3D11SamplerState *sampler(D3D11_FILTER filter, D3D11_TEXTURE_ADDRESS_MODE mode = D3D11_TEXTURE_ADDRESS_CLAMP) {
    D3D11_SAMPLER_DESC desc = CD3D11_SAMPLER_DESC(CD3D11_DEFAULT());
    desc.Filter = filter, desc.AddressU = desc.AddressV = desc.AddressW = mode;
    ID3D11SamplerState *made = nullptr;
    need("CreateSamplerState", device->CreateSamplerState(&desc, &made));
    return made;
}

inline ID3D11RasterizerState *raster(D3D11_CULL_MODE cull, bool scissor = false, D3D11_FILL_MODE fill = D3D11_FILL_SOLID, bool clip = true) {
    D3D11_RASTERIZER_DESC desc = CD3D11_RASTERIZER_DESC(CD3D11_DEFAULT());
    desc.CullMode = cull, desc.ScissorEnable = scissor, desc.FillMode = fill, desc.DepthClipEnable = clip;
    ID3D11RasterizerState *made = nullptr;
    need("CreateRasterizerState", device->CreateRasterizerState(&desc, &made));
    return made;
}

inline void viewport(float width, float height, float x = 0, float y = 0, float from = 0, float to = 1) {
    const D3D11_VIEWPORT one = {x, y, width, height, from, to};
    context->RSSetViewports(1, &one);
}

inline void clear(ID3D11RenderTargetView *view, float r, float g, float b, float a = 1) {
    const float color[] = {r, g, b, a};
    context->ClearRenderTargetView(view, color);
}

// A small picture to draw into, which is kept under a name.
struct Canvas {
    ID3D11Texture2D *texture;
    ID3D11RenderTargetView *view;
    UINT width, height;
    Canvas(UINT width = 64, UINT height = 64, DXGI_FORMAT format = DXGI_FORMAT_R8G8B8A8_UNORM, UINT samples = 1)
        : texture(scene::texture(width, height, {format, D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE, 1, 1, samples})), view(target(texture)), width(width), height(height) {}
    void begin(ID3D11DepthStencilView *depth = nullptr) {
        clear(view, 0.125f, 0.125f, 0.25f);
        context->OMSetRenderTargets(1, &view, depth);
        viewport((float)width, (float)height);
    }
    void keep(const char *name, int steps = 1) { judge::picture(name, context, texture, steps); }
};

// A buffer's words in lines of eight.
inline void words(const char *name, ID3D11Buffer *of, UINT count, ID3D11DeviceContext *with = context) {
    D3D11_BUFFER_DESC desc;
    of->GetDesc(&desc);
    ID3D11Buffer *copy = buffer(desc.ByteWidth, 0, nullptr, D3D11_USAGE_STAGING);
    with->CopyResource(copy, of);
    D3D11_MAPPED_SUBRESOURCE mapped;
    need("Map", with->Map(copy, 0, D3D11_MAP_READ, 0, &mapped));
    char text[128];
    for (UINT i = 0; i < count; i += 8) {
        int at = 0;
        for (UINT k = i; k < count && k < i + 8; k++) at += sprintf_s(text + at, sizeof text - at, " %08x", ((const UINT *)mapped.pData)[k]);
        say("%s[%u]:%s", name, i, text);
    }
    with->Unmap(copy, 0);
    copy->Release();
}

// A hash of every byte of every subresource, as a program can map them.
inline void bytes(const char *name, ID3D11Texture2D *of, UINT texel, UINT block = 1) {
    D3D11_TEXTURE2D_DESC desc;
    of->GetDesc(&desc);
    ID3D11Texture2D *copy = texture(desc.Width, desc.Height, {desc.Format, 0, desc.MipLevels, desc.ArraySize, 1, D3D11_USAGE_STAGING});
    context->CopyResource(copy, of);
    for (UINT sub = 0; sub < desc.MipLevels * desc.ArraySize; sub++) {
        const UINT mip = sub % desc.MipLevels;
        const UINT width = (max(desc.Width >> mip, 1u) + block - 1) / block, height = (max(desc.Height >> mip, 1u) + block - 1) / block;
        D3D11_MAPPED_SUBRESOURCE mapped;
        need("Map", context->Map(copy, sub, D3D11_MAP_READ, 0, &mapped));
        UINT hash = 2166136261u;
        for (UINT y = 0; y < height; y++)
            for (UINT x = 0; x < width * texel; x++) hash = (hash ^ ((const BYTE *)mapped.pData)[y * mapped.RowPitch + x]) * 16777619u;
        say("%s %u: %08x", name, sub, hash);
        context->Unmap(copy, sub);
    }
    copy->Release();
}

} // namespace scene

using namespace scene;
