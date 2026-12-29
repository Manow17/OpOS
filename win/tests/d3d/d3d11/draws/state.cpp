// Direct3D 11: what contexts say is bound: at first, after each kind of call,
// and after thousands of random ones, on both kinds of context.
// waits: 114, 115
// shader: vertices vs_5_0
// shader: pixels ps_5_0
// shader: groups cs_5_0
#include "scene.h"
#include <shaders.h>

static Start start;
static ID3D11DeviceContext1 *one;

// Objects that calls choose from; their numbers are what is printed.
static std::vector<IUnknown *> all;
static UINT known(IUnknown *of) { return all.push_back(also<IUnknown>(of)), (UINT)all.size(); }

static UINT number(IUnknown *of) {
    if (!of) return 0;
    IUnknown *same = also<IUnknown>(of);
    UINT found = 999;
    for (UINT i = 0; i < all.size(); i++)
        if (all[i] == same) found = i + 1;
    same->Release(), of->Release();
    return found;
}

struct Text {
    char text[8000];
    int at = 0;
    void add(const char *how, ...) {
        va_list args;
        va_start(args, how);
        at += vsprintf_s(text + at, sizeof text - at, how, args);
        va_end(args);
    }
    UINT hash() const {
        UINT h = 2166136261u;
        for (int i = 0; i < at; i++) h = (h ^ (BYTE)text[i]) * 16777619u;
        return h;
    }
};

template <class T, class F> static void row(Text &to, const char *name, UINT count, F get) {
    T *slots[128] = {};
    get(slots);
    to.add("%s", name);
    for (UINT i = 0; i < count; i++)
        if (UINT n = number(slots[i])) to.add(" %u:%u", i, n);
    to.add("\n");
}

#define STAGE(S, SHADER)                                                                                                               \
    {                                                                                                                                  \
        SHADER *shader = nullptr;                                                                                                      \
        UINT classes = 7, first[14], count[14];                                                                                        \
        c->S##GetShader(&shader, nullptr, &classes);                                                                                   \
        t.add(#S " %u %u\n", number(shader), classes);                                                                                 \
        row<ID3D11ShaderResourceView>(t, "  views", 128, [&](auto p) { c->S##GetShaderResources(0, 128, p); });                        \
        row<ID3D11SamplerState>(t, "  samplers", 16, [&](auto p) { c->S##GetSamplers(0, 16, p); });                                    \
        row<ID3D11Buffer>(t, "  constants", 14, [&](auto p) { c->S##GetConstantBuffers1(0, 14, p, first, count); });                   \
        for (UINT i = 0; i < 14; i++) t.add(" %u+%u", first[i], count[i]);                                                             \
        t.add("\n");                                                                                                                   \
    }

// Everything there is to ask.
static void ask(ID3D11DeviceContext1 *c, Text &t) {
    STAGE(VS, ID3D11VertexShader) STAGE(HS, ID3D11HullShader) STAGE(DS, ID3D11DomainShader) STAGE(GS, ID3D11GeometryShader) STAGE(PS, ID3D11PixelShader) STAGE(CS, ID3D11ComputeShader)
    ID3D11InputLayout *layout = nullptr;
    c->IAGetInputLayout(&layout);
    t.add("layout %u\n", number(layout));
    UINT strides[32], offsets[32];
    row<ID3D11Buffer>(t, "vertices", 32, [&](auto p) { c->IAGetVertexBuffers(0, 32, p, strides, offsets); });
    for (UINT i = 0; i < 32; i++) t.add(" %u+%u", strides[i], offsets[i]);
    ID3D11Buffer *indices = nullptr;
    DXGI_FORMAT format;
    UINT offset, mask, reference, count;
    c->IAGetIndexBuffer(&indices, &format, &offset);
    D3D11_PRIMITIVE_TOPOLOGY topology;
    c->IAGetPrimitiveTopology(&topology);
    t.add("\nindices %u %u %u topology %u\n", number(indices), format, offset, topology);
    ID3D11RasterizerState *raster = nullptr;
    ID3D11BlendState *blend = nullptr;
    ID3D11DepthStencilState *depth = nullptr;
    float factor[4];
    c->RSGetState(&raster), c->OMGetBlendState(&blend, factor, &mask), c->OMGetDepthStencilState(&depth, &reference);
    t.add("raster %u blend %u %g %g %g %g %x depth %u %u\n", number(raster), number(blend), factor[0], factor[1], factor[2], factor[3], mask, number(depth), reference);
    c->RSGetViewports(&(count = 0), nullptr);
    t.add("viewports %u:", count);
    D3D11_VIEWPORT ports[16];
    memset(ports, 0x55, sizeof ports);
    c->RSGetViewports(&(count = 16), ports);
    t.add("%u", count);
    for (auto &p : ports) t.add(" %g,%g,%g,%g,%g,%g", p.TopLeftX, p.TopLeftY, p.Width, p.Height, p.MinDepth, p.MaxDepth);
    c->RSGetScissorRects(&(count = 0), nullptr);
    t.add("\nscissors %u:", count);
    D3D11_RECT rects[16];
    memset(rects, 0x55, sizeof rects);
    c->RSGetScissorRects(&(count = 16), rects);
    t.add("%u", count);
    for (auto &r : rects) t.add(" %ld,%ld,%ld,%ld", r.left, r.top, r.right, r.bottom);
    t.add("\n");
    ID3D11DepthStencilView *view = nullptr;
    row<ID3D11RenderTargetView>(t, "targets", 8, [&](auto p) { c->OMGetRenderTargets(8, p, &view); });
    t.add("depth %u\n", number(view));
    row<ID3D11UnorderedAccessView>(t, "storage", 64, [&](auto p) { c->OMGetRenderTargetsAndUnorderedAccessViews(0, nullptr, nullptr, 0, 64, p); });
    row<ID3D11UnorderedAccessView>(t, "compute storage", 64, [&](auto p) { c->CSGetUnorderedAccessViews(0, 64, p); });
    row<ID3D11Buffer>(t, "streams", 4, [&](auto p) { c->SOGetTargets(4, p); });
    ID3D11Predicate *predicate = nullptr;
    BOOL value = 7;
    c->GetPredication(&predicate, &value);
    t.add("predicate %u %d\n", number(predicate), value);
}

static void all_of(const char *name, ID3D11DeviceContext1 *c) {
    Text t;
    ask(c, t);
    say("== %s\n%s", name, t.text);
}

// What random calls bind.
struct Pool {
    ID3D11Buffer *buffers[6];                 // everything, constants, streams too
    ID3D11ShaderResourceView *views[8];       // of buffers 0 to 2, mips of a texture, depth, stencil
    ID3D11RenderTargetView *targets[6];       // mips and layers of that texture, another
    ID3D11DepthStencilView *depths[4];        // with and without reading only
    ID3D11UnorderedAccessView *storages[6];
    ID3D11SamplerState *samplers[3];
    ID3D11VertexShader *vertex;
    ID3D11PixelShader *pixel;
    ID3D11ComputeShader *compute;
    ID3D11Predicate *predicate;

    Pool() {
        // Nothing is made for storage and stream output at once.
        const UINT most = D3D11_BIND_VERTEX_BUFFER | D3D11_BIND_INDEX_BUFFER | D3D11_BIND_SHADER_RESOURCE;
        const UINT binds[] = {most | D3D11_BIND_UNORDERED_ACCESS, most | D3D11_BIND_UNORDERED_ACCESS, most | D3D11_BIND_STREAM_OUTPUT, most | D3D11_BIND_STREAM_OUTPUT, D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_CONSTANT_BUFFER};
        for (int i = 0; i < 6; i++) buffers[i] = buffer(65536, binds[i]), known(buffers[i]);
        const UINT drawn = D3D11_BIND_SHADER_RESOURCE | D3D11_BIND_RENDER_TARGET | D3D11_BIND_UNORDERED_ACCESS;
        ID3D11Texture2D *big = texture(64, 64, {DXGI_FORMAT_R8G8B8A8_UNORM, drawn, 3, 2}), *other = texture(64, 64, {DXGI_FORMAT_R8G8B8A8_UNORM, drawn});
        ID3D11Texture2D *deep = texture(64, 64, {DXGI_FORMAT_R24G8_TYPELESS, D3D11_BIND_DEPTH_STENCIL | D3D11_BIND_SHADER_RESOURCE});
        for (UINT i = 0; i < 3; i++) {
            const auto r = CD3D11_SHADER_RESOURCE_VIEW_DESC(D3D11_SRV_DIMENSION_BUFFER, DXGI_FORMAT_R32_UINT, 0, 16);
            const auto u = CD3D11_UNORDERED_ACCESS_VIEW_DESC(D3D11_UAV_DIMENSION_BUFFER, DXGI_FORMAT_R32_UINT, 0, 16);
            views[i] = shown(buffers[i], &r), storages[i] = storage(buffers[i & 1], &u);
            const auto t = CD3D11_SHADER_RESOURCE_VIEW_DESC(D3D11_SRV_DIMENSION_TEXTURE2DARRAY, DXGI_FORMAT_R8G8B8A8_UNORM, i, 1, i & 1, 1);
            const auto s = CD3D11_UNORDERED_ACCESS_VIEW_DESC(D3D11_UAV_DIMENSION_TEXTURE2DARRAY, DXGI_FORMAT_R8G8B8A8_UNORM, i, i & 1, 1);
            views[3 + i] = shown(big, &t), storages[3 + i] = storage(big, &s);
            const auto o = CD3D11_RENDER_TARGET_VIEW_DESC(D3D11_RTV_DIMENSION_TEXTURE2DARRAY, DXGI_FORMAT_R8G8B8A8_UNORM, i, i & 1, 1);
            targets[i] = target(big, &o);
        }
        const auto whole = CD3D11_RENDER_TARGET_VIEW_DESC(D3D11_RTV_DIMENSION_TEXTURE2DARRAY, DXGI_FORMAT_R8G8B8A8_UNORM, 0, 1, 1);
        targets[3] = target(big, &whole), targets[4] = target(other), targets[5] = target(texture(64, 64));
        const auto d = CD3D11_SHADER_RESOURCE_VIEW_DESC(D3D11_SRV_DIMENSION_TEXTURE2D, DXGI_FORMAT_R24_UNORM_X8_TYPELESS), s = CD3D11_SHADER_RESOURCE_VIEW_DESC(D3D11_SRV_DIMENSION_TEXTURE2D, DXGI_FORMAT_X24_TYPELESS_G8_UINT);
        views[6] = shown(deep, &d), views[7] = shown(deep, &s);
        for (UINT i = 0; i < 4; i++) {
            const auto v = CD3D11_DEPTH_STENCIL_VIEW_DESC(D3D11_DSV_DIMENSION_TEXTURE2D, DXGI_FORMAT_D24_UNORM_S8_UINT, 0, 0, 1, i);
            depths[i] = depth(deep, &v);
        }
        for (auto v : views) known(v);
        for (auto v : targets) known(v);
        for (auto v : depths) known(v);
        for (auto v : storages) known(v);
        samplers[0] = sampler(D3D11_FILTER_MIN_MAG_MIP_POINT), samplers[1] = sampler(D3D11_FILTER_MIN_MAG_MIP_LINEAR), samplers[2] = sampler(D3D11_FILTER_ANISOTROPIC);
        for (auto s : samplers) known(s);
        known(vertex = scene::vertex(vertices)), known(pixel = scene::pixel(pixels)), known(compute = scene::compute(groups));
        const D3D11_QUERY_DESC q = {D3D11_QUERY_OCCLUSION_PREDICATE};
        need("CreatePredicate", device->CreatePredicate(&q, &predicate)), known(predicate);
    }
};

template <class T, size_t N> static T *any(Random &r, T *(&from)[N]) { return r.next(4) ? from[r.next(N)] : nullptr; }

#define ON_STAGE(METHOD, ...)                                  \
    switch (stage) {                                           \
    case 0: c->VS##METHOD(__VA_ARGS__); break;                 \
    case 1: c->HS##METHOD(__VA_ARGS__); break;                 \
    case 2: c->DS##METHOD(__VA_ARGS__); break;                 \
    case 3: c->GS##METHOD(__VA_ARGS__); break;                 \
    case 4: c->PS##METHOD(__VA_ARGS__); break;                 \
    default: c->CS##METHOD(__VA_ARGS__); break;                \
    }

static void random_call(Random &r, ID3D11DeviceContext1 *c, Pool &p) {
    const UINT stage = r.next(6);
    switch (r.next(17)) {
    case 0: case 1: case 2: {
        ID3D11ShaderResourceView *some[4] = {any(r, p.views), any(r, p.views), any(r, p.views), any(r, p.views)};
        const UINT first = r.next(8), count = r.next(5);
        ON_STAGE(SetShaderResources, first, count, some)
        break;
    }
    case 3: {
        ID3D11SamplerState *some[2] = {any(r, p.samplers), any(r, p.samplers)};
        const UINT first = r.next(15), count = 1 + r.next(2);
        ON_STAGE(SetSamplers, first, count, some)
        break;
    }
    case 4: {
        ID3D11Buffer *some[2] = {r.next(4) ? p.buffers[4 + r.next(2)] : nullptr, p.buffers[4]};
        const UINT first = r.next(13), from[2] = {r.next(20) * 16, r.next(3) * 16}, count[2] = {r.next(300) * 16, 16};
        if (r.next(2)) ON_STAGE(SetConstantBuffers, first, 2, some)
        else ON_STAGE(SetConstantBuffers1, first, 2, some, from, count)
        break;
    }
    case 5: case 6: {
        ID3D11Buffer *some[3] = {any(r, p.buffers), any(r, p.buffers), any(r, p.buffers)};
        for (auto &b : some)
            if (b == p.buffers[4] || b == p.buffers[5]) b = nullptr;
        const UINT strides[] = {r.next(100), 4, 8}, offsets[] = {r.next(100), 0, 4};
        c->IASetVertexBuffers(r.next(30), r.next(4) ? r.next(3) : 1, some, strides, offsets);
        break;
    }
    case 7: c->IASetIndexBuffer(r.next(3) ? p.buffers[r.next(4)] : nullptr, r.next(2) ? DXGI_FORMAT_R16_UINT : DXGI_FORMAT_R32_UINT, r.next(9) * 4); break;
    case 8: case 9: case 10: {
        ID3D11RenderTargetView *some[3] = {any(r, p.targets), any(r, p.targets), any(r, p.targets)};
        c->OMSetRenderTargets(r.next(4), some, r.next(2) ? any(r, p.depths) : nullptr);
        break;
    }
    case 11: {
        ID3D11RenderTargetView *some[2] = {any(r, p.targets), any(r, p.targets)};
        ID3D11UnorderedAccessView *other[2] = {any(r, p.storages), any(r, p.storages)};
        const UINT targets = r.next(4) ? r.next(3) : D3D11_KEEP_RENDER_TARGETS_AND_DEPTH_STENCIL;
        const UINT storages = r.next(4) ? r.next(3) : D3D11_KEEP_UNORDERED_ACCESS_VIEWS;
        c->OMSetRenderTargetsAndUnorderedAccessViews(targets, some, nullptr, 2 + r.next(4), storages, other, nullptr);
        break;
    }
    case 12: case 13: {
        ID3D11UnorderedAccessView *some[2] = {any(r, p.storages), any(r, p.storages)};
        // One resource twice is refused, but Windows is confused from then on:
        // it unbinds too much or too little of what comes later.
        if (some[0] == some[1] || (some[0] == p.storages[0] && some[1] == p.storages[2]) || (some[0] == p.storages[2] && some[1] == p.storages[0])) some[1] = nullptr;
        c->CSSetUnorderedAccessViews(r.next(6), r.next(3), some, nullptr);
        break;
    }
    case 14: {
        ID3D11Buffer *some[2] = {r.next(3) ? p.buffers[2 + r.next(2)] : nullptr, r.next(3) ? p.buffers[2 + r.next(2)] : nullptr};
        const UINT offsets[] = {0, 16};
        c->SOSetTargets(r.next(3), some, offsets);
        break;
    }
    case 15: {
        const D3D11_VIEWPORT ports[] = {{(float)r.next(9), 0, 5, 6, 0, 1}, {1, 2, 3, 4, 0.5f, 1}};
        const D3D11_RECT rects[] = {{(LONG)r.next(9), 1, 2, 3}, {4, 5, 6, 7}};
        if (r.next(2)) c->RSSetViewports(r.next(3), ports);
        else c->RSSetScissorRects(r.next(3), rects);
        break;
    }
    default:
        switch (r.next(5)) {
        case 0: c->VSSetShader(r.next(2) ? p.vertex : nullptr, nullptr, 0); break;
        case 1: c->PSSetShader(r.next(2) ? p.pixel : nullptr, nullptr, 0); break;
        case 2: c->CSSetShader(r.next(2) ? p.compute : nullptr, nullptr, 0); break;
        case 3: c->SetPredication(r.next(2) ? p.predicate : nullptr, r.next(2)); break;
        default:
            if (!r.next(6)) c->ClearState();
        }
    }
}

int main() {
    one = also<ID3D11DeviceContext1>(context);
    all_of("at first", one);
    static Pool pool;
    say("%u objects", (UINT)all.size());

    // Calls that name what is not there.
    ID3D11Buffer *b = pool.buffers[0], *k = pool.buffers[4], *many[40];
    ID3D11ShaderResourceView *views[130];
    ID3D11SamplerState *samplers[20];
    for (auto &m : many) m = b;
    for (auto &v : views) v = pool.views[0];
    for (auto &s : samplers) s = pool.samplers[0];
    ID3D11Buffer *constants[16];
    for (auto &m : constants) m = k;
    const UINT numbers[40] = {4, 4, 4};
    context->PSSetShaderResources(127, 1, views), context->PSSetSamplers(15, 1, samplers), context->PSSetConstantBuffers(13, 1, constants), context->IASetVertexBuffers(31, 1, many, numbers, numbers);
    context->VSSetShaderResources(0, 1, views), context->VSSetSamplers(0, 1, samplers);
    all_of("the last slots", one);
    const UINT from[] = {16, 8, 16, 0}, count[] = {16, 16, 8, 4112};
    for (UINT i = 0; i < 4; i++) one->VSSetConstantBuffers1(i, 1, constants, from + i, count + i);
    const UINT past[] = {4080, 65536}, more[] = {32, 16};
    one->VSSetConstantBuffers1(5, 2, constants, past, more);
    one->VSSetConstantBuffers1(8, 1, constants, from, nullptr);
    one->VSSetConstantBuffers1(9, 1, constants, nullptr, nullptr);
    context->IASetIndexBuffer(b, DXGI_FORMAT_R8_UINT, 3);
    context->IASetPrimitiveTopology((D3D11_PRIMITIVE_TOPOLOGY)77);
    context->OMSetBlendState(nullptr, nullptr, 5);
    context->OMSetDepthStencilState(nullptr, 0x1234);
    all_of("windows of constants, odd numbers", one);
    context->ClearState();
    all_of("cleared", one);

    // Random calls; every so often all that is bound.
    ID3D11DeviceContext *deferred = nullptr;
    need("CreateDeferredContext", device->CreateDeferredContext(0, &deferred));
    for (UINT64 seed = 1; seed <= 24; seed++) {
        ID3D11DeviceContext1 *c = seed % 3 ? one : also<ID3D11DeviceContext1>(deferred);
        c->ClearState();
        Random random = {seed};
        char text[256];
        int at = 0;
        for (int i = 0; i < 1600; i++) {
            random_call(random, c, pool);
            if (i % 100 == 99) {
                Text t;
                ask(c, t);
                if (i == 99 && seed < 4) say("%s", t.text);
                at += sprintf_s(text + at, sizeof text - at, " %08x", t.hash());
            }
        }
        say("seed %u:%s", (UINT)seed, text);
    }

    // States that a program keeps.
    ID3D11Device1 *device1 = also<ID3D11Device1>(device);
    ID3DDeviceContextState *kept = nullptr, *before = nullptr, *again = nullptr;
    const D3D_FEATURE_LEVEL level = D3D_FEATURE_LEVEL_11_0;
    need("CreateDeviceContextState", device1->CreateDeviceContextState(0, &level, 1, D3D11_SDK_VERSION, __uuidof(ID3D11Device1), nullptr, &kept));
    one->ClearState();
    one->VSSetShader(pool.vertex, nullptr, 0), one->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_LINELIST);
    one->SwapDeviceContextState(kept, &before);
    all_of("another state", one);
    one->PSSetShader(pool.pixel, nullptr, 0);
    one->SwapDeviceContextState(before, &again);
    say("the same comes back: %d", again == kept);
    all_of("the first state", one);
    one->SwapDeviceContextState(kept, nullptr);
    all_of("the other again", one);

    ID3D11UnorderedAccessView *twice[] = {pool.storages[0], pool.storages[2]};
    one->CSSetUnorderedAccessViews(1, 2, twice, nullptr);
    all_of("one buffer as two storages", one);
}
