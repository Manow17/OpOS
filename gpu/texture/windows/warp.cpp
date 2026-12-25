// Records what Windows's software Direct3D (WARP) makes of textures, for the
// tests of opos-texture. Opens no window and uses no graphics card.
//
//   warp record <folder>   the files the tests read (hashes where bits must be equal)
//   warp dump <folder>     the same with every value, to look for a difference
#include "warp.h"

#include <algorithm>
#include <cmath>

static bool dump;

struct Plain {
    int view, texture, bytes;
    char kind; // f, u or i
};
// Every format that is not made of blocks, by DXGI's numbers; the texture's
// own format where a view chooses a part of it.
static const Plain PLAIN[] = {
    {2, 2, 16, 'f'}, {3, 3, 16, 'u'}, {4, 4, 16, 'i'}, {6, 6, 12, 'f'}, {7, 7, 12, 'u'}, {8, 8, 12, 'i'},
    {10, 10, 8, 'f'}, {11, 11, 8, 'f'}, {12, 12, 8, 'u'}, {13, 13, 8, 'f'}, {14, 14, 8, 'i'},
    {16, 16, 8, 'f'}, {17, 17, 8, 'u'}, {18, 18, 8, 'i'}, {21, 19, 8, 'f'}, {22, 19, 8, 'u'},
    {24, 24, 4, 'f'}, {25, 25, 4, 'u'}, {26, 26, 4, 'f'},
    {28, 28, 4, 'f'}, {29, 29, 4, 'f'}, {30, 30, 4, 'u'}, {31, 31, 4, 'f'}, {32, 32, 4, 'i'},
    {34, 34, 4, 'f'}, {35, 35, 4, 'f'}, {36, 36, 4, 'u'}, {37, 37, 4, 'f'}, {38, 38, 4, 'i'},
    {41, 41, 4, 'f'}, {42, 42, 4, 'u'}, {43, 43, 4, 'i'}, {46, 44, 4, 'f'}, {47, 44, 4, 'u'},
    {49, 49, 2, 'f'}, {50, 50, 2, 'u'}, {51, 51, 2, 'f'}, {52, 52, 2, 'i'},
    {54, 54, 2, 'f'}, {56, 56, 2, 'f'}, {57, 57, 2, 'u'}, {58, 58, 2, 'f'}, {59, 59, 2, 'i'},
    {61, 61, 1, 'f'}, {62, 62, 1, 'u'}, {63, 63, 1, 'f'}, {64, 64, 1, 'i'}, {65, 65, 1, 'f'},
    {67, 67, 4, 'f'}, {85, 85, 2, 'f'}, {86, 86, 2, 'f'}, {87, 87, 4, 'f'}, {88, 88, 4, 'f'},
    {91, 91, 4, 'f'}, {93, 93, 4, 'f'}, {115, 115, 2, 'f'},
};
static const int BLOCKS[] = {71, 72, 74, 75, 77, 78, 80, 81, 83, 84, 95, 96, 98, 99};

static const char *type(char kind) { return kind == 'f' ? "float4" : kind == 'u' ? "uint4" : "int4"; }

// One NaN stands for all.
static void one_nan(Bytes &values) {
    uint32_t *w = reinterpret_cast<uint32_t *>(values.data());
    for (size_t i = 0; i < values.size() / 4; i++)
        if ((w[i] & 0x7fffffff) > 0x7f800000) w[i] = 0x7fc00000;
}

// `values` whole, or a hash for each `piece` bytes.
static void put(Record &to, const std::string &name, const Bytes &values, size_t piece) {
    if (dump) return to.put(name, values.data(), values.size());
    std::vector<uint64_t> h;
    for (size_t at = 0; at < values.size(); at += piece) h.push_back(hash(&values[at], piece));
    to.put(name, h.data(), h.size() * 8);
}

static ID3D11ShaderResourceView *texture(Warp &w, int format, int view, int side, const Bytes &data, uint32_t row) {
    D3D11_TEXTURE2D_DESC d = {UINT(side), UINT(side), 1, 1, DXGI_FORMAT(format), {1, 0}, D3D11_USAGE_DEFAULT, D3D11_BIND_SHADER_RESOURCE, 0, 0};
    D3D11_SUBRESOURCE_DATA init = {data.data(), row, 0};
    ID3D11Texture2D *t;
    need(w.device->CreateTexture2D(&d, &init, &t), "texture");
    D3D11_SHADER_RESOURCE_VIEW_DESC v = {};
    v.Format = DXGI_FORMAT(view);
    v.ViewDimension = D3D11_SRV_DIMENSION_TEXTURE2D;
    v.Texture2D.MipLevels = 1;
    ID3D11ShaderResourceView *s;
    need(w.device->CreateShaderResourceView(t, &v, &s), "texture view");
    t->Release();
    return s;
}

static ID3D11ComputeShader *loader(Warp &w, char kind) {
    return w.compute(std::string("Texture2D<") + type(kind) +
        "> t:register(t0);RWStructuredBuffer<uint4> o:register(u0);"
        "[numthreads(256,1,1)]void main(uint i:SV_DispatchThreadID){uint n,h;t.GetDimensions(n,h);"
        "o[i]=asuint(t.Load(int3(i%n,i/n,0)));}");
}

// 65,536 texels of each plain format: all there are of those up to 16 bits,
// else at random.
static void loads(Warp &w, Record &to) {
    for (const Plain &p : PLAIN) {
        Random r(p.view);
        Bytes data(65536 * p.bytes);
        for (uint32_t i = 0; i < 65536; i++)
            if (p.bytes <= 2) memcpy(&data[i * p.bytes], &i, p.bytes);
            else
                for (int k = 0; k < p.bytes; k += 4) {
                    uint32_t v = r.word();
                    memcpy(&data[i * p.bytes + k], &v, 4);
                }
        ID3D11ShaderResourceView *v = texture(w, p.texture, p.view, 256, data, 256 * p.bytes);
        Bytes out = w.run(loader(w, p.kind), 256, 65536, 16, {v});
        one_nan(out);
        put(to, "load " + std::to_string(p.view), out, 16 * 1024);
        v->Release();
    }
}

// A channel's value to store: near and between the steps of 4 to 16-bit
// numbers, outside the range, and any bits at all.
static uint32_t channel(Random &r, char kind) {
    static const uint32_t STEPS[] = {1, 15, 31, 63, 127, 255, 1023, 32767, 65535};
    uint32_t how = r.below(8), bits = r.word();
    if (kind != 'f') return how < 3 ? bits : how < 6 ? bits >> (bits & 31) : uint32_t(-int32_t(bits >> 16));
    float f;
    if (how == 0) return bits;
    if (how < 6) {
        uint32_t n = STEPS[r.below(9)];
        f = (float(r.below(2 * n + 2)) * 0.5f) / float(n);
        memcpy(&bits, &f, 4);
        bits += r.below(5);
        if (bits >= 2) bits -= 2;
        if (how < 3) bits ^= 0x80000000 & (r.word());
        return bits;
    }
    f = how == 6 ? r.between(-1.5f, 1.5f) : r.between(-70000.0f, 70000.0f);
    memcpy(&bits, &f, 4);
    return bits;
}

static Bytes values(int format, char kind) {
    Random r(1000 + format);
    Bytes v(65536 * 16);
    uint32_t *at = reinterpret_cast<uint32_t *>(v.data());
    for (int i = 0; i < 65536 * 4; i++) at[i] = channel(r, kind);
    return v;
}

// The same values drawn into a target and written by a compute shader.
static void stores(Warp &w, Record &to) {
    ID3DBlob *code = w.compile("float4 main(uint i:SV_VertexID):SV_Position{return float4(i==1?3:-1,i==2?-3:1,0,1);}", "vs_5_0");
    ID3D11VertexShader *vertex;
    need(w.device->CreateVertexShader(code->GetBufferPointer(), code->GetBufferSize(), nullptr, &vertex), "vertex shader");
    for (const Plain &p : PLAIN) {
        if (p.view != p.texture) continue;
        DXGI_FORMAT f = DXGI_FORMAT(p.view);
        Bytes in = values(p.view, p.kind);
        const char *t = type(p.kind);
        const char *as = p.kind == 'f' ? "asfloat" : p.kind == 'u' ? "" : "asint";
        D3D11_TEXTURE2D_DESC d = {256, 256, 1, 1, f, {1, 0}, D3D11_USAGE_DEFAULT, 0, 0, 0};
        ID3D11Texture2D *x;
        ID3D11ShaderResourceView *v = w.input(in.data(), 65536, 16);
        if (w.support(f) & D3D11_FORMAT_SUPPORT_RENDER_TARGET) {
            d.BindFlags = D3D11_BIND_RENDER_TARGET;
            need(w.device->CreateTexture2D(&d, nullptr, &x), "target");
            ID3D11RenderTargetView *target, *none = nullptr;
            need(w.device->CreateRenderTargetView(x, nullptr, &target), "target view");
            std::string text = std::string("StructuredBuffer<uint4> v:register(t0);") + t + " main(float4 p:SV_Position):SV_Target{return " + as + "(v[uint(p.y)*256+uint(p.x)]);}";
            ID3DBlob *b = w.compile(text, "ps_5_0");
            ID3D11PixelShader *pixel;
            need(w.device->CreatePixelShader(b->GetBufferPointer(), b->GetBufferSize(), nullptr, &pixel), "pixel shader");
            D3D11_VIEWPORT port = {0, 0, 256, 256, 0, 1};
            w.context->OMSetRenderTargets(1, &target, nullptr);
            w.context->RSSetViewports(1, &port);
            w.context->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            w.context->VSSetShader(vertex, nullptr, 0);
            w.context->PSSetShader(pixel, nullptr, 0);
            w.context->PSSetShaderResources(0, 1, &v);
            w.context->Draw(3, 0);
            w.context->OMSetRenderTargets(1, &none, nullptr);
            put(to, "target " + std::to_string(p.view), w.read(x, 256 * p.bytes, 256), 1024 * p.bytes);
            x->Release();
        }
        if ((w.support(f) & D3D11_FORMAT_SUPPORT_TYPED_UNORDERED_ACCESS_VIEW) && (w.support2(f) & D3D11_FORMAT_SUPPORT2_UAV_TYPED_STORE)) {
            d.BindFlags = D3D11_BIND_UNORDERED_ACCESS;
            need(w.device->CreateTexture2D(&d, nullptr, &x), "storage texture");
            ID3D11UnorderedAccessView *u, *none = nullptr;
            need(w.device->CreateUnorderedAccessView(x, nullptr, &u), "storage view");
            bool norm = strchr("\x0b\x18\x1c\x23\x31\x38\x3d\x41\x55\x56\x57\x58\x73", p.view) != nullptr;
            bool snorm = strchr("\x0d\x1f\x25\x33\x3a\x3f", p.view) != nullptr;
            std::string text = std::string("StructuredBuffer<uint4> v:register(t0);RWTexture2D<") + (norm ? "unorm " : snorm ? "snorm " : "") + t +
                "> o:register(u0);[numthreads(256,1,1)]void main(uint i:SV_DispatchThreadID){o[uint2(i%256,i/256)]=" + as + "(v[i]);}";
            w.context->CSSetShader(w.compute(text), nullptr, 0);
            w.context->CSSetShaderResources(0, 1, &v);
            w.context->CSSetUnorderedAccessViews(0, 1, &u, nullptr);
            w.context->Dispatch(256, 1, 1);
            w.context->CSSetUnorderedAccessViews(0, 1, &none, nullptr);
            put(to, "storage " + std::to_string(p.view), w.read(x, 256 * p.bytes, 256), 1024 * p.bytes);
            x->Release();
        }
        v->Release();
    }
}

// Depth written by a pixel shader with stencil 0xa5: D32FloatS8, D32Float,
// D24UnormS8 and D16Unorm, as they lie in memory.
static void depths(Warp &w, Record &to) {
    static const int KINDS[][3] = {{20, 19, 8}, {40, 39, 4}, {45, 44, 4}, {55, 53, 2}}; // view, texture, bytes
    ID3D11VertexShader *vertex;
    ID3D11PixelShader *pixel;
    ID3DBlob *code = w.compile("float4 main(uint i:SV_VertexID):SV_Position{return float4(i==1?3:-1,i==2?-3:1,0,1);}", "vs_5_0");
    need(w.device->CreateVertexShader(code->GetBufferPointer(), code->GetBufferSize(), nullptr, &vertex), "vertex shader");
    code = w.compile("StructuredBuffer<uint4> v:register(t0);float main(float4 p:SV_Position):SV_Depth{return asfloat(v[uint(p.y)*256+uint(p.x)].x);}", "ps_5_0");
    need(w.device->CreatePixelShader(code->GetBufferPointer(), code->GetBufferSize(), nullptr, &pixel), "pixel shader");
    D3D11_DEPTH_STENCIL_DESC s = {};
    s.DepthEnable = s.StencilEnable = TRUE;
    s.DepthWriteMask = D3D11_DEPTH_WRITE_MASK_ALL;
    s.DepthFunc = D3D11_COMPARISON_ALWAYS;
    s.StencilReadMask = s.StencilWriteMask = 0xff;
    s.FrontFace = {D3D11_STENCIL_OP_REPLACE, D3D11_STENCIL_OP_REPLACE, D3D11_STENCIL_OP_REPLACE, D3D11_COMPARISON_ALWAYS};
    s.BackFace = s.FrontFace;
    ID3D11DepthStencilState *state;
    need(w.device->CreateDepthStencilState(&s, &state), "depth state");
    for (auto &k : KINDS) {
        Bytes in = values(k[0], 'f');
        ID3D11ShaderResourceView *v = w.input(in.data(), 65536, 16);
        D3D11_TEXTURE2D_DESC d = {256, 256, 1, 1, DXGI_FORMAT(k[1]), {1, 0}, D3D11_USAGE_DEFAULT, D3D11_BIND_DEPTH_STENCIL, 0, 0};
        ID3D11Texture2D *x;
        need(w.device->CreateTexture2D(&d, nullptr, &x), "depth texture");
        D3D11_DEPTH_STENCIL_VIEW_DESC vd = {};
        vd.Format = DXGI_FORMAT(k[0]);
        vd.ViewDimension = D3D11_DSV_DIMENSION_TEXTURE2D;
        ID3D11DepthStencilView *target;
        need(w.device->CreateDepthStencilView(x, &vd, &target), "depth view");
        w.context->ClearDepthStencilView(target, D3D11_CLEAR_DEPTH | D3D11_CLEAR_STENCIL, 0, 0);
        D3D11_VIEWPORT port = {0, 0, 256, 256, 0, 1};
        w.context->OMSetRenderTargets(0, nullptr, target);
        w.context->OMSetDepthStencilState(state, 0xa5);
        w.context->RSSetViewports(1, &port);
        w.context->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        w.context->VSSetShader(vertex, nullptr, 0);
        w.context->PSSetShader(pixel, nullptr, 0);
        w.context->PSSetShaderResources(0, 1, &v);
        w.context->Draw(3, 0);
        w.context->OMSetRenderTargets(0, nullptr, nullptr);
        put(to, "depth " + std::to_string(k[0]), w.read(x, 256 * k[2], 256), 1024 * k[2]);
        x->Release();
        v->Release();
    }
}

// 16,384 blocks of each format. BC7's mode is chosen evenly, not by its bits.
static void blocks(Warp &w, Record &to) {
    for (int f : BLOCKS) {
        Random r(2000 + f);
        size_t bytes = f <= 72 || f == 80 || f == 81 ? 8 : 16;
        Bytes data(16384 * bytes);
        uint32_t *at = reinterpret_cast<uint32_t *>(data.data());
        for (size_t i = 0; i < 16384; i++) {
            for (size_t k = 0; k < bytes / 4; k++) at[i * bytes / 4 + k] = r.word();
            uint32_t &ends = at[i * bytes / 4];
            if (r.below(16) == 0) {
                if (f == 95 || f == 96) ends = (ends & ~0x7fffu) | 0x0f, (&ends)[1] = ((&ends)[1] & ~0x1f80u) | 0x80; // red -32768
                else if (f == 81 || f == 84) ends = (ends & 0xffff0000) | 0x8080 | (ends & 0x0303);
                else ends = ends << 16 | (ends & 0xffff);
            }
            if (f >= 98) {
                uint32_t mode = r.below(33) / 4; // 8: none
                uint32_t &first = at[i * 4];
                first = mode == 8 ? first & ~0xffu : (first & ~((2u << mode) - 1)) | 1u << mode;
            }
        }
        ID3D11ShaderResourceView *v = texture(w, f, f, 512, data, uint32_t(128 * bytes));
        ID3D11ComputeShader *s = w.compute(
            "Texture2D<float4> t:register(t0);RWStructuredBuffer<uint4> o:register(u0);"
            "[numthreads(256,1,1)]void main(uint i:SV_DispatchThreadID){uint b=i/16,k=i%16;"
            "o[i]=asuint(t.Load(int3(b%128*4+k%4,b/128*4+k/4,0)));}");
        Bytes out = w.run(s, 1024, 16384 * 16, 16, {v});
        one_nan(out);
        put(to, "block " + std::to_string(f), out, 64 * 256);
        v->Release();
    }
}

enum How { LEVEL, AUTO, BIAS, GRAD, LODS, GATHER, FETCH };
// A texture, a sampler and what is asked of them; the tests read it from the
// recording, so its fields are the file's too.
struct Case {
    int32_t dimension, format, width, height, depth, layers, mips; // 1, 2, 3 or 6: a cube
    int32_t how, channel;
    int32_t min, mag, mip, anisotropy; // filters: 1 linear
    int32_t wrap[3];                   // Direct3D's numbers
    int32_t compare;                   // 0: none
    int32_t offset[3];
    float bias, least, most, border[4];
    float range; // how far outside of 0 to 1 the places lie
    float reach; // texels a pixel covers at most, 1 to 2^reach
    // Only in least.bin: each pixel has a least mip; the view's first mip.
    int32_t raised, first;
};

static Case plain(int dimension, int format, int how) {
    Case c = {};
    c.dimension = dimension, c.format = format, c.how = how;
    c.width = 64, c.height = dimension == 1 ? 1 : dimension == 6 ? 64 : 32, c.depth = dimension == 3 ? 16 : 1;
    c.layers = dimension == 6 ? 12 : dimension == 3 ? 1 : 3;
    c.mips = 7;
    c.min = c.mag = c.mip = c.anisotropy = 1;
    c.wrap[0] = c.wrap[1] = c.wrap[2] = 1;
    c.most = 100;
    c.border[0] = 0.25f, c.border[1] = 0.5f, c.border[2] = 0.75f, c.border[3] = 0.125f;
    c.range = 0.5f, c.reach = 5;
    return c;
}

static std::vector<Case> cases() {
    std::vector<Case> all;
    Case c;
    // Filters.
    for (int k = 0; k < 8; k++)
        for (int how : {LEVEL, AUTO}) {
            c = plain(2, 28, how);
            c.min = k & 1, c.mag = k >> 1 & 1, c.mip = k >> 2;
            all.push_back(c);
        }
    // Beyond the edges.
    for (int dimension : {1, 2, 3})
        for (int wrap = 1; wrap <= 5; wrap++)
            for (int linear : {0, 1}) {
                c = plain(dimension, dimension == 2 ? 28 : 41, LEVEL);
                c.wrap[0] = wrap, c.wrap[1] = wrap % 5 + 1, c.wrap[2] = (wrap + 1) % 5 + 1;
                c.min = c.mag = linear;
                c.range = 2.5f;
                c.offset[0] = linear * 3, c.offset[1] = dimension > 1 ? -linear * 5 : 0, c.offset[2] = dimension > 2 ? linear * 7 : 0;
                all.push_back(c);
            }
    for (int linear : {0, 1}) {
        c = plain(6, 41, LEVEL);
        c.min = c.mag = linear;
        all.push_back(c);
    }
    // Formats, with a border.
    for (int format : {2, 10, 11, 13, 16, 24, 26, 28, 29, 31, 35, 41, 49, 54, 56, 58, 61, 63, 65, 67, 71, 72, 74, 77, 78, 80, 81, 83, 84, 85, 86, 87, 88, 95, 98, 99, 115}) {
        c = plain(2, format, LEVEL);
        c.wrap[0] = 4;
        c.border[1] = 1.5f, c.border[2] = -0.5f;
        all.push_back(c);
    }
    // How the mip is chosen.
    for (int how : {LEVEL, AUTO, BIAS, GRAD, LODS})
        for (int dimension : {1, 2, 3, 6})
            for (int limits : {0, 1}) {
                c = plain(dimension, 41, how);
                if (how == LODS && dimension == 3) c.mip = 0;
                if (limits) c.bias = 0.7f, c.least = 1.3f, c.most = 3.6f;
                all.push_back(c);
            }
    // Longer than wide.
    for (int anisotropy : {2, 3, 4, 8, 11, 16})
        for (int how : {AUTO, GRAD, LODS})
            for (int dimension : {2, 6}) {
                c = plain(dimension, 28, how);
                c.anisotropy = anisotropy;
                c.wrap[1] = 3;
                all.push_back(c);
            }
    // Comparisons, on numbers that end at 1 and on others.
    for (int compare = 1; compare <= 8; compare++)
        for (int how : {LEVEL, GATHER}) {
            c = plain(compare & 1 ? 2 : 6, compare & 2 ? 41 : 56, how);
            c.compare = compare;
            c.wrap[0] = 4, c.wrap[1] = 2;
            all.push_back(c);
        }
    for (int channel = 0; channel < 4; channel++)
        for (int format : {28, 41, 30}) {
            // Beyond a cube's corner integers have no mean.
            c = plain(channel & 1 && format != 30 ? 6 : 2, format, GATHER);
            c.channel = channel;
            c.wrap[0] = 4, c.wrap[1] = 5;
            if (format == 30) c.wrap[0] = 2;
            if (c.dimension == 2) c.offset[0] = 2, c.offset[1] = -3;
            all.push_back(c);
        }
    for (int dimension : {1, 2, 3})
        for (int format : {28, 41, 62, 98}) {
            if (format == 98 && dimension == 1) continue;
            all.push_back(plain(dimension, format, FETCH));
        }
    // One mip: the lod still says which filter.
    auto one = [&](int dimension, int how, int min, auto change) {
        c = plain(dimension, 41, how);
        c.mips = 1, c.min = min, c.mag = !min;
        change(c);
        all.push_back(c);
    };
    auto as_is = [](Case &) {};
    for (int how : {LEVEL, AUTO, BIAS, GRAD})
        for (int min : {0, 1}) one(2, how, min, as_is);
    for (int dimension : {1, 3, 6}) one(dimension, AUTO, 0, as_is);
    one(2, LODS, 0, as_is);
    // Limits that leave one filter, wherever the lod lies.
    one(2, AUTO, 0, [](Case &c) { c.least = 0.25f; });
    one(2, AUTO, 0, [](Case &c) { c.most = 0; });
    one(2, LEVEL, 0, [](Case &c) { c.compare = 2; });
    return all;
}

// With a least mip for each pixel. One channel, so that the file stays small.
static std::vector<Case> least_cases() {
    std::vector<Case> all;
    auto add = [&](int dimension, int how, int first, auto change) {
        Case c = plain(dimension, 41, how);
        c.raised = 1, c.first = first;
        change(c);
        all.push_back(c);
    };
    auto as_is = [](Case &) {};
    auto limits = [](Case &c) { c.bias = 0.7f, c.least = 1.3f, c.most = 3.6f; };
    for (int dimension : {1, 2, 3, 6}) add(dimension, dimension == 3 ? GRAD : AUTO, 0, as_is);
    for (int how : {AUTO, BIAS, GRAD}) add(2, how, 0, limits);
    for (int dimension : {2, 3, 6}) add(dimension, BIAS, 2, as_is);
    // Which mip a point is taken from, and which of two filters: these between
    // mips, as the lod WARP samples with is up to a third of a 256th too low,
    // and half way between two mips that would be the other one.
    add(2, AUTO, 0, [](Case &c) { c.min = c.mag = c.mip = 0; });
    for (int min : {1, 0}) add(2, AUTO, 0, [=](Case &c) { c.min = min, c.mag = !min; });
    for (int anisotropy : {4, 16}) add(2, anisotropy == 4 ? BIAS : GRAD, 0, [=](Case &c) { c.anisotropy = anisotropy, c.wrap[1] = 3; });
    for (int dimension : {2, 6}) add(dimension, AUTO, 0, [](Case &c) { c.compare = 2; });
    add(2, AUTO, 0, [](Case &c) { c.offset[0] = 3, c.offset[1] = -2; });
    for (int min : {0, 1}) add(2, AUTO, 0, [=](Case &c) { c.mips = 1, c.min = min, c.mag = !min; });
    return all;
}

static int texel_bytes(int format) {
    if (format == 71 || format == 72 || format == 80 || format == 81) return 8;
    if (format >= 71 && format <= 99 && !(format >= 85 && format <= 93)) return 16;
    for (const Plain &p : PLAIN)
        if (p.view == format) return p.bytes;
    exit(1);
}

static const int WIDE = 64, HIGH = 8; // pixels a case draws

struct Texel4 {
    float v[4];
};

// Four times four numbers a pixel: the place with its layer; right and the
// mip; down and what is compared with; the least mip.
static std::vector<Texel4> places(const Case &c, Random &r) {
    std::vector<Texel4> out(WIDE * HIGH * 4);
    float side[3] = {float(c.width), float(c.height), float(c.depth)};
    int axes = c.dimension == 6 ? 3 : c.dimension;
    for (int q = 0; q < WIDE * HIGH / 4; q++) {
        float first[3] = {}, by[2][3] = {};
        bool edge = r.below(2), tie = c.dimension == 6 && r.below(8) == 0;
        for (int i = 0; i < axes; i++) {
            if (c.dimension == 6) {
                first[i] = edge ? r.between(0.875f, 1.0f) : r.between(0.0f, 1.0f);
                if (r.below(2)) first[i] = -first[i];
                if (edge && r.below(3) == 0) first[i] = r.between(-1.0f, 1.0f);
                // The very edges and corners.
                if (tie && r.below(4)) first[i] = first[i] < 0 ? -1.0f : 1.0f;
            } else first[i] = r.between(-c.range, 1.0f + c.range);
        }
        for (int k = 0; k < 2; k++) {
            float reach = tie ? 0.0f : float(1 << r.below(int(c.reach) + 1)) * 0.5f;
            for (int i = 0; i < axes; i++) by[k][i] = r.between(-1.0f, 1.0f) * reach / (c.dimension == 6 ? side[0] * 0.5f : side[i]);
        }
        float layer = r.between(-1.0f, float(c.dimension == 6 ? c.layers / 6 : c.layers) + 0.5f);
        for (int lane = 0; lane < 4; lane++) {
            int x = q % (WIDE / 2) * 2 + (lane & 1), y = q / (WIDE / 2) * 2 + (lane >> 1);
            Texel4 *p = &out[(y * WIDE + x) * 4];
            for (int i = 0; i < axes; i++) {
                float at = first[i];
                if (lane & 1) at += by[0][i];
                if (lane >> 1) at += by[1][i];
                p[0].v[i] = at;
                p[1].v[i] = by[0][i], p[2].v[i] = by[1][i];
            }
            p[0].v[3] = layer;
            p[1].v[3] = r.between(-1.0f, float(c.mips) + 0.5f);
            p[2].v[3] = r.between(-0.25f, 1.25f);
            if (c.how == FETCH) {
                for (int i = 0; i < 3; i++) p[0].v[i] = float(int(r.below(uint32_t(side[i]) + 4)) - 2);
                p[0].v[3] = float(int(r.below(uint32_t(c.layers) + 2)) - 1);
                p[1].v[3] = float(int(r.below(uint32_t(c.mips) + 2)) - 1);
            }
        }
    }
    static const float ODD[] = {NAN, INFINITY, -INFINITY, 8388608.0f, 100.0f, 0.001f};
    for (size_t i = 3; c.raised && i < out.size(); i += 4) {
        uint32_t k = r.below(24);
        out[i].v[0] = k < 6 ? ODD[k] : r.between(-1.0f, float(c.mips) + 0.5f);
    }
    return out;
}

// What stands behind a sample's other words: the offset and the least mip.
static std::string offset(const Case &c) {
    if (c.dimension == 6) return c.raised ? ",p[3].x" : "";
    if (!c.raised && !(c.offset[0] | c.offset[1] | c.offset[2])) return "";
    std::string s = c.dimension == 1 ? ",int(" : c.dimension == 2 ? ",int2(" : ",int3(";
    for (int i = 0; i < c.dimension; i++) s += (i ? "," : "") + std::to_string(c.offset[i]);
    return s + (c.raised ? "),p[3].x" : ")");
}

static std::string question(const Case &c) {
    static const char *AT[] = {"", "p[0].xw", "p[0].xyw", "p[0].xyz", "", "", "p[0]"};
    static const char *ONE[] = {"", "x", "xy", "xyz", "", "", "xyz"};
    std::string at = AT[c.dimension], one = ONE[c.dimension], o = offset(c);
    switch (c.how) {
    case LEVEL:
        if (c.compare) return "return t.SampleCmpLevelZero(z," + at + ",p[2].w" + o + ");";
        return "return t.SampleLevel(s," + at + ",p[1].w" + o + ");";
    case AUTO: return c.compare ? "return t.SampleCmp(z," + at + ",p[2].w" + o + ");" : "return t.Sample(s," + at + o + ");";
    case BIAS: return "return t.SampleBias(s," + at + ",p[1].w" + o + ");";
    case GRAD: return "return t.SampleGrad(s," + at + ",p[1]." + one + ",p[2]." + one + o + ");";
    case LODS: return "return float4(t.CalculateLevelOfDetail(s,p[0]." + one + "),t.CalculateLevelOfDetailUnclamped(s,p[0]." + one + "),0,0);";
    case GATHER: {
        static const char *CHANNEL[] = {"Red", "Green", "Blue", "Alpha"};
        if (c.compare) return "return t.GatherCmp(z," + at + ",p[2].w" + o + ");";
        return std::string("return t.Gather") + CHANNEL[c.channel] + "(s," + at + o + ");";
    }
    default:
        return c.dimension == 1 ? "return t.Load(int3(p[0].xw,p[1].w));" : c.dimension == 2 ? "return t.Load(int4(p[0].xyw,p[1].w));" : "return t.Load(int4(p[0].xyz,p[1].w));";
    }
}

static ID3D11ShaderResourceView *content(Warp &w, const Case &c, Random &r) {
    int bytes = texel_bytes(c.format), side = c.format >= 71 && c.format <= 99 && !(c.format >= 85 && c.format <= 93) ? 4 : 1;
    std::vector<Bytes> parts;
    std::vector<D3D11_SUBRESOURCE_DATA> init;
    for (int layer = 0; layer < c.layers; layer++)
        for (int mip = 0; mip < c.mips; mip++) {
            int x = (std::max(c.width >> mip, 1) + side - 1) / side, y = (std::max(c.height >> mip, 1) + side - 1) / side, z = std::max(c.depth >> mip, 1);
            Bytes data(size_t(x) * y * z * bytes);
            for (size_t at = 0; at + 1 < data.size() || at < data.size(); at += 4) {
                uint32_t v = r.word();
                float f = float(v >> 16) / 65536.0f;
                if (c.format == 2 || c.format == 16 || c.format == 41) memcpy(&v, &f, 4);
                if (c.format == 10 || c.format == 54) v &= 0x3bff3bff; // halves below 1
                if (c.format == 26) v &= ~0x08020040u; // no infinity, which a share of 0 makes NaN
                memcpy(&data[at], &v, std::min<size_t>(4, data.size() - at));
            }
            parts.push_back(std::move(data));
            init.push_back({nullptr, UINT(x * bytes), UINT(x * y * bytes)});
        }
    for (size_t i = 0; i < parts.size(); i++) init[i].pSysMem = parts[i].data();
    DXGI_FORMAT f = DXGI_FORMAT(c.format);
    UINT mips = UINT(c.mips), layers = UINT(c.layers), first = UINT(c.first), bind = D3D11_BIND_SHADER_RESOURCE;
    D3D11_SHADER_RESOURCE_VIEW_DESC v = {};
    v.Format = f;
    ID3D11Resource *resource = nullptr;
    if (c.dimension == 1) {
        D3D11_TEXTURE1D_DESC d = {UINT(c.width), mips, layers, f, D3D11_USAGE_DEFAULT, bind, 0, 0};
        need(w.device->CreateTexture1D(&d, init.data(), reinterpret_cast<ID3D11Texture1D **>(&resource)), "line");
        v.ViewDimension = D3D11_SRV_DIMENSION_TEXTURE1DARRAY;
        v.Texture1DArray = {first, mips - first, 0, layers};
    } else if (c.dimension == 3) {
        D3D11_TEXTURE3D_DESC d = {UINT(c.width), UINT(c.height), UINT(c.depth), mips, f, D3D11_USAGE_DEFAULT, bind, 0, 0};
        need(w.device->CreateTexture3D(&d, init.data(), reinterpret_cast<ID3D11Texture3D **>(&resource)), "texture with depth");
        v.ViewDimension = D3D11_SRV_DIMENSION_TEXTURE3D;
        v.Texture3D = {first, mips - first};
    } else {
        D3D11_TEXTURE2D_DESC d = {UINT(c.width), UINT(c.height), mips, layers, f, {1, 0}, D3D11_USAGE_DEFAULT, bind, 0, c.dimension == 6 ? UINT(D3D11_RESOURCE_MISC_TEXTURECUBE) : 0};
        need(w.device->CreateTexture2D(&d, init.data(), reinterpret_cast<ID3D11Texture2D **>(&resource)), "flat texture");
        if (c.dimension == 6) {
            v.ViewDimension = D3D11_SRV_DIMENSION_TEXTURECUBEARRAY;
            v.TextureCubeArray = {first, mips - first, 0, layers / 6};
        } else {
            v.ViewDimension = D3D11_SRV_DIMENSION_TEXTURE2DARRAY;
            v.Texture2DArray = {first, mips - first, 0, layers};
        }
    }
    ID3D11ShaderResourceView *view;
    need(w.device->CreateShaderResourceView(resource, &v, &view), "texture view");
    resource->Release();
    return view;
}

// Each case's description and what WARP answers, as floats or halves; of cases
// with a least mip only red.
static void samples(Warp &w, Record &to, const std::vector<Case> &all, uint64_t seed) {
    static const char *TYPE[] = {"", "Texture1DArray", "Texture2DArray", "Texture3D", "", "", "TextureCubeArray"};
    ID3DBlob *code = w.compile("float4 main(uint i:SV_VertexID):SV_Position{return float4(i==1?3:-1,i==2?-3:1,0,1);}", "vs_5_0");
    ID3D11VertexShader *vertex;
    need(w.device->CreateVertexShader(code->GetBufferPointer(), code->GetBufferSize(), nullptr, &vertex), "vertex shader");
    for (size_t i = 0; i < all.size(); i++) {
        const Case &c = all[i];
        Random r(seed + i);
        bool whole = c.format == 30 || c.format == 62;
        ID3D11ShaderResourceView *views[2] = {content(w, c, r), nullptr};
        std::vector<Texel4> p = places(c, r);
        views[1] = w.input(p.data(), uint32_t(p.size()), 16);
        D3D11_SAMPLER_DESC d = {};
        d.Filter = D3D11_FILTER(c.anisotropy > 1 ? 0x55 : c.min << 4 | c.mag << 2 | c.mip);
        if (c.compare) d.Filter = D3D11_FILTER(d.Filter | 0x80);
        d.AddressU = D3D11_TEXTURE_ADDRESS_MODE(c.wrap[0]), d.AddressV = D3D11_TEXTURE_ADDRESS_MODE(c.wrap[1]), d.AddressW = D3D11_TEXTURE_ADDRESS_MODE(c.wrap[2]);
        d.MipLODBias = c.bias, d.MaxAnisotropy = UINT(c.anisotropy);
        d.ComparisonFunc = D3D11_COMPARISON_FUNC(c.compare ? c.compare : 1);
        memcpy(d.BorderColor, c.border, sizeof c.border);
        d.MinLOD = c.least, d.MaxLOD = c.most;
        ID3D11SamplerState *sampler;
        need(w.device->CreateSamplerState(&d, &sampler), "sampler");
        std::string text = std::string(TYPE[c.dimension]) + "<" + (whole ? "uint4" : "float4") + "> t:register(t0);StructuredBuffer<float4> v:register(t1);"
            "SamplerState s:register(s0);SamplerComparisonState z:register(s0);float4 main(float4 at:SV_Position):SV_Target{uint i=(uint(at.y)*" + std::to_string(WIDE) +
            "+uint(at.x))*4;float4 p[4]={v[i],v[i+1],v[i+2],v[i+3]};" + question(c) + "}";
        code = w.compile(text, "ps_5_0");
        ID3D11PixelShader *pixel;
        need(w.device->CreatePixelShader(code->GetBufferPointer(), code->GetBufferSize(), nullptr, &pixel), "pixel shader");
        D3D11_TEXTURE2D_DESC td = {WIDE, HIGH, 1, 1, DXGI_FORMAT_R32G32B32A32_FLOAT, {1, 0}, D3D11_USAGE_DEFAULT, D3D11_BIND_RENDER_TARGET, 0, 0};
        ID3D11Texture2D *x;
        need(w.device->CreateTexture2D(&td, nullptr, &x), "target");
        ID3D11RenderTargetView *target, *none = nullptr;
        need(w.device->CreateRenderTargetView(x, nullptr, &target), "target view");
        D3D11_VIEWPORT port = {0, 0, WIDE, HIGH, 0, 1};
        w.context->OMSetRenderTargets(1, &target, nullptr);
        w.context->OMSetDepthStencilState(nullptr, 0);
        w.context->RSSetViewports(1, &port);
        w.context->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        w.context->VSSetShader(vertex, nullptr, 0);
        w.context->PSSetShader(pixel, nullptr, 0);
        w.context->PSSetShaderResources(0, 2, views);
        w.context->PSSetSamplers(0, 1, &sampler);
        w.context->Draw(3, 0);
        w.context->OMSetRenderTargets(1, &none, nullptr);
        Bytes out = w.read(x, WIDE * 16, HIGH);
        if (c.raised) {
            for (size_t k = 0; k < out.size() / 16; k++) memmove(&out[k * 4], &out[k * 16], 4);
            out.resize(out.size() / 4);
        }
        std::string name = std::to_string(i);
        to.put("case " + name, &c, c.raised ? sizeof c : offsetof(Case, raised));
        if (dump) to.put("values " + name, out.data(), out.size());
        else {
            std::vector<uint16_t> halves;
            for (size_t k = 0; k < out.size() / 4; k++) halves.push_back(half(reinterpret_cast<float *>(out.data())[k]));
            to.put("values " + name, halves.data(), halves.size() * 2);
        }
        x->Release(), target->Release(), views[0]->Release(), views[1]->Release(), sampler->Release(), pixel->Release();
    }
}

int main(int argc, char **argv) {
    if (argc != 3 || (strcmp(argv[1], "record") && strcmp(argv[1], "dump"))) {
        fprintf(stderr, "warp record|dump <folder>\n");
        return 2;
    }
    dump = !strcmp(argv[1], "dump");
    std::string folder = argv[2];
    Warp w;
    {
        Record to(folder + "/texels.bin");
        loads(w, to);
        stores(w, to);
        depths(w, to);
    }
    {
        Record to(folder + "/blocks.bin");
        blocks(w, to);
    }
    {
        Record to(folder + "/samples.bin");
        samples(w, to, cases(), 3000);
    }
    {
        Record to(folder + "/least.bin");
        samples(w, to, least_cases(), 5000);
    }
}
