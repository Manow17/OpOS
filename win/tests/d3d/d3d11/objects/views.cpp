// Direct3D 11: which views a resource may have, and what their descriptions say.
// waits: 114
#include "grid.h"

static ID3D11Device *device;
static ID3D11Device3 *third;

using Shader = D3D11_SHADER_RESOURCE_VIEW_DESC1;
using Render = D3D11_RENDER_TARGET_VIEW_DESC1;
using Access = D3D11_UNORDERED_ACCESS_VIEW_DESC1;
using Depth = D3D11_DEPTH_STENCIL_VIEW_DESC;

static ID3D11Buffer *buffer(UINT bytes, UINT bind, UINT misc = 0, UINT stride = 0) {
    ID3D11Buffer *made = nullptr;
    const D3D11_BUFFER_DESC desc = {bytes, D3D11_USAGE_DEFAULT, bind, 0, misc, stride};
    need("CreateBuffer", device->CreateBuffer(&desc, nullptr, &made));
    return made;
}
static ID3D11Texture1D *line1(UINT width, UINT mips, UINT layers, UINT format, UINT bind) {
    ID3D11Texture1D *made = nullptr;
    const D3D11_TEXTURE1D_DESC desc = {width, mips, layers, (DXGI_FORMAT)format, D3D11_USAGE_DEFAULT, bind};
    need("CreateTexture1D", device->CreateTexture1D(&desc, nullptr, &made));
    return made;
}
static ID3D11Texture2D *flat(UINT width, UINT mips, UINT layers, UINT format, UINT bind, UINT samples = 1, UINT misc = 0) {
    ID3D11Texture2D *made = nullptr;
    const D3D11_TEXTURE2D_DESC desc = {width, width, mips, layers, (DXGI_FORMAT)format, {samples, 0}, D3D11_USAGE_DEFAULT, bind, 0, misc};
    device->CreateTexture2D(&desc, nullptr, &made);
    return made;
}
static ID3D11Texture3D *volume(UINT width, UINT depth, UINT mips, UINT format, UINT bind) {
    ID3D11Texture3D *made = nullptr;
    const D3D11_TEXTURE3D_DESC desc = {width, width, depth, mips, (DXGI_FORMAT)format, D3D11_USAGE_DEFAULT, bind};
    need("CreateTexture3D", device->CreateTexture3D(&desc, nullptr, &made));
    return made;
}

// A view of the resource by this description, or by none.
static HRESULT look(ID3D11Resource *r, const Shader *d) { return third->CreateShaderResourceView1(r, d, nullptr); }
static HRESULT look(ID3D11Resource *r, const Render *d) { return third->CreateRenderTargetView1(r, d, nullptr); }
static HRESULT look(ID3D11Resource *r, const Access *d) { return third->CreateUnorderedAccessView1(r, d, nullptr); }
static HRESULT look(ID3D11Resource *r, const Depth *d) { return device->CreateDepthStencilView(r, d, nullptr); }

// Any description: its dimension and the words of its union.
template <class Desc> static Desc make(UINT format, UINT dimension, UINT a = 0, UINT b = 0, UINT c = 0, UINT d = 0, UINT e = 0) {
    Desc desc = {};
    desc.Format = (DXGI_FORMAT)format;
    memcpy(&desc.ViewDimension, &dimension, 4);
    const UINT words[5] = {a, b, c, d, e};
    memcpy(&desc.Buffer, words, sizeof(Desc) - ((BYTE *)&desc.Buffer - (BYTE *)&desc) < sizeof words ? sizeof(Desc) - ((BYTE *)&desc.Buffer - (BYTE *)&desc) : sizeof words);
    return desc;
}
static Depth depth(UINT format, UINT dimension, UINT flags = 0, UINT a = 0, UINT b = 0, UINT c = 0) {
    Depth desc = {(DXGI_FORMAT)format, (D3D11_DSV_DIMENSION)dimension, flags};
    desc.Texture2DArray = {a, b, c};
    return desc;
}

// What GetDesc says: all words.
template <class Desc> static void words(const char *what, HRESULT code, const Desc &d) {
    Line line("%s: %08lx", what, code);
    if (FAILED(code)) return;
    UINT w[sizeof d / 4];
    memcpy(w, &d, sizeof d);
    // Beyond what the dimension uses nothing is said.
    char text[16];
    for (UINT i : w) {
        sprintf_s(text, " %x", i);
        for (char *t = text; *t; t++) line.add(*t);
    }
}
static void back(const char *what, ID3D11Resource *r, const Shader *d) {
    ID3D11ShaderResourceView1 *v = nullptr;
    Shader desc = {};
    memset(&desc, 0, sizeof desc);
    const HRESULT code = third->CreateShaderResourceView1(r, d, &v);
    if (v) v->GetDesc1(&desc), v->Release();
    words(what, code, desc);
}
static void back(const char *what, ID3D11Resource *r, const Render *d) {
    ID3D11RenderTargetView1 *v = nullptr;
    Render desc;
    memset(&desc, 0, sizeof desc);
    const HRESULT code = third->CreateRenderTargetView1(r, d, &v);
    if (v) v->GetDesc1(&desc), v->Release();
    words(what, code, desc);
}
static void back(const char *what, ID3D11Resource *r, const Access *d) {
    ID3D11UnorderedAccessView1 *v = nullptr;
    Access desc;
    memset(&desc, 0, sizeof desc);
    const HRESULT code = third->CreateUnorderedAccessView1(r, d, &v);
    if (v) v->GetDesc1(&desc), v->Release();
    words(what, code, desc);
}
static void back(const char *what, ID3D11Resource *r, const Depth *d) {
    ID3D11DepthStencilView *v = nullptr;
    Depth desc;
    memset(&desc, 0, sizeof desc);
    const HRESULT code = device->CreateDepthStencilView(r, d, &v);
    if (v) v->GetDesc(&desc), v->Release();
    words(what, code, desc);
}

static HRESULT old(ID3D11Resource *r, const D3D11_SHADER_RESOURCE_VIEW_DESC *d) { return device->CreateShaderResourceView(r, d, nullptr); }
static HRESULT old(ID3D11Resource *r, const D3D11_RENDER_TARGET_VIEW_DESC *d) { return device->CreateRenderTargetView(r, d, nullptr); }
static HRESULT old(ID3D11Resource *r, const D3D11_UNORDERED_ACCESS_VIEW_DESC *d) { return device->CreateUnorderedAccessView(r, d, nullptr); }
static HRESULT old(ID3D11Resource *r, const Depth *d) { return device->CreateDepthStencilView(r, d, nullptr); }

static void no_flags(void *) {}
static void no_flags(Depth *d) { d->Flags = 0; }

// An older description from a program's stack: what its dimension does not use
// is whatever was there.
template <class Desc, class Dimension> static HRESULT dirty(ID3D11Resource *r, UINT format, Dimension dimension, std::initializer_list<UINT> words) {
    Desc d;
    memset(&d, 0xcd, sizeof d);
    d.Format = (DXGI_FORMAT)format, d.ViewDimension = dimension, no_flags(&d);
    UINT *at = (UINT *)&d.Texture1D;
    for (UINT word : words) *at++ = word;
    return old(r, &d);
}

// Formats we lack by design: video's, and targets and storage of a few.
static bool lacks(UINT f) { return f == 68 || f == 69 || f == 89 || (f >= 100 && f <= 109) || f == 113 || f == 114; }
static bool lacks_target(UINT f) { return (f >= 5 && f <= 8) || f == 67; }

// Every format of a texture against every format of a view.
template <class Desc> static void formats(const char *what, UINT bind, UINT dimension) {
    for (UINT of = 1; of < 116; of++) {
        if (lacks(of) || (bind != 8 && lacks_target(of))) continue;
        ID3D11Texture2D *texture = flat(16, 1, 1, of, bind);
        if (!texture) continue;
        Line line("%s of format %3u, seen as: ", what, of);
        const auto none = look(texture, (const Desc *)nullptr);
        line.add(none), line.add(' ');
        for (UINT as = 0; as < 134; as++) {
            if (lacks(as)) continue;
            // All of its mips (a target has one, and then its plane).
            const Desc desc = make<Desc>(as, dimension, 0, bind == 8);
            line.add(look(texture, &desc));
        }
        texture->Release();
    }
}

int main() {
    ID3D11DeviceContext *context = nullptr;
    device = judge::eleven(&context);
    need("ID3D11Device3", device->QueryInterface(&third));

    formats<Shader>("a view", 8, D3D11_SRV_DIMENSION_TEXTURE2D);
    formats<Render>("a target", 0x20, D3D11_RTV_DIMENSION_TEXTURE2D);
    formats<Access>("storage", 0x80, D3D11_UAV_DIMENSION_TEXTURE2D);
    for (UINT bind : {0x40u, 0x48u})
        for (UINT of = 1; of < 116; of++) {
            if (lacks(of)) continue;
            ID3D11Texture2D *texture = flat(16, 1, 1, of, bind);
            if (!texture) continue;
            Line line("depth (bind %02x) of format %3u, seen as: ", bind, of);
            line.add(look(texture, (const Depth *)nullptr)), line.add(' ');
            for (UINT as = 0; as < 116; as++) {
                if (lacks(as)) continue;
                const Depth desc = depth(as, D3D11_DSV_DIMENSION_TEXTURE2D);
                line.add(look(texture, &desc));
            }
            texture->Release();
        }

    // Each kind of resource by each kind of view, all of it. (1 to 12: more than there are.)
    struct { const char *name; ID3D11Resource *resource; } kinds[] = {
        {"buffer", buffer(256, 0xa8)},
        {"1D", line1(16, 1, 1, 28, 0xa8)},
        {"1D of 3", line1(16, 2, 3, 28, 0xa8)},
        {"2D", flat(16, 1, 1, 28, 0xa8)},
        {"2D of 3", flat(16, 2, 3, 28, 0xa8)},
        {"2D of 6", flat(16, 2, 6, 28, 0xa8)},
        {"cube", flat(16, 2, 6, 28, 0xa8, 1, D3D11_RESOURCE_MISC_TEXTURECUBE)},
        {"two cubes", flat(16, 1, 12, 28, 0xa8, 1, D3D11_RESOURCE_MISC_TEXTURECUBE)},
        {"2D with samples", flat(16, 1, 1, 28, 0x28, 4)},
        {"2D of 3 with samples", flat(16, 1, 3, 28, 0x28, 4)},
        {"3D", volume(16, 4, 2, 28, 0xa8)},
    };
    const UINT ALL = ~0u;
    for (auto &k : kinds) {
        Line line("%s, dimensions 0 to 12: ", k.name);
        for (UINT dimension = 0; dimension < 13; dimension++) {
            const bool cubes = dimension == D3D11_SRV_DIMENSION_TEXTURECUBEARRAY;
            const Shader d = make<Shader>(28, dimension, 0, 1, 0, cubes ? 1 : dimension == D3D11_SRV_DIMENSION_TEXTURECUBE ? 0 : 1);
            line.add(look(k.resource, &d));
        }
        line.add(' ');
        for (UINT dimension = 0; dimension < 13; dimension++) {
            const Render d = make<Render>(28, dimension, 0, dimension == D3D11_RTV_DIMENSION_TEXTURE2DMSARRAY || dimension == D3D11_RTV_DIMENSION_BUFFER ? 1 : 0, 1);
            line.add(look(k.resource, &d));
        }
        line.add(' ');
        for (UINT dimension = 0; dimension < 13; dimension++) {
            const Access d = make<Access>(28, dimension, 0, dimension == D3D11_UAV_DIMENSION_BUFFER ? 1 : 0, dimension == D3D11_UAV_DIMENSION_BUFFER ? 0 : 1);
            line.add(look(k.resource, &d));
        }
    }

    // Mips and layers: most detailed 0 to 3, 0 to 3 or all of them; first layer, how many.
    auto parts = [&](const char *name, ID3D11Resource *r, UINT dimension, UINT layers) {
        for (UINT first = 0; first <= layers + 1; first++) {
            Line line("%s from layer %u, mips from 0 to 3, counts 0 to 3 and -1, layers 0 to %u and -1: ", name, first, layers + 1);
            for (UINT mip = 0; mip < 4; mip++)
                for (UINT mips : {0u, 1u, 2u, 3u, ALL}) {
                    for (UINT n = 0; n <= layers + 2; n++) {
                        const Shader d = make<Shader>(28, dimension, mip, mips, first, n > layers + 1 ? ALL : n);
                        line.add(look(r, &d));
                    }
                    line.add(' ');
                }
        }
    };
    parts("1D", kinds[1].resource, D3D11_SRV_DIMENSION_TEXTURE1D, 0);
    parts("1D of 3", kinds[2].resource, D3D11_SRV_DIMENSION_TEXTURE1DARRAY, 3);
    parts("2D of 3", kinds[4].resource, D3D11_SRV_DIMENSION_TEXTURE2DARRAY, 3);
    parts("2D of 3 as 2D", kinds[4].resource, D3D11_SRV_DIMENSION_TEXTURE2D, 0);
    parts("cube", kinds[6].resource, D3D11_SRV_DIMENSION_TEXTURECUBE, 0);
    parts("cube as cubes", kinds[6].resource, D3D11_SRV_DIMENSION_TEXTURECUBEARRAY, 1);
    parts("two cubes", kinds[7].resource, D3D11_SRV_DIMENSION_TEXTURECUBEARRAY, 7);
    parts("3D", kinds[10].resource, D3D11_SRV_DIMENSION_TEXTURE3D, 0);
    {
        Line line("samples, first 0 to 3, layers 0 to 4 and -1: ");
        for (UINT first = 0; first < 4; first++) {
            for (UINT n : {0u, 1u, 2u, 3u, 4u, ALL}) {
                const Shader d = make<Shader>(28, D3D11_SRV_DIMENSION_TEXTURE2DMSARRAY, first, n);
                const Render r = make<Render>(28, D3D11_RTV_DIMENSION_TEXTURE2DMSARRAY, first, n);
                line.add(look(kinds[9].resource, &d)), line.add(look(kinds[9].resource, &r));
            }
            line.add(' ');
        }
    }
    auto outputs = [&](const char *name, ID3D11Resource *r, UINT target, UINT storage, UINT most) {
        for (UINT mip = 0; mip < 4; mip++) {
            Line line("%s as output, mip %u, first 0 to %u, count 0 to %u and -1: ", name, mip, most, most + 1);
            for (UINT first = 0; first <= most; first++) {
                for (UINT n = 0; n <= most + 2; n++) {
                    const Render d = make<Render>(28, target, mip, first, n > most + 1 ? ALL : n);
                    const Access a = make<Access>(28, storage, mip, first, n > most + 1 ? ALL : n);
                    line.add(look(r, &d)), line.add(look(r, &a));
                }
                line.add(' ');
            }
        }
    };
    outputs("1D of 3", kinds[2].resource, D3D11_RTV_DIMENSION_TEXTURE1DARRAY, D3D11_UAV_DIMENSION_TEXTURE1DARRAY, 3);
    outputs("2D of 3", kinds[4].resource, D3D11_RTV_DIMENSION_TEXTURE2DARRAY, D3D11_UAV_DIMENSION_TEXTURE2DARRAY, 3);
    outputs("3D", kinds[10].resource, D3D11_RTV_DIMENSION_TEXTURE3D, D3D11_UAV_DIMENSION_TEXTURE3D, 4);
    {
        // The plane, which only the newer descriptions have.
        Line line("planes 0 to 2 of colour, of depth with stencil: ");
        ID3D11Texture2D *both = flat(16, 1, 1, 44, 0x48);
        for (UINT plane = 0; plane < 3; plane++) {
            Shader d = make<Shader>(28, D3D11_SRV_DIMENSION_TEXTURE2D, 0, 1);
            d.Texture2D.PlaneSlice = plane;
            line.add(look(kinds[3].resource, &d));
            Render r = make<Render>(28, D3D11_RTV_DIMENSION_TEXTURE2D);
            r.Texture2D.PlaneSlice = plane;
            line.add(look(kinds[3].resource, &r));
            Access a = make<Access>(28, D3D11_UAV_DIMENSION_TEXTURE2D);
            a.Texture2D.PlaneSlice = plane;
            line.add(look(kinds[3].resource, &a));
            for (UINT f : {46u, 47u}) {
                d.Format = (DXGI_FORMAT)f;
                line.add(look(both, &d));
            }
            line.add(' ');
        }
        both->Release();
    }

    {
        using S = D3D11_SHADER_RESOURCE_VIEW_DESC;
        using R = D3D11_RENDER_TARGET_VIEW_DESC;
        using A = D3D11_UNORDERED_ACCESS_VIEW_DESC;
        ID3D11Resource *line1s = kinds[2].resource, *flats = kinds[4].resource, *cubes = kinds[6].resource, *samples = kinds[9].resource, *deep = kinds[10].resource;
        ID3D11Texture2D *one = flat(16, 2, 1, 44, 0x40), *three = flat(16, 2, 3, 44, 0x40), *many = flat(16, 1, 3, 44, 0x40, 4);
        ID3D11Texture1D *thin = line1(16, 2, 3, 40, 0x40);
        Line line("garbage where a description has no words: views ");
        line.add(dirty<S>(kinds[0].resource, 28, D3D11_SRV_DIMENSION_BUFFER, {0, 1}));
        line.add(dirty<S>(line1s, 28, D3D11_SRV_DIMENSION_TEXTURE1D, {0, 1})), line.add(dirty<S>(line1s, 28, D3D11_SRV_DIMENSION_TEXTURE1DARRAY, {0, 1, 0, 1}));
        line.add(dirty<S>(flats, 28, D3D11_SRV_DIMENSION_TEXTURE2D, {0, 1})), line.add(dirty<S>(flats, 28, D3D11_SRV_DIMENSION_TEXTURE2DARRAY, {0, 1, 0, 1}));
        line.add(dirty<S>(kinds[8].resource, 28, D3D11_SRV_DIMENSION_TEXTURE2DMS, {})), line.add(dirty<S>(samples, 28, D3D11_SRV_DIMENSION_TEXTURE2DMSARRAY, {0, 1}));
        line.add(dirty<S>(deep, 28, D3D11_SRV_DIMENSION_TEXTURE3D, {0, 1})), line.add(dirty<S>(cubes, 28, D3D11_SRV_DIMENSION_TEXTURECUBE, {0, 1}));
        for (char c : " targets ") if (c) line.add(c);
        line.add(dirty<R>(kinds[0].resource, 28, D3D11_RTV_DIMENSION_BUFFER, {0, 1}));
        line.add(dirty<R>(line1s, 28, D3D11_RTV_DIMENSION_TEXTURE1D, {0})), line.add(dirty<R>(line1s, 28, D3D11_RTV_DIMENSION_TEXTURE1DARRAY, {0, 0, 1}));
        line.add(dirty<R>(flats, 28, D3D11_RTV_DIMENSION_TEXTURE2D, {0})), line.add(dirty<R>(flats, 28, D3D11_RTV_DIMENSION_TEXTURE2DARRAY, {0, 0, 1}));
        line.add(dirty<R>(kinds[8].resource, 28, D3D11_RTV_DIMENSION_TEXTURE2DMS, {})), line.add(dirty<R>(samples, 28, D3D11_RTV_DIMENSION_TEXTURE2DMSARRAY, {0, 1})), line.add(dirty<R>(deep, 28, D3D11_RTV_DIMENSION_TEXTURE3D, {0, 0, 1}));
        for (char c : " storage ") if (c) line.add(c);
        line.add(dirty<A>(kinds[0].resource, 28, D3D11_UAV_DIMENSION_BUFFER, {0, 1, 0}));
        line.add(dirty<A>(line1s, 28, D3D11_UAV_DIMENSION_TEXTURE1D, {0})), line.add(dirty<A>(line1s, 28, D3D11_UAV_DIMENSION_TEXTURE1DARRAY, {0, 0, 1}));
        line.add(dirty<A>(flats, 28, D3D11_UAV_DIMENSION_TEXTURE2D, {0})), line.add(dirty<A>(flats, 28, D3D11_UAV_DIMENSION_TEXTURE2DARRAY, {0, 0, 1})), line.add(dirty<A>(deep, 28, D3D11_UAV_DIMENSION_TEXTURE3D, {0, 0, 1}));
        for (char c : " depth ") if (c) line.add(c);
        line.add(dirty<Depth>(thin, 40, D3D11_DSV_DIMENSION_TEXTURE1D, {0})), line.add(dirty<Depth>(thin, 40, D3D11_DSV_DIMENSION_TEXTURE1DARRAY, {0, 0, 1}));
        line.add(dirty<Depth>(one, 45, D3D11_DSV_DIMENSION_TEXTURE2D, {0})), line.add(dirty<Depth>(three, 45, D3D11_DSV_DIMENSION_TEXTURE2DARRAY, {0, 0, 1}));
        line.add(dirty<Depth>(many, 45, D3D11_DSV_DIMENSION_TEXTURE2DMS, {})), line.add(dirty<Depth>(many, 45, D3D11_DSV_DIMENSION_TEXTURE2DMSARRAY, {0, 1}));
        one->Release(), three->Release(), many->Release(), thin->Release();
    }

    // Depth: flags, dimensions, and formats with a stencil.
    for (UINT of : {39u, 40u, 44u, 45u, 53u, 55u, 19u, 20u}) {
        const bool typeless = of == 39 || of == 44 || of == 53 || of == 19;
        const UINT as = typeless ? of + 1 + (of == 53) : of;
        ID3D11Texture2D *one = flat(16, 2, 1, of, 0x40), *three = flat(16, 2, 3, of, 0x40), *samples = flat(16, 1, 3, of, 0x40, 4);
        Line line("depth %2u, flags 0 to 7, dimensions 0 to 7, parts: ", of);
        for (UINT flags = 0; flags < 8; flags++) {
            const Depth d = depth(as, D3D11_DSV_DIMENSION_TEXTURE2D, flags);
            line.add(look(one, &d));
        }
        for (ID3D11Texture2D *t : {one, three, samples}) {
            line.add(' ');
            for (UINT dimension = 0; dimension < 8; dimension++) {
                const bool array = dimension == D3D11_DSV_DIMENSION_TEXTURE2DMSARRAY;
                const Depth d = depth(as, dimension, 0, 0, array ? 1 : 0, 1);
                line.add(look(t, &d));
            }
        }
        line.add(' ');
        for (UINT mip = 0; mip < 3; mip++)
            for (UINT first = 0; first < 4; first++)
                for (UINT n : {0u, 1u, 2u, 3u, 4u, ALL}) {
                    const Depth d = depth(as, D3D11_DSV_DIMENSION_TEXTURE2DARRAY, 0, mip, first, n);
                    line.add(look(three, &d));
                }
        one->Release(), three->Release(), samples->Release();
    }

    // What may be missing: the bind flag, the resource.
    for (UINT bind : {0u, 8u, 0x20u, 0x80u, 0x28u, 0x88u, 0xa0u}) {
        ID3D11Texture2D *t = flat(16, 1, 1, 28, bind);
        ID3D11Buffer *b = buffer(256, bind);
        const Shader s = make<Shader>(28, D3D11_SRV_DIMENSION_BUFFER, 0, 1);
        const Render r = make<Render>(28, D3D11_RTV_DIMENSION_BUFFER, 0, 1);
        const Access a = make<Access>(28, D3D11_UAV_DIMENSION_BUFFER, 0, 1);
        Line line("bind %02x: view, target, storage, depth of a texture, of a buffer: ", bind);
        line.add(look(t, (Shader *)nullptr)), line.add(look(t, (Render *)nullptr)), line.add(look(t, (Access *)nullptr)), line.add(look(t, (Depth *)nullptr));
        line.add(' ');
        line.add(look(b, &s)), line.add(look(b, &r)), line.add(look(b, &a)), line.add(look(b, (Shader *)nullptr)), line.add(look(b, (Render *)nullptr)), line.add(look(b, (Access *)nullptr)), line.add(look(b, (Depth *)nullptr));
        t->Release(), b->Release();
    }
    {
        ID3D11Buffer *staging = nullptr;
        ID3D11View *v = (ID3D11View *)1;
        const D3D11_BUFFER_DESC desc = {256, D3D11_USAGE_STAGING, 0, 0x20000};
        need("CreateBuffer", device->CreateBuffer(&desc, nullptr, &staging));
        const Shader s = make<Shader>(28, D3D11_SRV_DIMENSION_BUFFER, 0, 1);
        result("a view of a staging buffer", look(staging, &s));
        {
            ID3D11DeviceContext *its = nullptr;
            ID3D11Device *other = judge::eleven(&its);
            ID3D11Texture2D *t = flat(16, 1, 1, 28, 0xa8);
            const HRESULT view = other->CreateShaderResourceView(t, nullptr, nullptr), target = other->CreateRenderTargetView(t, nullptr, nullptr);
            say("views by another device %08lx %08lx", view, target);
            t->Release(), its->Release(), other->Release();
        }
        result("a view of nothing", device->CreateShaderResourceView(nullptr, nullptr, (ID3D11ShaderResourceView **)&v));
        say("the place for it %d", !!v);
        result("a target of nothing", device->CreateRenderTargetView(nullptr, nullptr, nullptr));
        result("storage of nothing", device->CreateUnorderedAccessView(nullptr, nullptr, nullptr));
        result("depth of nothing", device->CreateDepthStencilView(nullptr, nullptr, nullptr));
        staging->Release();
    }

    // Buffers with a type: every format, and where it may begin. (Not numbers whose
    // bits do not fit in 32: there Windows takes what is not in the buffer.)
    {
        ID3D11Buffer *b = buffer(256, 0xa8);
        for (UINT f = 0; f < 134; f++) {
            if (lacks(f)) continue;
            const Shader s = make<Shader>(f, D3D11_SRV_DIMENSION_BUFFER, 0, 2);
            const Render r = make<Render>(f, D3D11_RTV_DIMENSION_BUFFER, 0, 2);
            const Access a = make<Access>(f, D3D11_UAV_DIMENSION_BUFFER, 0, 2);
            Line line("a buffer as format %3u: ", f);
            line.add(look(b, &s));
            if (!lacks_target(f)) line.add(look(b, &r)), line.add(look(b, &a));
        }
        b->Release();
        b = buffer(100, 0xa8);
        for (UINT f : {61u, 57u, 42u, 6u, 2u}) {
            Line line("100 bytes as format %2u, first 0 to 7, count 0 to 8 and the most: ", f);
            for (UINT first : {0u, 1u, 2u, 3u, 7u, 25u, 1000u, ALL})
                for (UINT n : {0u, 1u, 2u, 3u, 4u, 5u, 6u, 7u, 8u, 24u, 25u, 26u, 50u, 51u, 99u, 100u, 101u, 1000u, ALL}) {
                    const Shader s = make<Shader>(f, D3D11_SRV_DIMENSION_BUFFER, first, n);
                    const Access a = make<Access>(f, D3D11_UAV_DIMENSION_BUFFER, first, n);
                    line.add(look(b, &s)), line.add(look(b, &a));
                }
        }
        b->Release();
    }

    // Structured and raw ones.
    {
        ID3D11Buffer *s = buffer(256, 0x88, D3D11_RESOURCE_MISC_BUFFER_STRUCTURED, 16), *raw = buffer(256, 0x88, D3D11_RESOURCE_MISC_BUFFER_ALLOW_RAW_VIEWS), *plain = buffer(256, 0x88);
        back("structured, no description", s, (Shader *)nullptr);
        back("structured storage, no description", s, (Access *)nullptr);
        back("raw, no description", raw, (Shader *)nullptr);
        back("raw storage, no description", raw, (Access *)nullptr);
        back("plain, no description", plain, (Shader *)nullptr);
        for (UINT f : {0u, 39u, 41u, 42u, 28u}) {
            Line line("structured, raw, plain as format %2u; view, extended with flags 0 to 3, storage with flags 0 to 7: ", f);
            for (ID3D11Buffer *b : {s, raw, plain}) {
                const Shader d = make<Shader>(f, D3D11_SRV_DIMENSION_BUFFER, 0, 4);
                line.add(look(b, &d));
                for (UINT flags = 0; flags < 4; flags++) {
                    const Shader e = make<Shader>(f, D3D11_SRV_DIMENSION_BUFFEREX, 0, 4, flags);
                    line.add(look(b, &e));
                }
                for (UINT flags = 0; flags < 8; flags++) {
                    const Access a = make<Access>(f, D3D11_UAV_DIMENSION_BUFFER, 0, 4, flags);
                    line.add(look(b, &a));
                }
                line.add(' ');
            }
        }
        for (UINT first = 0; first < 18; first++) {
            Line line("from element %2u: structured view, extended, storage; raw view, storage; counts 0 to 17 and 48, 64, -1: ", first);
            for (int kind = 0; kind < 5; kind++) {
                for (UINT n = 0; n < 21; n++) {
                    const UINT count = n < 18 ? n : n == 18 ? 48 : n == 19 ? 64 : ALL;
                    const Shader view = make<Shader>(0, D3D11_SRV_DIMENSION_BUFFER, first, count), more = make<Shader>(kind == 3 ? 39 : 0, D3D11_SRV_DIMENSION_BUFFEREX, first, count, kind == 3);
                    const Access access = make<Access>(kind == 4 ? 39 : 0, D3D11_UAV_DIMENSION_BUFFER, first, count, kind == 4);
                    line.add(kind == 0 ? look(s, &view) : kind == 1 || kind == 3 ? look(kind == 1 ? s : raw, &more) : look(kind == 2 ? s : raw, &access));
                }
                line.add(' ');
            }
        }
        s->Release(), raw->Release(), plain->Release();
    }

    // What reads back: of nothing said, and of what was left open.
    for (auto &k : kinds) {
        char text[64];
        sprintf_s(text, "a view of all of %s", k.name), back(text, k.resource, (Shader *)nullptr);
        sprintf_s(text, "a target of all of %s", k.name), back(text, k.resource, (Render *)nullptr);
        sprintf_s(text, "storage of all of %s", k.name), back(text, k.resource, (Access *)nullptr);
    }
    {
        const Shader open = make<Shader>(0, D3D11_SRV_DIMENSION_TEXTURE2DARRAY, 1, ALL, 1, ALL), cube = make<Shader>(0, D3D11_SRV_DIMENSION_TEXTURECUBE, 1, ALL), cubes = make<Shader>(0, D3D11_SRV_DIMENSION_TEXTURECUBEARRAY, 0, ALL, 3, ALL), samples = make<Shader>(0, D3D11_SRV_DIMENSION_TEXTURE2DMSARRAY, 1, ALL), deep = make<Shader>(0, D3D11_SRV_DIMENSION_TEXTURE3D, 1, ALL);
        back("layers 1 on, mips 1 on", kinds[4].resource, &open);
        back("a cube's mips 1 on", kinds[6].resource, &cube);
        back("cubes from layer 3", kinds[7].resource, &cubes);
        back("samples, layers 1 on", kinds[9].resource, &samples);
        back("a volume's mips 1 on", kinds[10].resource, &deep);
        const Render r = make<Render>(0, D3D11_RTV_DIMENSION_TEXTURE2DARRAY, 1, 1, ALL), slices = make<Render>(0, D3D11_RTV_DIMENSION_TEXTURE3D, 1, 1, ALL), points = make<Render>(0, D3D11_RTV_DIMENSION_TEXTURE2DMSARRAY, 1, ALL);
        back("a target of layers 1 on", kinds[4].resource, &r);
        back("a target of slices 1 on", kinds[10].resource, &slices);
        back("a target of samples, layers 1 on", kinds[9].resource, &points);
        const Access a = make<Access>(0, D3D11_UAV_DIMENSION_TEXTURE2DARRAY, 1, 1, ALL), deeper = make<Access>(0, D3D11_UAV_DIMENSION_TEXTURE3D, 1, 1, ALL);
        back("storage of layers 1 on", kinds[4].resource, &a);
        back("storage of slices 1 on", kinds[10].resource, &deeper);
        ID3D11Texture2D *t = flat(16, 2, 3, 40, 0x40), *one = flat(16, 2, 1, 45, 0x40), *many = flat(16, 1, 3, 40, 0x40, 4);
        const Depth d = depth(0, D3D11_DSV_DIMENSION_TEXTURE2DARRAY, 1, 1, 1, ALL);
        back("depth of all", t, (Depth *)nullptr);
        back("depth of all of one", one, (Depth *)nullptr);
        back("depth of all with samples", many, (Depth *)nullptr);
        back("depth of layers 1 on", t, &d);
        t->Release(), one->Release(), many->Release();
    }

    // A new object each time, and what it is.
    ID3D11ShaderResourceView *a = nullptr, *b = nullptr;
    device->CreateShaderResourceView(kinds[3].resource, nullptr, &a), device->CreateShaderResourceView(kinds[3].resource, nullptr, &b);
    say("two views are one %d", a == b);
    ID3D11Resource *of = nullptr;
    a->GetResource(&of);
    say("its resource %d", of == kinds[3].resource);
    of->Release(), a->Release(), b->Release();
    for (auto &k : kinds) k.resource->Release();
    third->Release(), context->Release(), device->Release();
}
