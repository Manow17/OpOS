// Direct3D 11: state objects: which descriptions are taken, what they read
// back as, and that equal ones are one object.
// waits: 114
#include "grid.h"
#include <math.h>

static ID3D11Device *device;
static ID3D11Device1 *first;
static ID3D11Device3 *third;

static D3D11_BLEND_DESC1 blend() {
    D3D11_BLEND_DESC1 d = {};
    for (auto &t : d.RenderTarget) t = {FALSE, FALSE, D3D11_BLEND_ONE, D3D11_BLEND_ZERO, D3D11_BLEND_OP_ADD, D3D11_BLEND_ONE, D3D11_BLEND_ZERO, D3D11_BLEND_OP_ADD, D3D11_LOGIC_OP_NOOP, 15};
    return d;
}
static D3D11_DEPTH_STENCIL_DESC depth() {
    const D3D11_DEPTH_STENCILOP_DESC keep = {D3D11_STENCIL_OP_KEEP, D3D11_STENCIL_OP_KEEP, D3D11_STENCIL_OP_KEEP, D3D11_COMPARISON_ALWAYS};
    return {TRUE, D3D11_DEPTH_WRITE_MASK_ALL, D3D11_COMPARISON_LESS, FALSE, 0xff, 0xff, keep, keep};
}
static D3D11_RASTERIZER_DESC2 raster() { return {D3D11_FILL_SOLID, D3D11_CULL_BACK, FALSE, 0, 0, 0, TRUE, FALSE, FALSE, FALSE, 0, D3D11_CONSERVATIVE_RASTERIZATION_MODE_OFF}; }
static D3D11_SAMPLER_DESC sampler() {
    const auto clamp = D3D11_TEXTURE_ADDRESS_CLAMP;
    return {D3D11_FILTER_MIN_MAG_MIP_LINEAR, clamp, clamp, clamp, 0, 1, D3D11_COMPARISON_NEVER, {}, 0, 100};
}

static HRESULT take(const D3D11_BLEND_DESC1 &d) { return first->CreateBlendState1(&d, nullptr); }
static HRESULT take(const D3D11_DEPTH_STENCIL_DESC &d) { return device->CreateDepthStencilState(&d, nullptr); }
static HRESULT take(const D3D11_RASTERIZER_DESC2 &d) { return third->CreateRasterizerState2(&d, nullptr); }
static HRESULT take(const D3D11_SAMPLER_DESC &d) { return device->CreateSamplerState(&d, nullptr); }

// A field at a time, over the numbers 0 to 20 and two far ones.
template <class Desc, class Set> static void field(const char *name, const Desc &base, Set set) {
    Line line("%s = 0 to 20, 255, -1: ", name);
    for (UINT i = 0; i < 23; i++) {
        Desc d = base;
        set(d, i < 21 ? i : i == 21 ? 255 : ~0u);
        line.add(take(d));
    }
}
#define FIELD(base, ...) field(#__VA_ARGS__, base, [&](auto &d, UINT v) { __VA_ARGS__; })

template <class Desc> static void words(const char *what, const Desc &d) {
    Line line("%s reads back:", what);
    UINT w[sizeof d / 4];
    memcpy(w, &d, sizeof w);
    char text[16];
    for (UINT i : w) {
        sprintf_s(text, " %x", i);
        for (char *t = text; *t; t++) line.add(*t);
    }
}

static void words(const char *what, const D3D11_BLEND_DESC1 &d) {
    say("%s: coverage %d independent %d", what, d.AlphaToCoverageEnable, d.IndependentBlendEnable);
    for (auto &t : d.RenderTarget) say("  %d %d  %d %d %d  %d %d %d  %d %x", t.BlendEnable, t.LogicOpEnable, t.SrcBlend, t.DestBlend, t.BlendOp, t.SrcBlendAlpha, t.DestBlendAlpha, t.BlendOpAlpha, t.LogicOp, t.RenderTargetWriteMask);
}
static void words(const char *what, const D3D11_DEPTH_STENCIL_DESC &d) {
    auto &f = d.FrontFace, &b = d.BackFace;
    say("%s: depth %d %d %d stencil %d %x %x front %d %d %d %d back %d %d %d %d", what, d.DepthEnable, d.DepthWriteMask, d.DepthFunc, d.StencilEnable, d.StencilReadMask, d.StencilWriteMask, f.StencilFailOp, f.StencilDepthFailOp, f.StencilPassOp, f.StencilFunc, b.StencilFailOp, b.StencilDepthFailOp, b.StencilPassOp, b.StencilFunc);
}

static HRESULT make(const D3D11_BLEND_DESC1 &d, ID3D11BlendState1 **s) { return first->CreateBlendState1(&d, s); }
static HRESULT make(const D3D11_DEPTH_STENCIL_DESC &d, ID3D11DepthStencilState **s) { return device->CreateDepthStencilState(&d, s); }
static HRESULT make(const D3D11_RASTERIZER_DESC2 &d, ID3D11RasterizerState2 **s) { return third->CreateRasterizerState2(&d, s); }
static HRESULT make(const D3D11_SAMPLER_DESC &d, ID3D11SamplerState **s) { return device->CreateSamplerState(&d, s); }
static void get(ID3D11BlendState1 *s, D3D11_BLEND_DESC1 *d) { s->GetDesc1(d); }
static void get(ID3D11DepthStencilState *s, D3D11_DEPTH_STENCIL_DESC *d) { s->GetDesc(d); }
static void get(ID3D11RasterizerState2 *s, D3D11_RASTERIZER_DESC2 *d) { s->GetDesc2(d); }
static void get(ID3D11SamplerState *s, D3D11_SAMPLER_DESC *d) { s->GetDesc(d); }

// How a description reads back, and whether it is the same object as another's.
template <class State, class Desc> static void compare(const char *what, const Desc &a, const Desc &b) {
    State *one = nullptr, *two = nullptr;
    const HRESULT code = make(b, &two);
    if (FAILED(make(a, &one)) || FAILED(code)) return say("%s: %08lx", what, code), grid::drop(one), grid::drop(two);
    Desc back;
    memset(&back, 0, sizeof back);
    get(two, &back);
    say("%s: the same object %d", what, one == two);
    words(what, back);
    one->Release(), two->Release();
}
#define BLEND(...) { auto a = blend(), d = a; __VA_ARGS__; compare<ID3D11BlendState1>(#__VA_ARGS__, a, d); }
#define DEPTH(...) { auto a = depth(), d = a; __VA_ARGS__; compare<ID3D11DepthStencilState>(#__VA_ARGS__, a, d); }
#define RASTER(...) { auto a = raster(), d = a; __VA_ARGS__; compare<ID3D11RasterizerState2>(#__VA_ARGS__, a, d); }
#define SAMPLER(...) { auto a = sampler(), d = a; __VA_ARGS__; compare<ID3D11SamplerState>(#__VA_ARGS__, a, d); }

int main() {
    ID3D11DeviceContext *context = nullptr;
    device = judge::eleven(&context);
    need("ID3D11Device1", device->QueryInterface(&first));
    need("ID3D11Device3", device->QueryInterface(&third));

    // Every number of every field; blending on, blending off, logic.
    for (int on = 0; on < 2; on++) {
        auto b = blend();
        b.RenderTarget[0].BlendEnable = on;
        say("blending %d", on);
        FIELD(b, d.RenderTarget[0].SrcBlend = (D3D11_BLEND)v);
        FIELD(b, d.RenderTarget[0].DestBlend = (D3D11_BLEND)v);
        FIELD(b, d.RenderTarget[0].BlendOp = (D3D11_BLEND_OP)v);
        FIELD(b, d.RenderTarget[0].SrcBlendAlpha = (D3D11_BLEND)v);
        FIELD(b, d.RenderTarget[0].DestBlendAlpha = (D3D11_BLEND)v);
        FIELD(b, d.RenderTarget[0].BlendOpAlpha = (D3D11_BLEND_OP)v);
        FIELD(b, d.RenderTarget[0].RenderTargetWriteMask = (UINT8)v);
        FIELD(b, d.RenderTarget[0].BlendEnable = (BOOL)v);
        FIELD(b, d.RenderTarget[1].SrcBlend = (D3D11_BLEND)v);
        FIELD(b, d.RenderTarget[1].BlendEnable = TRUE; d.RenderTarget[1].SrcBlend = (D3D11_BLEND)v);
        FIELD(b, d.IndependentBlendEnable = TRUE; d.RenderTarget[7].BlendEnable = on; d.RenderTarget[7].SrcBlend = (D3D11_BLEND)v);
        FIELD(b, d.AlphaToCoverageEnable = (BOOL)v);
        FIELD(b, d.IndependentBlendEnable = (BOOL)v);
        FIELD(b, d.RenderTarget[0].LogicOp = (D3D11_LOGIC_OP)v);
        FIELD(b, d.RenderTarget[0].LogicOpEnable = TRUE; d.RenderTarget[0].LogicOp = (D3D11_LOGIC_OP)v);
        FIELD(b, d.IndependentBlendEnable = TRUE; d.RenderTarget[0].LogicOpEnable = TRUE; d.RenderTarget[0].LogicOp = (D3D11_LOGIC_OP)v);
        FIELD(b, d.RenderTarget[1].LogicOpEnable = TRUE; d.RenderTarget[1].LogicOp = (D3D11_LOGIC_OP)v);
    }
    for (int on = 0; on < 4; on++) {
        auto z = depth();
        z.DepthEnable = on & 1, z.StencilEnable = on >> 1;
        say("depth %d stencil %d", on & 1, on >> 1);
        FIELD(z, d.DepthEnable = (BOOL)v);
        FIELD(z, d.DepthWriteMask = (D3D11_DEPTH_WRITE_MASK)v);
        FIELD(z, d.DepthFunc = (D3D11_COMPARISON_FUNC)v);
        FIELD(z, d.StencilEnable = (BOOL)v);
        FIELD(z, d.FrontFace.StencilFailOp = (D3D11_STENCIL_OP)v);
        FIELD(z, d.FrontFace.StencilDepthFailOp = (D3D11_STENCIL_OP)v);
        FIELD(z, d.FrontFace.StencilPassOp = (D3D11_STENCIL_OP)v);
        FIELD(z, d.FrontFace.StencilFunc = (D3D11_COMPARISON_FUNC)v);
        FIELD(z, d.BackFace.StencilFailOp = (D3D11_STENCIL_OP)v);
        FIELD(z, d.BackFace.StencilFunc = (D3D11_COMPARISON_FUNC)v);
    }
    const auto r = raster();
    FIELD(r, d.FillMode = (D3D11_FILL_MODE)v);
    FIELD(r, d.CullMode = (D3D11_CULL_MODE)v);
    FIELD(r, d.FrontCounterClockwise = (BOOL)v);
    FIELD(r, d.DepthClipEnable = (BOOL)v);
    FIELD(r, d.MultisampleEnable = (BOOL)v);
    FIELD(r, d.AntialiasedLineEnable = (BOOL)v);
    FIELD(r, d.MultisampleEnable = TRUE; d.AntialiasedLineEnable = (BOOL)v);
    const float strange[] = {-1, 1e30f, -1e30f, NAN, INFINITY, -INFINITY};
    {
        Line line("odd numbers as bias clamp, slope; as lod bias, least lod, most lod, border: ");
        for (float f : strange) {
            auto d = r;
            d.DepthBiasClamp = f, line.add(take(d));
            d = r, d.SlopeScaledDepthBias = f, line.add(take(d));
        }
        line.add(' ');
        for (float f : {-1.0f, 1e30f, -1e30f, NAN, INFINITY, -INFINITY, -16.0f, 15.99f, 16.0f, -16.01f}) {
            auto s = sampler();
            s.MipLODBias = f, line.add(take(s));
            s = sampler(), s.MinLOD = f, line.add(take(s));
            s = sampler(), s.MaxLOD = f, line.add(take(s));
            s = sampler(), s.AddressU = D3D11_TEXTURE_ADDRESS_BORDER, s.BorderColor[1] = f, line.add(take(s));
            line.add(' ');
        }
    }
    {
        // Not the ones that take the least or most of the texels (100 and up).
        for (UINT base : {0u, 0x80u}) {
            Line line("filters %x to %x: ", base, base + 0x7f);
            for (UINT f = 0; f < 0x80; f++) {
                auto s = sampler();
                s.Filter = (D3D11_FILTER)(base + f), s.ComparisonFunc = D3D11_COMPARISON_LESS;
                line.add(take(s));
            }
        }
        Line line("filters far off: ");
        for (UINT f : {0x200u, 0x400u, 0x80000000u, ~0u}) {
            auto s = sampler();
            s.Filter = (D3D11_FILTER)f;
            line.add(take(s));
        }
    }
    const auto s = sampler();
    auto compares = s, anisotropic = s, both = s;
    compares.Filter = D3D11_FILTER_COMPARISON_MIN_MAG_MIP_LINEAR, compares.ComparisonFunc = D3D11_COMPARISON_LESS;
    anisotropic.Filter = D3D11_FILTER_ANISOTROPIC;
    both.Filter = D3D11_FILTER_COMPARISON_ANISOTROPIC, both.ComparisonFunc = D3D11_COMPARISON_LESS;
    FIELD(s, d.AddressU = (D3D11_TEXTURE_ADDRESS_MODE)v);
    FIELD(s, d.AddressV = (D3D11_TEXTURE_ADDRESS_MODE)v);
    FIELD(s, d.AddressW = (D3D11_TEXTURE_ADDRESS_MODE)v);
    FIELD(s, d.ComparisonFunc = (D3D11_COMPARISON_FUNC)v);
    FIELD(s, d.MaxAnisotropy = v);
    FIELD(compares, d.ComparisonFunc = (D3D11_COMPARISON_FUNC)v);
    FIELD(compares, d.MaxAnisotropy = v);
    FIELD(anisotropic, d.MaxAnisotropy = v);
    FIELD(anisotropic, d.ComparisonFunc = (D3D11_COMPARISON_FUNC)v);
    FIELD(both, d.MaxAnisotropy = v);

    // What does not count, and what it reads back as.
    BLEND(d = a)
    BLEND(d.RenderTarget[0].SrcBlend = D3D11_BLEND_SRC_ALPHA; d.RenderTarget[0].BlendOp = D3D11_BLEND_OP_MAX)
    BLEND(memset(d.RenderTarget, 0, sizeof d.RenderTarget))
    BLEND(d.RenderTarget[0].RenderTargetWriteMask = 7)
    BLEND(d.RenderTarget[0].RenderTargetWriteMask = 0xff)
    BLEND(d.RenderTarget[3].RenderTargetWriteMask = 7)
    BLEND(d.IndependentBlendEnable = TRUE)
    BLEND(d.IndependentBlendEnable = TRUE; d.RenderTarget[3].RenderTargetWriteMask = 7)
    BLEND(d.IndependentBlendEnable = 5)
    BLEND(d.AlphaToCoverageEnable = 5)
    BLEND(d.RenderTarget[0].BlendEnable = 5)
    BLEND(d.RenderTarget[0].BlendEnable = TRUE)
    BLEND(d.RenderTarget[0].BlendEnable = TRUE; d.RenderTarget[0].SrcBlend = D3D11_BLEND_SRC1_ALPHA; d.RenderTarget[0].LogicOp = D3D11_LOGIC_OP_XOR)
    BLEND(d.RenderTarget[0].LogicOp = D3D11_LOGIC_OP_XOR)
    BLEND(d.RenderTarget[0].LogicOpEnable = TRUE; d.RenderTarget[0].LogicOp = D3D11_LOGIC_OP_XOR; d.RenderTarget[0].SrcBlend = D3D11_BLEND_SRC_ALPHA)
    BLEND(d.RenderTarget[0].LogicOpEnable = TRUE; d.RenderTarget[0].BlendEnable = TRUE)
    BLEND(d.RenderTarget[1].BlendEnable = TRUE; d.RenderTarget[1].SrcBlend = D3D11_BLEND_SRC_ALPHA)
    DEPTH(d = a)
    DEPTH(d.DepthEnable = 7)
    DEPTH(d.DepthEnable = FALSE)
    DEPTH(d.DepthEnable = FALSE; d.DepthFunc = D3D11_COMPARISON_GREATER; d.DepthWriteMask = D3D11_DEPTH_WRITE_MASK_ZERO)
    DEPTH(d.DepthEnable = FALSE; d.DepthFunc = (D3D11_COMPARISON_FUNC)0)
    DEPTH(d.StencilReadMask = 1; d.StencilWriteMask = 2; d.FrontFace.StencilPassOp = D3D11_STENCIL_OP_INCR)
    DEPTH(d.StencilEnable = 9; d.StencilReadMask = 1; d.StencilWriteMask = 2; d.FrontFace.StencilPassOp = D3D11_STENCIL_OP_INCR)
    RASTER(d = a)
    RASTER(d.FrontCounterClockwise = 5; d.ScissorEnable = 6; d.MultisampleEnable = 7; d.AntialiasedLineEnable = 8; d.DepthClipEnable = 9)
    RASTER(d.CullMode = D3D11_CULL_NONE; d.FrontCounterClockwise = TRUE)
    RASTER(d.DepthBias = 0; d.DepthBiasClamp = 5)
    RASTER(d.DepthBiasClamp = -0.0f)
    RASTER(d.DepthBias = -7; d.SlopeScaledDepthBias = 0.5f)
    RASTER(d.MultisampleEnable = TRUE; d.AntialiasedLineEnable = TRUE)
    SAMPLER(d = a)
    SAMPLER(d.BorderColor[0] = 0.5f)
    SAMPLER(d.BorderColor[0] = 0.5f; d.AddressV = D3D11_TEXTURE_ADDRESS_BORDER)
    SAMPLER(d.ComparisonFunc = D3D11_COMPARISON_LESS)
    SAMPLER(d.MaxAnisotropy = 0)
    SAMPLER(d.MaxAnisotropy = 7)
    SAMPLER(d.Filter = D3D11_FILTER_ANISOTROPIC; d.MaxAnisotropy = 7)
    SAMPLER(d.Filter = D3D11_FILTER_ANISOTROPIC; d.MaxAnisotropy = 0)
    SAMPLER(d.Filter = D3D11_FILTER_COMPARISON_MIN_MAG_MIP_POINT; d.ComparisonFunc = D3D11_COMPARISON_LESS)
    SAMPLER(d.MinLOD = 3; d.MaxLOD = 1)
    SAMPLER(d.MipLODBias = -0.0f)

    // The older and the newer calls make the same objects.
    {
        const D3D11_RASTERIZER_DESC old = {D3D11_FILL_SOLID, D3D11_CULL_BACK, FALSE, 0, 0, 0, TRUE};
        ID3D11RasterizerState *one = nullptr;
        ID3D11RasterizerState2 *two = nullptr, *as = nullptr;
        device->CreateRasterizerState(&old, &one), third->CreateRasterizerState2(&r, &two);
        one->QueryInterface(&as);
        say("rasterizer: one object %d", as == two);
        one->Release(), two->Release(), as->Release();
        D3D11_BLEND_DESC plain = {};
        for (auto &t : plain.RenderTarget) t.RenderTargetWriteMask = 15;
        ID3D11BlendState *b = nullptr, *c = nullptr;
        ID3D11BlendState1 *n = nullptr;
        const auto d = blend();
        device->CreateBlendState(&plain, &b), first->CreateBlendState1(&d, &n);
        n->QueryInterface(&c);
        say("blend: one object %d", b == c);
        b->Release(), c->Release(), n->Release();
    }
    result("no description", device->CreateBlendState(nullptr, nullptr));
    result("no description", device->CreateDepthStencilState(nullptr, nullptr));
    result("no description", device->CreateRasterizerState(nullptr, nullptr));
    result("no description", device->CreateSamplerState(nullptr, nullptr));

    // What a refusal does to the place for it.
    {
        IUnknown *place = (IUnknown *)1;
        auto b = blend();
        b.RenderTarget[0].RenderTargetWriteMask = 99, first->CreateBlendState1(&b, (ID3D11BlendState1 **)&place);
        say("no blend state: %d", !!place);
        place = (IUnknown *)1;
        auto d = depth();
        d.DepthWriteMask = (D3D11_DEPTH_WRITE_MASK)9, device->CreateDepthStencilState(&d, (ID3D11DepthStencilState **)&place);
        say("no depth state: %d", !!place);
        place = (IUnknown *)1;
        auto r = raster();
        r.FillMode = (D3D11_FILL_MODE)9, third->CreateRasterizerState2(&r, (ID3D11RasterizerState2 **)&place);
        say("no rasterizer state: %d", !!place);
        place = (IUnknown *)1;
        D3D11_SAMPLER_DESC s = {};
        device->CreateSamplerState(&s, (ID3D11SamplerState **)&place);
        say("no sampler: %d", !!place);
        // 16 samples are WARP's alone.
        Line line("forced samples 0 to 9, 17: ");
        for (UINT n : {0u, 1u, 2u, 3u, 4u, 5u, 6u, 7u, 8u, 9u, 17u}) r = raster(), r.ForcedSampleCount = n, line.add(third->CreateRasterizerState2(&r, nullptr));
    }
    // 4096 of a kind, one of which the device has for itself.
    {
        static IUnknown *many[4097];
        auto fill = [&](const char *what, auto make) {
            UINT made = 0;
            HRESULT code = S_OK;
            while (made < 4097 && SUCCEEDED(code = make(made, many + made))) made++;
            say("%u %s, then %08lx", made, what, code);
            while (made) many[--made]->Release();
        };
        fill("blend states", [](UINT i, IUnknown **s) {
            auto d = blend();
            d.IndependentBlendEnable = TRUE, d.RenderTarget[0].RenderTargetWriteMask = i & 15, d.RenderTarget[1].RenderTargetWriteMask = i >> 4 & 15, d.RenderTarget[2].RenderTargetWriteMask = i >> 8 & 15, d.RenderTarget[3].RenderTargetWriteMask = i >> 12;
            return first->CreateBlendState1(&d, (ID3D11BlendState1 **)s);
        });
        fill("depth states", [](UINT i, IUnknown **s) {
            auto d = depth();
            d.StencilEnable = TRUE, d.StencilReadMask = (UINT8)i, d.StencilWriteMask = (UINT8)(i >> 8);
            return device->CreateDepthStencilState(&d, (ID3D11DepthStencilState **)s);
        });
        fill("rasterizer states", [](UINT i, IUnknown **s) {
            auto d = raster();
            d.DepthBias = i + 1;
            return third->CreateRasterizerState2(&d, (ID3D11RasterizerState2 **)s);
        });
        // The device's own among them.
        fill("rasterizer states with the default one", [](UINT i, IUnknown **s) {
            auto d = raster();
            d.DepthBias = i;
            return third->CreateRasterizerState2(&d, (ID3D11RasterizerState2 **)s);
        });
    }
    static ID3D11SamplerState *many[4097];
    UINT made = 0;
    HRESULT code = S_OK;
    for (; made < 4097; made++) {
        auto d = s;
        d.MaxLOD = (float)made;
        if (FAILED(code = device->CreateSamplerState(&d, many + made))) break;
    }
    say("%u samplers, then %08lx", made, code);
    auto again = s;
    again.MaxLOD = 5;
    ID3D11SamplerState *old = nullptr;
    result("one of them again", device->CreateSamplerState(&again, &old));
    say("the same %d", old == many[5]);
    old->Release();
    for (UINT i = 0; i < made; i++) many[i]->Release();
    result("after they are gone", device->CreateSamplerState(&s, &old));
    old->Release();
    third->Release(), first->Release(), context->Release(), device->Release();
}
