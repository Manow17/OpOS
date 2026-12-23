// Draws the scenes of opos-gpuscenes with Direct3D 11 on WARP, Windows's
// software GPU: no window, and never the PC's card.
//
//   warp <folder of the .hlsl files> <folder> <end> [<part> <parts> [dirty]]
//
// reads every <name>.scene in the folder, which gpu/scenes/src/record.rs
// wrote, and leaves its picture as <name>.<end>, tight rows. With parts it
// only does its share, so that several can run side by side; with `dirty`
// new textures are full of junk, which no picture may show. `cargo xtask
// warp` builds and runs it.
//
// Direct3D 11 is not the layer. What it lacks is done by hand here, beside
// a comment that begins with "By hand"; view extra, sizes of points, alpha
// to coverage and 64-bit numbers are in the .hlsl files.
#include <windows.h>
#include <d3d11_1.h>
#include <d3d11sdklayers.h>
#include <d3d11shader.h>
#include <d3dcompiler.h>

#include <algorithm>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <deque>
#include <filesystem>
#include <fstream>
#include <iterator>
#include <map>
#include <stdexcept>
#include <string>
#include <vector>

typedef std::vector<uint8_t> Bytes;
typedef uint64_t u64;
using std::string;
using std::vector;

template <class T> class Ptr {
    T *p = nullptr;

public:
    Ptr() {}
    Ptr(const Ptr &o) : p(o.p) {
        if (p) p->AddRef();
    }
    Ptr &operator=(Ptr o) {
        std::swap(p, o.p);
        return *this;
    }
    ~Ptr() {
        if (p) p->Release();
    }
    T **put() {
        *this = Ptr();
        return &p;
    }
    T *operator->() const { return p; }
    T *get() const { return p; }
};

static void need(HRESULT hr, const string &what) {
    char text[16];
    snprintf(text, sizeof text, "%08lx", hr);
    if (FAILED(hr)) throw std::runtime_error(what + ": " + text);
}

static string slurp(const std::filesystem::path &path) {
    std::ifstream f(path, std::ios::binary);
    if (!f) throw std::runtime_error("cannot read " + path.string());
    return string(std::istreambuf_iterator<char>(f), {});
}

// ------------------------------------------------------------- text ----

// The words of a scene, one after another.
struct Reader {
    string text;
    size_t at = 0;

    string word() {
        while (at < text.size() && isspace(uint8_t(text[at]))) at++;
        size_t from = at;
        while (at < text.size() && !isspace(uint8_t(text[at]))) at++;
        return text.substr(from, at - from);
    }
    u64 number() { return strtoull(word().c_str(), nullptr, 10); }
    int whole() { return atoi(word().c_str()); }
    float real() {
        uint32_t bits = uint32_t(number());
        float f;
        memcpy(&f, &bits, 4);
        return f;
    }
    // Whether the next word is "-", which is then read.
    bool none() {
        size_t was = at;
        if (word() == "-") return true;
        at = was;
        return false;
    }
};

// ----------------------------------------------- what a scene names ----

struct Memory {
    u64 size;
    Ptr<ID3D11Buffer> buffer;
};
struct Range {
    bool there = false;
    u64 memory = 0, offset = 0, size = 0;
};
enum Dimension { D1, D2, D3, CUBE };
struct Texture {
    int dimension;
    DXGI_FORMAT format;
    UINT width, height, depth, layers, mips, samples, usage;
    Ptr<ID3D11Resource> r;
};
struct View {
    enum { NONE, NOTHING, BUFFER, TEXTURE } kind = NONE;
    Range buffer, counter;
    UINT stride = 0;
    DXGI_FORMAT format = DXGI_FORMAT_UNKNOWN;
    bool write = false;
    int texture = 0, dimension = 0;
    UINT mip = 0, mips = 0, layer = 0, layers = 0;
    UINT swizzle[4] = {0, 1, 2, 3};
};
struct Part {
    int texture;
    UINT mip, layer, plane;
};
struct Attachment {
    bool there = false;
    Part part;
    DXGI_FORMAT format;
    UINT layers;
};
struct Area {
    UINT x0, y0, z0, x1, y1, z1;
};
struct Shader {
    char stage;
    Ptr<ID3DBlob> code;
    Ptr<ID3D11DeviceChild> made;
    vector<D3D11_SHADER_INPUT_BIND_DESC> reads;
};
struct Pipeline {
    bool compute;
    string name; // of the compute shader
    Shader *vertex = nullptr, *points = nullptr, *pixel = nullptr, *shader = nullptr;
    int topology;
    UINT samples, mask;
    vector<D3D11_INPUT_ELEMENT_DESC> elements;
    vector<DXGI_FORMAT> targets;
    Ptr<ID3D11InputLayout> layout;
    Ptr<ID3D11BlendState1> blend;
    Ptr<ID3D11RasterizerState> raster;
    Ptr<ID3D11DepthStencilState> depth;
    bool writes_depth, writes_stencil, reads_depth;
};
struct Stream {
    Range at;
    UINT stride = 0;
};

// The format whose memory may be seen as any of its family.
static DXGI_FORMAT family(DXGI_FORMAT f) {
    static const int all[][2] = {{2, 4}, {6, 8}, {10, 14}, {16, 18}, {20, 22}, {24, 25}, {28, 32}, {34, 38}, {40, 43}, {45, 47}, {49, 52}, {54, 59}, {61, 64},
        {71, 72}, {74, 75}, {77, 78}, {80, 81}, {83, 84}, {95, 96}, {98, 99}};
    for (auto &r : all)
        if (int(f) >= r[0] && int(f) <= r[1]) return DXGI_FORMAT(r[0] - 1);
    if (f == 87 || f == 91) return DXGI_FORMAT_B8G8R8A8_TYPELESS;
    if (f == 88 || f == 93) return DXGI_FORMAT_B8G8R8X8_TYPELESS;
    return f;
}
static UINT block(DXGI_FORMAT f) { return (f >= 70 && f <= 84) || (f >= 94 && f <= 99) ? 4 : 1; }
static bool signed_format(DXGI_FORMAT f) {
    for (int with : {4, 8, 14, 18, 32, 38, 43, 52, 59, 64})
        if (int(f) == with) return true;
    return false;
}
// Of a texel, or a block; of depth with its stencil.
static UINT texel(DXGI_FORMAT f) {
    switch (family(f)) {
    case 1: case 73: case 76: case 82: case 94: case 97: return 16;
    case 5: return 12;
    case 9: case 15: case 19: case 70: case 79: return 8;
    case 48: case 53: case 85: case 86: case 115: return 2;
    case 60: case 65: return 1;
    default: return 4;
    }
}

// ----------------------------------------------------------- device ----

struct Device {
    Ptr<ID3D11Device> plain;
    Ptr<ID3D11Device1> d;
    Ptr<ID3D11DeviceContext> first;
    Ptr<ID3D11DeviceContext1> c;
    Ptr<ID3D11InfoQueue> said;
    bool dirty = false; // whether new textures are full of junk
    std::filesystem::path folder;
    std::map<string, Shader> shaders;

    Device(const char *folder) : folder(folder) {
        D3D_FEATURE_LEVEL want = D3D_FEATURE_LEVEL_11_1, got;
        auto create = [&](UINT flags) { return D3D11CreateDevice(nullptr, D3D_DRIVER_TYPE_WARP, nullptr, flags, &want, 1, D3D11_SDK_VERSION, plain.put(), &got, first.put()); };
        // Direct3D 11 drops what it does not like without a word. Where
        // Windows has its debug layer (an optional part), that says so.
        if (FAILED(create(D3D11_CREATE_DEVICE_DEBUG))) need(create(0), "WARP");
        if (SUCCEEDED(plain->QueryInterface(IID_ID3D11InfoQueue, reinterpret_cast<void **>(said.put())))) said->SetMessageCountLimit(UINT64(-1));
        // Two that scenes mean: a second colour that only blending reads, and
        // unsigned numbers for a signed target, whose bits stay as they are.
        D3D11_MESSAGE_ID meant[] = {D3D11_MESSAGE_ID_DEVICE_DRAW_RENDERTARGETVIEW_NOT_SET, D3D11_MESSAGE_ID_DEVICE_DRAW_PS_OUTPUT_TYPE_MISMATCH};
        D3D11_INFO_QUEUE_FILTER filter = {};
        filter.DenyList.NumIDs = 2;
        filter.DenyList.pIDList = meant;
        if (said.get()) need(said->AddStorageFilterEntries(&filter), "a filter");
        need(plain->QueryInterface(__uuidof(ID3D11Device1), reinterpret_cast<void **>(d.put())), "ID3D11Device1");
        need(first->QueryInterface(__uuidof(ID3D11DeviceContext1), reinterpret_cast<void **>(c.put())), "ID3D11DeviceContext1");
    }

    // What the debug layer has against the last scene.
    string complaints() {
        string all;
        if (!said.get()) return all;
        for (UINT64 n = 0; n < said->GetNumStoredMessages(); n++) {
            SIZE_T size = 0;
            said->GetMessage(n, nullptr, &size);
            Bytes room(size);
            auto *m = reinterpret_cast<D3D11_MESSAGE *>(room.data());
            said->GetMessage(n, m, &size);
            if (m->Severity <= D3D11_MESSAGE_SEVERITY_WARNING && all.find(m->pDescription) == string::npos) all += string("\n  ") + m->pDescription;
        }
        said->ClearStoredMessages();
        return all;
    }

    Shader *shader(const string &name) {
        auto known = shaders.find(name);
        if (known != shaders.end()) return &known->second;
        bool points = name == "v_points_gs";
        char stage = points ? 'g' : name[0];
        const char *file = name[0] == 'v' ? "vertex.hlsl" : name[0] == 'p' ? "pixel.hlsl" : "compute.hlsl";
        string text = slurp(folder / "common.hlsl") + "#line 1 \"" + file + "\"\n" + slurp(folder / file);
        string profile = string(1, stage) + "s_5_0";
        Shader s;
        s.stage = stage;
        Ptr<ID3DBlob> errors;
        HRESULT hr = D3DCompile(text.data(), text.size(), "common.hlsl", nullptr, nullptr, name.c_str(), profile.c_str(), D3DCOMPILE_IEEE_STRICTNESS, 0, s.code.put(), errors.put());
        if (FAILED(hr)) throw std::runtime_error(name + ":\n" + (errors.get() ? static_cast<char *>(errors->GetBufferPointer()) : "does not compile"));
        const void *code = s.code->GetBufferPointer();
        size_t size = s.code->GetBufferSize();
        auto to = [&](auto **p) { *p = nullptr; return p; };
        if (stage == 'v') {
            ID3D11VertexShader *p;
            need(d->CreateVertexShader(code, size, nullptr, to(&p)), name);
            *s.made.put() = p;
        } else if (stage == 'p') {
            ID3D11PixelShader *p;
            need(d->CreatePixelShader(code, size, nullptr, to(&p)), name);
            *s.made.put() = p;
        } else if (stage == 'g') {
            ID3D11GeometryShader *p;
            need(d->CreateGeometryShader(code, size, nullptr, to(&p)), name);
            *s.made.put() = p;
        } else {
            ID3D11ComputeShader *p;
            need(d->CreateComputeShader(code, size, nullptr, to(&p)), name);
            *s.made.put() = p;
        }
        Ptr<ID3D11ShaderReflection> about;
        need(D3DReflect(code, size, IID_ID3D11ShaderReflection, reinterpret_cast<void **>(about.put())), name);
        D3D11_SHADER_DESC desc;
        need(about->GetDesc(&desc), name);
        for (UINT n = 0; n < desc.BoundResources; n++) {
            D3D11_SHADER_INPUT_BIND_DESC b;
            need(about->GetResourceBindingDesc(n, &b), name);
            s.reads.push_back(b);
        }
        return &(shaders[name] = s);
    }

    Ptr<ID3D11Buffer> buffer(UINT size, UINT bind, UINT misc, UINT stride = 0, const void *data = nullptr) {
        D3D11_BUFFER_DESC desc = {size, D3D11_USAGE_DEFAULT, bind, 0, misc, stride};
        D3D11_SUBRESOURCE_DATA init = {data, 0, 0};
        Ptr<ID3D11Buffer> b;
        need(d->CreateBuffer(&desc, data ? &init : nullptr, b.put()), "a buffer");
        return b;
    }
};

// ------------------------------------------------------------ scene ----

const UINT SLOTS = 64; // of UAVs

struct Scene {
    Device &on;
    ID3D11DeviceContext1 *c;
    ID3D11Device1 *d;
    Reader in;
    std::map<u64, Memory> memory;
    std::deque<Texture> textures;
    std::map<std::pair<u64, int>, View> views;
    std::map<std::pair<u64, int>, Ptr<ID3D11SamplerState>> samplers;
    std::deque<Pipeline> pipelines; // which stay where they are

    // What is set.
    Pipeline *graphics = nullptr, *compute = nullptr;
    u64 heap = 0, sampler_heap = 0;
    uint32_t root[2][80] = {};
    Stream vertices[32];
    Range indices;
    bool wide = false;
    vector<D3D11_VIEWPORT> viewports;
    vector<D3D11_RECT> scissors;
    float constant[4] = {};
    UINT reference = 0;
    vector<Attachment> color;
    Attachment depth;
    bool held = false; // by a predicate
    std::map<std::pair<u64, u64>, Ptr<ID3D11Query>> queries;
    // Structured views are copies: what goes back after a draw.
    struct Back {
        Ptr<ID3D11Buffer> from;
        Ptr<ID3D11UnorderedAccessView> view;
        Range to, counter;
    };
    vector<Back> backs;
    vector<std::pair<View, View>> stands;
    u64 own_heap = 1; // no heap's address
    Bytes picture;

    Scene(Device &on, string text) : on(on), c(on.c.get()), d(on.d.get()), in{std::move(text)} {}

    // ---------------------------------------------------- memory ----

    Bytes load(const Range &r) {
        Bytes out(r.size);
        D3D11_BUFFER_DESC desc = {UINT(r.size + 15) / 16 * 16, D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ, 0, 0};
        Ptr<ID3D11Buffer> s;
        need(d->CreateBuffer(&desc, nullptr, s.put()), "a staging buffer");
        D3D11_BOX box = {UINT(r.offset), 0, 0, UINT(r.offset + r.size), 1, 1};
        c->CopySubresourceRegion(s.get(), 0, 0, 0, 0, memory.at(r.memory).buffer.get(), 0, &box);
        D3D11_MAPPED_SUBRESOURCE m;
        need(c->Map(s.get(), 0, D3D11_MAP_READ, 0, &m), "map");
        memcpy(out.data(), m.pData, out.size());
        c->Unmap(s.get(), 0);
        return out;
    }
    void store(const Range &r, const void *data) {
        D3D11_BOX box = {UINT(r.offset), 0, 0, UINT(r.offset + r.size), 1, 1};
        c->UpdateSubresource(memory.at(r.memory).buffer.get(), 0, &box, data, 0, 0);
    }
    void move(const Range &from, const Range &to) {
        D3D11_BOX box = {UINT(from.offset), 0, 0, UINT(from.offset + from.size), 1, 1};
        c->CopySubresourceRegion(memory.at(to.memory).buffer.get(), 0, UINT(to.offset), 0, 0, memory.at(from.memory).buffer.get(), 0, &box);
    }
    Range at(u64 address) {
        auto next = memory.upper_bound(address);
        if (next == memory.begin()) return {};
        --next;
        if (address - next->first >= next->second.size) return {};
        return {true, next->first, address - next->first, next->second.size - (address - next->first)};
    }
    static uint32_t word(const Bytes &b, size_t n) {
        uint32_t w;
        memcpy(&w, &b.at(n * 4 + 3) - 3, 4);
        return w;
    }

    // -------------------------------------------------- textures ----

    // One part of a texture where the program sees it, as a whole: depth and
    // stencil cannot be copied in pieces.
    struct Mapped {
        Ptr<ID3D11Resource> staging;
        UINT part;
        D3D11_MAPPED_SUBRESOURCE m;
    };
    Mapped map(const Part &p) {
        Texture &t = textures.at(p.texture);
        Mapped out;
        make(t, out.staging, true);
        out.part = p.mip + p.layer * t.mips;
        c->CopySubresourceRegion(out.staging.get(), out.part, 0, 0, 0, t.r.get(), out.part, nullptr);
        need(c->Map(out.staging.get(), out.part, D3D11_MAP_READ_WRITE, 0, &out.m), "map a texture");
        return out;
    }
    void unmap(const Part &p, Mapped &m, bool changed) {
        c->Unmap(m.staging.get(), m.part);
        if (changed) c->CopySubresourceRegion(textures.at(p.texture).r.get(), m.part, 0, 0, 0, m.staging.get(), m.part, nullptr);
    }
    void make(const Texture &t, Ptr<ID3D11Resource> &out, bool staging) {
        UINT bind = staging ? 0 : (t.usage & 1 ? D3D11_BIND_SHADER_RESOURCE : 0) | (t.usage & 2 ? D3D11_BIND_UNORDERED_ACCESS : 0) | (t.usage & 4 ? D3D11_BIND_RENDER_TARGET : 0) |
            (t.usage & 8 ? D3D11_BIND_DEPTH_STENCIL : 0);
        UINT cpu = staging ? D3D11_CPU_ACCESS_READ | D3D11_CPU_ACCESS_WRITE : 0;
        D3D11_USAGE usage = staging ? D3D11_USAGE_STAGING : D3D11_USAGE_DEFAULT;
        DXGI_FORMAT format = family(t.format);
        HRESULT hr;
        if (t.dimension == D1) {
            D3D11_TEXTURE1D_DESC desc = {t.width, t.mips, t.layers, format, usage, bind, cpu, 0};
            ID3D11Texture1D *p = nullptr;
            hr = d->CreateTexture1D(&desc, nullptr, &p);
            *out.put() = p;
        } else if (t.dimension == D3) {
            D3D11_TEXTURE3D_DESC desc = {t.width, t.height, t.depth, t.mips, format, usage, bind, cpu, 0};
            ID3D11Texture3D *p = nullptr;
            hr = d->CreateTexture3D(&desc, nullptr, &p);
            *out.put() = p;
        } else {
            UINT misc = t.dimension == CUBE && !staging ? D3D11_RESOURCE_MISC_TEXTURECUBE : 0;
            D3D11_TEXTURE2D_DESC desc = {t.width, t.height, t.mips, t.layers, format, {t.samples, 0}, usage, bind, cpu, misc};
            ID3D11Texture2D *p = nullptr;
            hr = d->CreateTexture2D(&desc, nullptr, &p);
            *out.put() = p;
        }
        need(hr, "a texture of format " + std::to_string(t.format));
    }

    // Rows of an area, as they lie on both sides of a copy.
    struct Rows {
        uint8_t *data;
        size_t row, slice;
        UINT step; // from texel to texel
    };
    static void copy(const Rows &from, const Rows &to, UINT bytes, UINT columns, UINT rows, UINT slices) {
        for (UINT z = 0; z < slices; z++)
            for (UINT y = 0; y < rows; y++)
                for (UINT x = 0; x < columns; x++)
                    memcpy(to.data + z * to.slice + y * to.row + x * size_t(to.step), from.data + z * from.slice + y * from.row + x * size_t(from.step), bytes);
    }
    // What of a texel one plane has: the first byte and how many.
    static std::pair<UINT, UINT> plane(DXGI_FORMAT f, UINT plane) {
        bool small = family(f) == DXGI_FORMAT_R24G8_TYPELESS, large = family(f) == DXGI_FORMAT_R32G8X24_TYPELESS;
        if (plane) return {small ? 3 : 4, 1};
        return {0, small ? 3 : large ? 4 : texel(f)};
    }
    Rows rows(Mapped &m, const Part &p, UINT x, UINT y, UINT z) {
        DXGI_FORMAT f = textures.at(p.texture).format;
        UINT b = block(f);
        uint8_t *data = static_cast<uint8_t *>(m.m.pData) + z * size_t(m.m.DepthPitch) + y / b * size_t(m.m.RowPitch) + x / b * size_t(texel(f)) + plane(f, p.plane).first;
        return {data, m.m.RowPitch, m.m.DepthPitch, texel(f)};
    }
    // In a buffer, depth takes four bytes and stencil one.
    void linear(const Part &p, const Area &a, const Range &r, UINT row, UINT slice, bool up) {
        DXGI_FORMAT f = textures.at(p.texture).format;
        UINT b = block(f), bytes = plane(f, p.plane).second;
        bool stencil = family(f) == DXGI_FORMAT_R24G8_TYPELESS || family(f) == DXGI_FORMAT_R32G8X24_TYPELESS;
        Bytes data = load(r);
        Rows there = {data.data(), row, slice, stencil ? (p.plane ? 1 : 4) : texel(f)};
        Mapped m = map(p);
        Rows here = rows(m, p, a.x0, a.y0, a.z0);
        UINT columns = (a.x1 - a.x0 + b - 1) / b, lines = (a.y1 - a.y0 + b - 1) / b;
        copy(up ? there : here, up ? here : there, bytes, columns, lines, a.z1 - a.z0);
        unmap(p, m, up);
        if (!up) store(r, data.data());
    }
    void copy_texture(const Part &from, const Area &a, const Part &to, UINT x, UINT y, UINT z) {
        Texture &t = textures.at(from.texture);
        if (t.samples > 1) {
            c->CopySubresourceRegion(textures.at(to.texture).r.get(), to.mip + to.layer * textures.at(to.texture).mips, 0, 0, 0, t.r.get(), from.mip + from.layer * t.mips, nullptr);
            return;
        }
        UINT b = block(t.format);
        Mapped m = map(from), n = map(to);
        copy(rows(m, from, a.x0, a.y0, a.z0), rows(n, to, x, y, z), plane(t.format, from.plane).second, (a.x1 - a.x0 + b - 1) / b, (a.y1 - a.y0 + b - 1) / b, a.z1 - a.z0);
        unmap(from, m, false);
        unmap(to, n, true);
    }

    // ----------------------------------------------------- views ----

    Ptr<ID3D11RenderTargetView> target(const Attachment &a) {
        Ptr<ID3D11RenderTargetView> v;
        if (!a.there) return v;
        Texture &t = textures.at(a.part.texture);
        D3D11_RENDER_TARGET_VIEW_DESC desc = {};
        desc.Format = a.format;
        if (t.samples > 1) {
            desc.ViewDimension = D3D11_RTV_DIMENSION_TEXTURE2DMSARRAY;
            desc.Texture2DMSArray = {a.part.layer, a.layers};
        } else if (t.dimension == D3) {
            desc.ViewDimension = D3D11_RTV_DIMENSION_TEXTURE3D;
            desc.Texture3D = {a.part.mip, a.part.layer, a.layers};
        } else if (t.dimension == D1) {
            desc.ViewDimension = D3D11_RTV_DIMENSION_TEXTURE1DARRAY;
            desc.Texture1DArray = {a.part.mip, a.part.layer, a.layers};
        } else {
            desc.ViewDimension = D3D11_RTV_DIMENSION_TEXTURE2DARRAY;
            desc.Texture2DArray = {a.part.mip, a.part.layer, a.layers};
        }
        need(d->CreateRenderTargetView(t.r.get(), &desc, v.put()), "a target of format " + std::to_string(a.format));
        return v;
    }
    Ptr<ID3D11DepthStencilView> depth_target(const Attachment &a, UINT flags) {
        Ptr<ID3D11DepthStencilView> v;
        if (!a.there) return v;
        Texture &t = textures.at(a.part.texture);
        D3D11_DEPTH_STENCIL_VIEW_DESC desc = {};
        desc.Format = a.format;
        desc.Flags = flags;
        if (t.samples > 1) {
            desc.ViewDimension = D3D11_DSV_DIMENSION_TEXTURE2DMSARRAY;
            desc.Texture2DMSArray = {a.part.layer, a.layers};
        } else {
            desc.ViewDimension = D3D11_DSV_DIMENSION_TEXTURE2DARRAY;
            desc.Texture2DArray = {a.part.mip, a.part.layer, a.layers};
        }
        need(d->CreateDepthStencilView(t.r.get(), &desc, v.put()), "depth of format " + std::to_string(a.format));
        return v;
    }
    Ptr<ID3D11ShaderResourceView> raw_input(const Range &r) {
        D3D11_SHADER_RESOURCE_VIEW_DESC desc = {};
        desc.Format = DXGI_FORMAT_R32_TYPELESS;
        desc.ViewDimension = D3D11_SRV_DIMENSION_BUFFEREX;
        desc.BufferEx = {UINT(r.offset / 4), UINT(r.size / 4), D3D11_BUFFEREX_SRV_FLAG_RAW};
        Ptr<ID3D11ShaderResourceView> v;
        need(d->CreateShaderResourceView(memory.at(r.memory).buffer.get(), &desc, v.put()), "a raw view");
        return v;
    }
    Ptr<ID3D11UnorderedAccessView> raw_output(const Range &r) {
        D3D11_UNORDERED_ACCESS_VIEW_DESC desc = {};
        desc.Format = DXGI_FORMAT_R32_TYPELESS;
        desc.ViewDimension = D3D11_UAV_DIMENSION_BUFFER;
        desc.Buffer = {UINT(r.offset / 4), UINT(r.size / 4), D3D11_BUFFER_UAV_FLAG_RAW};
        Ptr<ID3D11UnorderedAccessView> v;
        need(d->CreateUnorderedAccessView(memory.at(r.memory).buffer.get(), &desc, v.put()), "a raw view to write");
        return v;
    }
    // By hand: a buffer that has raw views may have no structured ones.
    Ptr<ID3D11Buffer> structured(const View &v, UINT bind) {
        Ptr<ID3D11Buffer> b = on.buffer(UINT(v.buffer.size), bind, D3D11_RESOURCE_MISC_BUFFER_STRUCTURED, v.stride);
        D3D11_BOX box = {UINT(v.buffer.offset), 0, 0, UINT(v.buffer.offset + v.buffer.size), 1, 1};
        c->CopySubresourceRegion(b.get(), 0, 0, 0, 0, memory.at(v.buffer.memory).buffer.get(), 0, &box);
        return b;
    }
    // A view as the shader wants to see it.
    Ptr<ID3D11ShaderResourceView> input(const View &v, D3D_SRV_DIMENSION as) {
        Ptr<ID3D11ShaderResourceView> out;
        if (v.kind != View::BUFFER && v.kind != View::TEXTURE) return out;
        D3D11_SHADER_RESOURCE_VIEW_DESC desc = {};
        desc.Format = v.format;
        ID3D11Resource *r;
        Ptr<ID3D11Buffer> copy;
        if (v.kind == View::BUFFER) {
            if (v.stride) {
                copy = structured(v, D3D11_BIND_SHADER_RESOURCE);
                need(d->CreateShaderResourceView(copy.get(), nullptr, out.put()), "a structured view");
                return out;
            }
            if (v.format == DXGI_FORMAT_UNKNOWN) return raw_input(v.buffer);
            UINT bytes = texel(v.format);
            desc.ViewDimension = D3D11_SRV_DIMENSION_BUFFER;
            desc.Buffer.FirstElement = UINT(v.buffer.offset / bytes);
            desc.Buffer.NumElements = UINT(v.buffer.size / bytes);
            r = memory.at(v.buffer.memory).buffer.get();
            if (bytes == 12) {
                // By hand: a buffer that shaders may write has no such view.
                copy = on.buffer(UINT(v.buffer.size), D3D11_BIND_SHADER_RESOURCE, 0);
                D3D11_BOX box = {UINT(v.buffer.offset), 0, 0, UINT(v.buffer.offset + v.buffer.size), 1, 1};
                c->CopySubresourceRegion(copy.get(), 0, 0, 0, 0, r, 0, &box);
                desc.Buffer.FirstElement = 0;
                r = copy.get();
            }
        } else {
            desc.ViewDimension = as;
            r = textures.at(v.texture).r.get();
            switch (as) {
            case D3D_SRV_DIMENSION_TEXTURE1D: desc.Texture1D = {v.mip, v.mips}; break;
            case D3D_SRV_DIMENSION_TEXTURE1DARRAY: desc.Texture1DArray = {v.mip, v.mips, v.layer, v.layers}; break;
            case D3D_SRV_DIMENSION_TEXTURE2D: desc.Texture2D = {v.mip, v.mips}; break;
            case D3D_SRV_DIMENSION_TEXTURE2DARRAY: desc.Texture2DArray = {v.mip, v.mips, v.layer, v.layers}; break;
            case D3D_SRV_DIMENSION_TEXTURE2DMS: break;
            case D3D_SRV_DIMENSION_TEXTURE3D: desc.Texture3D = {v.mip, v.mips}; break;
            case D3D_SRV_DIMENSION_TEXTURECUBE: desc.TextureCube = {v.mip, v.mips}; break;
            case D3D_SRV_DIMENSION_TEXTURECUBEARRAY: desc.TextureCubeArray = {v.mip, v.mips, v.layer, v.layers / 6}; break;
            default: throw std::runtime_error("a view of dimension " + std::to_string(as));
            }
        }
        need(d->CreateShaderResourceView(r, &desc, out.put()), "a view of format " + std::to_string(v.format) + ", dimension " + std::to_string(as));
        return out;
    }
    Ptr<ID3D11UnorderedAccessView> output(const View &v, D3D_SRV_DIMENSION as, UINT &count) {
        Ptr<ID3D11UnorderedAccessView> out;
        if (v.kind != View::BUFFER && v.kind != View::TEXTURE) return out;
        D3D11_UNORDERED_ACCESS_VIEW_DESC desc = {};
        desc.Format = v.format;
        ID3D11Resource *r;
        if (v.kind == View::BUFFER) {
            if (v.stride) {
                Ptr<ID3D11Buffer> b = structured(v, D3D11_BIND_UNORDERED_ACCESS);
                desc.ViewDimension = D3D11_UAV_DIMENSION_BUFFER;
                desc.Buffer = {0, UINT(v.buffer.size / v.stride), UINT(v.counter.there ? D3D11_BUFFER_UAV_FLAG_COUNTER : 0)};
                need(d->CreateUnorderedAccessView(b.get(), &desc, out.put()), "a structured view to write");
                // By hand: the counter is a word of memory.
                if (v.counter.there) count = word(load(v.counter), 0);
                backs.push_back({b, out, v.buffer, v.counter});
                return out;
            }
            if (v.format == DXGI_FORMAT_UNKNOWN) return raw_output(v.buffer);
            UINT bytes = texel(v.format);
            desc.ViewDimension = D3D11_UAV_DIMENSION_BUFFER;
            desc.Buffer = {UINT(v.buffer.offset / bytes), UINT(v.buffer.size / bytes), 0};
            r = memory.at(v.buffer.memory).buffer.get();
        } else {
            UINT can = 0;
            d->CheckFormatSupport(v.format, &can);
            if (!(can & D3D11_FORMAT_SUPPORT_TYPED_UNORDERED_ACCESS_VIEW)) return stand_in(v);
            r = textures.at(v.texture).r.get();
            switch (as) {
            case D3D_SRV_DIMENSION_TEXTURE1DARRAY:
                desc.ViewDimension = D3D11_UAV_DIMENSION_TEXTURE1DARRAY;
                desc.Texture1DArray = {v.mip, v.layer, v.layers};
                break;
            case D3D_SRV_DIMENSION_TEXTURE2D:
                desc.ViewDimension = D3D11_UAV_DIMENSION_TEXTURE2D;
                desc.Texture2D = {v.mip};
                break;
            case D3D_SRV_DIMENSION_TEXTURE2DARRAY:
                desc.ViewDimension = D3D11_UAV_DIMENSION_TEXTURE2DARRAY;
                desc.Texture2DArray = {v.mip, v.layer, v.layers};
                break;
            case D3D_SRV_DIMENSION_TEXTURE3D:
                desc.ViewDimension = D3D11_UAV_DIMENSION_TEXTURE3D;
                desc.Texture3D = {v.mip, v.layer, v.layers};
                break;
            default: throw std::runtime_error("a view to write of dimension " + std::to_string(as));
            }
        }
        need(d->CreateUnorderedAccessView(r, &desc, out.put()), "a view to write of format " + std::to_string(v.format));
        return out;
    }

    struct Bound {
        vector<Ptr<ID3D11UnorderedAccessView>> written = vector<Ptr<ID3D11UnorderedAccessView>>(SLOTS);
        vector<UINT> counts = vector<UINT>(SLOTS, UINT(-1));
        vector<ID3D11UnorderedAccessView *> raw() {
            vector<ID3D11UnorderedAccessView *> all;
            for (auto &v : written) all.push_back(v.get());
            return all;
        }
    };

    // By hand: formats that WARP draws into but shaders cannot write. They
    // write floats, which are then drawn over the texture.
    Ptr<ID3D11UnorderedAccessView> stand_in(const View &v) {
        const Texture &t = textures.at(v.texture);
        if (t.dimension != D2 || t.mips != 1 || t.layers != 1) throw std::runtime_error("a stand-in for more than one picture");
        Texture floats = t;
        floats.format = DXGI_FORMAT_R32G32B32A32_FLOAT;
        floats.usage = 1 | 2;
        make(floats, floats.r, false);
        textures.push_back(floats);
        View w = v;
        w.texture = int(textures.size()) - 1, w.format = floats.format;
        stands.push_back({w, v});
        UINT count;
        return output(w, D3D_SRV_DIMENSION_TEXTURE2DARRAY, count);
    }
    void draw_over(const View &from, const View &to) {
        const Texture &t = textures.at(to.texture);
        Shader *vertex = on.shader("v_screen"), *pixel = on.shader("p_show");
        uint32_t words[80] = {};
        words[7] = 0x3f800000; // times one
        Bound none;
        c->VSSetShader(static_cast<ID3D11VertexShader *>(vertex->made.get()), nullptr, 0);
        c->PSSetShader(static_cast<ID3D11PixelShader *>(pixel->made.get()), nullptr, 0);
        std::swap(heap, own_heap);
        views[{heap, 0}] = from;
        bind(vertex, words, none);
        bind(pixel, words, none);
        std::swap(heap, own_heap);
        D3D11_VIEWPORT port = {0, 0, float(t.width), float(t.height), 0, 1};
        c->RSSetViewports(1, &port);
        c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
        Ptr<ID3D11RenderTargetView> onto = target({true, {to.texture, 0, 0, 0}, to.format, 1});
        ID3D11RenderTargetView *raw = onto.get();
        c->OMSetRenderTargets(1, &raw, nullptr);
        c->Draw(4, 0);
        c->ClearState();
    }

    // --------------------------------------------- what shaders see ----

    // shaders/src/code.rs says which register is what.
    void bind(Shader *s, const uint32_t *words, Bound &bound) {
        auto slot = [&](UINT table, UINT n) -> View & { return views[{heap, int(words[table] + n)}]; };
        auto address = [&](UINT w) { return at(words[w] | u64(words[w + 1]) << 32); };
        for (size_t i = 0; i < s->reads.size(); i++) {
            const D3D11_SHADER_INPUT_BIND_DESC &b = s->reads[i];
            UINT n = b.BindPoint;
            switch (b.Type) {
            case D3D_SIT_CBUFFER: {
                uint32_t extra[20] = {};
                for (size_t v = 0; v < viewports.size(); v++) extra[16] |= uint32_t(viewports[v].MinDepth > viewports[v].MaxDepth) << v;
                for (UINT v = 0; v < 4; v++) memcpy(extra + 4 * v, slot(0, v).swizzle, 16);
                Ptr<ID3D11Buffer> data = on.buffer(n ? UINT(sizeof extra) : 320, D3D11_BIND_CONSTANT_BUFFER, 0, 0, n ? extra : words);
                ID3D11Buffer *p = data.get();
                if (s->stage == 'v') c->VSSetConstantBuffers(n, 1, &p);
                else if (s->stage == 'g') c->GSSetConstantBuffers(n, 1, &p);
                else if (s->stage == 'p') c->PSSetConstantBuffers(n, 1, &p);
                else c->CSSetConstantBuffers(n, 1, &p);
                break;
            }
            case D3D_SIT_SAMPLER: {
                ID3D11SamplerState *p = samplers[{sampler_heap, int(words[1] + n)}].get();
                if (s->stage == 'v') c->VSSetSamplers(n, 1, &p);
                else if (s->stage == 'p') c->PSSetSamplers(n, 1, &p);
                else c->CSSetSamplers(n, 1, &p);
                break;
            }
            case D3D_SIT_TEXTURE: case D3D_SIT_STRUCTURED: case D3D_SIT_BYTEADDRESS: {
                Ptr<ID3D11ShaderResourceView> v = n >= 100 ? raw_input(address(n - 100)) : input(n >= 64 ? slot(3, n - 64) : slot(0, n), b.Dimension);
                ID3D11ShaderResourceView *p = v.get();
                if (s->stage == 'v') c->VSSetShaderResources(n, 1, &p);
                else if (s->stage == 'p') c->PSSetShaderResources(n, 1, &p);
                else c->CSSetShaderResources(n, 1, &p);
                break;
            }
            default: { // written
                if (n >= 40) {
                    bound.written[n] = raw_output(address(n - 40));
                } else {
                    bound.written[n] = output(slot(0, n), b.Dimension, bound.counts[n]);
                }
            }
            }
        }
    }
    // After a draw or a dispatch: nothing stays set, copies go back.
    void done() {
        c->ClearState();
        for (Back &b : backs) {
            c->CopySubresourceRegion(memory.at(b.to.memory).buffer.get(), 0, UINT(b.to.offset), 0, 0, b.from.get(), 0, nullptr);
            if (b.counter.there) c->CopyStructureCount(memory.at(b.counter.memory).buffer.get(), UINT(b.counter.offset), b.view.get());
        }
        backs.clear();
        for (auto &s : stands) draw_over(s.first, s.second);
        stands.clear();
    }

    // ------------------------------------------------------ work ----

    void dispatch(UINT x, UINT y, UINT z) {
        Bound bound;
        // By hand: a shader says whether the numbers it writes have a sign.
        const View &first = views[{heap, int(root[1][0])}];
        Shader *s = compute->shader;
        if (compute->name == "c_fill_i" && signed_format(first.format)) s = on.shader("c_fill_i_s");
        bind(s, root[1], bound);
        c->CSSetShader(static_cast<ID3D11ComputeShader *>(s->made.get()), nullptr, 0);
        c->CSSetUnorderedAccessViews(0, SLOTS, bound.raw().data(), bound.counts.data());
        c->Dispatch(x, y, z);
        done();
    }

    void draw(bool indexed, UINT count, UINT instances, UINT first, int base, UINT first_instance) {
        Pipeline &p = *graphics;
        Bound bound;
        c->VSSetShader(static_cast<ID3D11VertexShader *>(p.vertex->made.get()), nullptr, 0);
        bind(p.vertex, root[0], bound);
        if (p.points) {
            c->GSSetShader(static_cast<ID3D11GeometryShader *>(p.points->made.get()), nullptr, 0);
            bind(p.points, root[0], bound);
        }
        if (p.pixel) {
            c->PSSetShader(static_cast<ID3D11PixelShader *>(p.pixel->made.get()), nullptr, 0);
            bind(p.pixel, root[0], bound);
        }
        c->IASetInputLayout(p.layout.get());
        for (UINT n = 0; n < 32; n++) {
            if (!vertices[n].at.there) continue;
            ID3D11Buffer *b = memory.at(vertices[n].at.memory).buffer.get();
            UINT offset = UINT(vertices[n].at.offset);
            c->IASetVertexBuffers(n, 1, &b, &vertices[n].stride, &offset);
        }
        static const D3D11_PRIMITIVE_TOPOLOGY topologies[] = {D3D11_PRIMITIVE_TOPOLOGY_POINTLIST, D3D11_PRIMITIVE_TOPOLOGY_LINELIST, D3D11_PRIMITIVE_TOPOLOGY_LINESTRIP,
            D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST};
        c->IASetPrimitiveTopology(topologies[p.topology]);
        if (indexed) c->IASetIndexBuffer(memory.at(indices.memory).buffer.get(), wide ? DXGI_FORMAT_R32_UINT : DXGI_FORMAT_R16_UINT, UINT(indices.offset));
        c->RSSetState(p.raster.get());
        vector<D3D11_VIEWPORT> ports = viewports;
        for (D3D11_VIEWPORT &v : ports) {
            if (v.MinDepth <= v.MaxDepth) continue;
            // By hand: from far to near. `v_viewports` turns its depth round.
            if (p.vertex != on.shader("v_viewports")) throw std::runtime_error("only v_viewports knows viewports from far to near");
            std::swap(v.MinDepth, v.MaxDepth);
        }
        c->RSSetViewports(UINT(ports.size()), ports.data());
        c->RSSetScissorRects(UINT(scissors.size()), scissors.data());
        c->OMSetDepthStencilState(p.depth.get(), reference);
        c->OMSetBlendState(p.blend.get(), constant, p.mask);
        vector<Ptr<ID3D11RenderTargetView>> targets;
        vector<ID3D11RenderTargetView *> raw;
        for (size_t n = 0; n < color.size() && n < p.targets.size(); n++) {
            targets.push_back(p.targets[n] ? target(color[n]) : Ptr<ID3D11RenderTargetView>());
            raw.push_back(targets.back().get());
        }
        UINT flags = (p.writes_depth ? 0 : UINT(D3D11_DSV_READ_ONLY_DEPTH));
        bool stencil = depth.there && (family(depth.format) == DXGI_FORMAT_R24G8_TYPELESS || family(depth.format) == DXGI_FORMAT_R32G8X24_TYPELESS);
        if (stencil && !p.writes_stencil) flags |= D3D11_DSV_READ_ONLY_STENCIL;
        Ptr<ID3D11DepthStencilView> z = p.reads_depth ? depth_target(depth, flags) : Ptr<ID3D11DepthStencilView>();
        UINT n = UINT(raw.size());
        c->OMSetRenderTargetsAndUnorderedAccessViews(n, raw.data(), z.get(), n, SLOTS - n, bound.raw().data() + n, bound.counts.data() + n);
        if (p.topology == 5) {
            // By hand: a fan is a list. The first corner of all comes last,
            // so that the colour of a flat triangle is its own.
            vector<uint32_t> list, given(count);
            Bytes data = indexed ? load({true, indices.memory, indices.offset + first * (wide ? 4 : 2), count * u64(wide ? 4 : 2)}) : Bytes();
            for (UINT i = 0; i < count; i++) {
                uint16_t narrow = 0;
                if (indexed && !wide) memcpy(&narrow, &data[i * 2], 2);
                given[i] = !indexed ? first + i : wide ? word(data, i) : narrow;
            }
            for (UINT i = 0; i + 2 < count; i++)
                for (uint32_t v : {given[i + 1], given[i + 2], given[0]}) list.push_back(v);
            Ptr<ID3D11Buffer> b = on.buffer(UINT(list.size() * 4), D3D11_BIND_INDEX_BUFFER, 0, 0, list.data());
            c->IASetIndexBuffer(b.get(), DXGI_FORMAT_R32_UINT, 0);
            c->DrawIndexedInstanced(UINT(list.size()), instances, 0, indexed ? base : 0, first_instance);
        } else if (indexed) {
            c->DrawIndexedInstanced(count, instances, first, base, first_instance);
        } else {
            c->DrawInstanced(count, instances, first, first_instance);
        }
        done();
    }

    // By hand: Direct3D 11's own indirect draws take no counter and set
    // nothing else, so the numbers are read back.
    void indirect() {
        struct Arg {
            string what;
            int a = 0, b = 0, c = 0;
        };
        vector<Arg> layout(in.number());
        for (Arg &a : layout) {
            a.what = in.word();
            if (a.what == "root") a.a = in.whole(), a.b = in.whole(), a.c = in.whole();
            if (a.what == "vertices") a.a = in.whole();
        }
        Range args = range();
        UINT stride = UINT(in.number()), most = UINT(in.number());
        Range counter = range();
        if (counter.there) most = std::min(most, word(load({true, counter.memory, counter.offset, 4}), 0));
        Bytes data = load(args);
        for (UINT n = 0; n < most; n++) {
            size_t w = n * size_t(stride / 4);
            auto next = [&] { return word(data, w++); };
            auto place = [&] {
                u64 low = next();
                return at(low | u64(next()) << 32);
            };
            for (Arg &a : layout) {
                if (a.what == "root") {
                    for (int i = 0; i < a.c; i++) root[a.a][a.b + i] = next();
                } else if (a.what == "vertices") {
                    vertices[a.a].at = place();
                    next();
                    vertices[a.a].stride = next();
                } else if (a.what == "indices") {
                    indices = place();
                    next();
                    wide = next() == DXGI_FORMAT_R32_UINT;
                } else if (a.what == "dispatch") {
                    UINT x = next(), y = next();
                    dispatch(x, y, next());
                } else {
                    UINT v[5];
                    bool indexed = a.what == "drawindexed";
                    for (int i = 0; i < (indexed ? 5 : 4); i++) v[i] = next();
                    if (indexed) draw(true, v[0], v[1], v[2], int(v[3]), v[4]);
                    else draw(false, v[0], v[1], v[2], 0, v[3]);
                }
            }
        }
    }

    // By hand: Direct3D 11 only clears depth as a whole. Its smallest and
    // largest depth are the same here, so the shape needs none.
    void clear_areas(const Attachment &a, bool has_depth, float value, bool has_stencil, UINT stencil, const vector<D3D11_RECT> &areas) {
        D3D11_DEPTH_STENCIL_DESC desc = {};
        desc.DepthEnable = has_depth;
        desc.DepthWriteMask = D3D11_DEPTH_WRITE_MASK_ALL;
        desc.DepthFunc = D3D11_COMPARISON_ALWAYS;
        desc.StencilEnable = has_stencil;
        desc.StencilReadMask = desc.StencilWriteMask = 255;
        desc.FrontFace = desc.BackFace = {D3D11_STENCIL_OP_REPLACE, D3D11_STENCIL_OP_REPLACE, D3D11_STENCIL_OP_REPLACE, D3D11_COMPARISON_ALWAYS};
        Ptr<ID3D11DepthStencilState> state;
        need(d->CreateDepthStencilState(&desc, state.put()), "a clear");
        D3D11_RASTERIZER_DESC solid = {D3D11_FILL_SOLID, D3D11_CULL_NONE, FALSE, 0, 0, 0, TRUE, FALSE, FALSE, FALSE};
        Ptr<ID3D11RasterizerState> raster;
        need(d->CreateRasterizerState(&solid, raster.put()), "a clear");
        Bound none;
        uint32_t zeros[80] = {};
        for (const D3D11_RECT &r : areas) {
            D3D11_VIEWPORT port = {float(r.left), float(r.top), float(r.right - r.left), float(r.bottom - r.top), value, value};
            Shader *full = on.shader("v_screen");
            c->VSSetShader(static_cast<ID3D11VertexShader *>(full->made.get()), nullptr, 0);
            bind(full, zeros, none);
            c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            c->RSSetState(raster.get());
            c->RSSetViewports(1, &port);
            c->OMSetDepthStencilState(state.get(), stencil);
            c->OMSetRenderTargets(0, nullptr, depth_target(a, 0).get());
            c->Draw(4, 0);
            done();
        }
    }

    void finish_query(int kind, const Range &to) {
        Ptr<ID3D11Query> q;
        if (kind == 2) {
            D3D11_QUERY_DESC desc = {D3D11_QUERY_TIMESTAMP, 0};
            need(d->CreateQuery(&desc, q.put()), "a query");
        } else {
            q = queries.at({to.memory, to.offset});
        }
        c->End(q.get());
        u64 v[11] = {};
        BOOL any = FALSE;
        void *data = kind == 1 ? static_cast<void *>(&any) : v;
        HRESULT hr;
        while ((hr = c->GetData(q.get(), data, q->GetDataSize(), 0)) == S_FALSE) SwitchToThread();
        need(hr, "a query's result");
        if (kind == 1) v[0] = any ? 1 : 0;
        store({true, to.memory, to.offset, u64(kind == 3 ? 88 : 8)}, v);
    }

    // --------------------------------------------------- reading ----

    Range range() {
        Range r;
        if (in.none()) return r;
        r.there = true;
        r.memory = in.number(), r.offset = in.number(), r.size = in.number();
        return r;
    }
    // An address, as its memory and where in it.
    Range place() {
        Range r;
        r.there = !in.none();
        if (r.there) r.memory = in.number();
        r.offset = in.number();
        return r;
    }
    Part part() {
        Part p;
        p.texture = in.whole(), p.mip = in.whole(), p.layer = in.whole(), p.plane = in.whole();
        return p;
    }
    Attachment attachment() {
        Attachment a;
        if (in.none()) return a;
        a.there = true;
        a.part = part();
        a.format = DXGI_FORMAT(in.whole());
        a.layers = in.whole();
        return a;
    }
    Area area() {
        Area a;
        for (UINT *n : {&a.x0, &a.y0, &a.z0, &a.x1, &a.y1, &a.z1}) *n = in.whole();
        return a;
    }
    vector<D3D11_RECT> rects() {
        vector<D3D11_RECT> all(in.number());
        for (D3D11_RECT &r : all) r.left = in.whole(), r.top = in.whole(), r.right = in.whole(), r.bottom = in.whole();
        return all;
    }

    void read_memory() {
        u64 address = in.number(), size = in.number(), used = in.number();
        string hex = in.word();
        Bytes data(size);
        auto digit = [](char ch) { return ch <= '9' ? ch - '0' : ch - 'a' + 10; };
        for (u64 n = 0; n < used; n++) data[n] = uint8_t(digit(hex[2 * n]) << 4 | digit(hex[2 * n + 1]));
        UINT bind = D3D11_BIND_VERTEX_BUFFER | D3D11_BIND_INDEX_BUFFER | D3D11_BIND_SHADER_RESOURCE | D3D11_BIND_UNORDERED_ACCESS;
        memory[address] = {size, on.buffer(UINT(size), bind, D3D11_RESOURCE_MISC_BUFFER_ALLOW_RAW_VIEWS, 0, data.data())};
    }
    void read_texture() {
        in.number(), in.number(); // where the layer has it
        Texture t;
        t.dimension = in.whole();
        t.format = DXGI_FORMAT(in.whole());
        for (UINT *n : {&t.width, &t.height, &t.depth, &t.layers, &t.mips, &t.samples, &t.usage}) *n = in.whole();
        UINT can = 0;
        d->CheckFormatSupport(t.format, &can);
        // For `draw_over`.
        if (t.usage & 2 && !(can & D3D11_FORMAT_SUPPORT_TYPED_UNORDERED_ACCESS_VIEW)) t.usage = (t.usage & ~2u) | 4;
        make(t, t.r, false);
        textures.push_back(t);
        if (on.dirty) soil(int(textures.size()) - 1);
    }
    // What a new texture holds is nobody's promise.
    void soil(int n) {
        const Texture &t = textures[n];
        for (UINT mip = 0; mip < t.mips; mip++)
            for (UINT layer = 0; layer < t.layers; layer++) {
                Part p = {n, mip, layer, 0};
                if (t.usage & 8) {
                    c->ClearDepthStencilView(depth_target({true, p, t.format, 1}, 0).get(), D3D11_CLEAR_DEPTH | D3D11_CLEAR_STENCIL, 0.3f, 0xa7);
                } else if (t.samples > 1) {
                    const float junk[4] = {0.3f, 0.7f, 0.1f, 0.6f};
                    c->ClearRenderTargetView(target({true, p, t.format, 1}).get(), junk);
                } else {
                    Mapped m = map(p);
                    memset(m.m.pData, 0x3a, m.m.DepthPitch * size_t(t.dimension == D3 ? std::max(1u, t.depth >> mip) : 1));
                    unmap(p, m, true);
                }
            }
    }
    void read_view() {
        u64 of = in.number();
        View &v = views[{of, in.whole()}];
        string kind = in.word();
        if (kind == "null") {
            in.word();
            v.kind = View::NOTHING;
        } else if (kind == "buffer") {
            v.kind = View::BUFFER;
            v.buffer = range();
            v.stride = in.whole(), v.format = DXGI_FORMAT(in.whole()), v.write = in.whole();
            v.counter = range();
        } else {
            v.kind = View::TEXTURE;
            v.texture = in.whole(), v.format = DXGI_FORMAT(in.whole()), v.dimension = in.whole();
            v.mip = in.whole(), v.mips = in.whole(), v.layer = in.whole(), v.layers = in.whole();
            for (UINT &s : v.swizzle) s = in.whole();
            v.write = in.whole();
        }
    }
    void read_sampler() {
        u64 of = in.number();
        int slot = in.whole(), min = in.whole(), mag = in.whole(), mip = in.whole();
        D3D11_SAMPLER_DESC s = {};
        s.MaxAnisotropy = in.whole();
        for (auto *wrap : {&s.AddressU, &s.AddressV, &s.AddressW}) *wrap = D3D11_TEXTURE_ADDRESS_MODE(in.whole() + 1);
        s.MipLODBias = in.real(), s.MinLOD = in.real(), s.MaxLOD = in.real();
        bool compares = !in.none();
        s.ComparisonFunc = compares ? D3D11_COMPARISON_FUNC(in.whole() + 1) : D3D11_COMPARISON_NEVER;
        for (float &b : s.BorderColor) b = in.real();
        auto type = [](int f) { return f ? D3D11_FILTER_TYPE_LINEAR : D3D11_FILTER_TYPE_POINT; };
        s.Filter = s.MaxAnisotropy > 1 ? D3D11_ENCODE_ANISOTROPIC_FILTER(compares) : D3D11_ENCODE_BASIC_FILTER(type(min), type(mag), type(mip), compares);
        need(d->CreateSamplerState(&s, samplers[{of, slot}].put()), "a sampler");
    }
    void read_pipeline() {
        in.number();
        Pipeline p;
        p.compute = in.word() == "compute";
        if (p.compute) {
            p.name = in.word();
            p.shader = on.shader(p.name);
            pipelines.push_back(p);
            return;
        }
        string vertex = in.word();
        p.vertex = on.shader(vertex);
        if (vertex == "v_points") p.points = on.shader("v_points_gs");
        if (!in.none()) p.pixel = on.shader(in.word());
        p.topology = in.whole();
        in.word(); // Direct3D 11 always cuts strips.
        p.samples = in.whole();
        p.mask = UINT(in.number());
        p.elements.resize(in.number());
        for (D3D11_INPUT_ELEMENT_DESC &e : p.elements) {
            e = {"I", 0, DXGI_FORMAT_UNKNOWN, 0, 0, D3D11_INPUT_PER_VERTEX_DATA, 0};
            e.InputSlot = in.whole(), e.Format = DXGI_FORMAT(in.whole()), e.AlignedByteOffset = in.whole(), e.InstanceDataStepRate = in.whole(), e.SemanticIndex = in.whole();
            if (e.InstanceDataStepRate) e.InputSlotClass = D3D11_INPUT_PER_INSTANCE_DATA;
        }
        if (!p.elements.empty())
            need(d->CreateInputLayout(p.elements.data(), UINT(p.elements.size()), p.vertex->code->GetBufferPointer(), p.vertex->code->GetBufferSize(), p.layout.put()), "elements for " + vertex);

        // Alpha to coverage is written out in the pixel shader.
        D3D11_BLEND_DESC1 blend = {};
        size_t targets = in.number();
        blend.IndependentBlendEnable = targets > 1;
        for (auto &t : blend.RenderTarget) t = {FALSE, FALSE, D3D11_BLEND_ONE, D3D11_BLEND_ZERO, D3D11_BLEND_OP_ADD, D3D11_BLEND_ONE, D3D11_BLEND_ZERO, D3D11_BLEND_OP_ADD, D3D11_LOGIC_OP_NOOP, 15};
        for (size_t n = 0; n < targets; n++) {
            auto &t = blend.RenderTarget[n];
            p.targets.push_back(DXGI_FORMAT(in.whole()));
            t.RenderTargetWriteMask = UINT8(in.whole());
            if (!in.none()) t.LogicOpEnable = TRUE, t.LogicOp = D3D11_LOGIC_OP(in.whole());
            if (in.none()) continue;
            static const D3D11_BLEND factors[] = {D3D11_BLEND_ZERO, D3D11_BLEND_ONE, D3D11_BLEND_SRC_COLOR, D3D11_BLEND_INV_SRC_COLOR, D3D11_BLEND_SRC_ALPHA, D3D11_BLEND_INV_SRC_ALPHA,
                D3D11_BLEND_DEST_COLOR, D3D11_BLEND_INV_DEST_COLOR, D3D11_BLEND_DEST_ALPHA, D3D11_BLEND_INV_DEST_ALPHA, D3D11_BLEND_SRC_ALPHA_SAT, D3D11_BLEND_BLEND_FACTOR,
                D3D11_BLEND_INV_BLEND_FACTOR, D3D11_BLEND_SRC1_COLOR, D3D11_BLEND_INV_SRC1_COLOR, D3D11_BLEND_SRC1_ALPHA, D3D11_BLEND_INV_SRC1_ALPHA};
            t.BlendEnable = TRUE;
            t.SrcBlend = factors[in.whole()], t.DestBlend = factors[in.whole()], t.BlendOp = D3D11_BLEND_OP(in.whole() + 1);
            t.SrcBlendAlpha = factors[in.whole()], t.DestBlendAlpha = factors[in.whole()], t.BlendOpAlpha = D3D11_BLEND_OP(in.whole() + 1);
        }
        need(d->CreateBlendState1(&blend, p.blend.put()), "blending");

        D3D11_RASTERIZER_DESC raster = {};
        raster.FillMode = in.whole() ? D3D11_FILL_WIREFRAME : D3D11_FILL_SOLID;
        raster.CullMode = D3D11_CULL_MODE(in.whole() + 1);
        raster.FrontCounterClockwise = in.whole();
        raster.DepthBias = in.whole(), raster.DepthBiasClamp = in.real(), raster.SlopeScaledDepthBias = in.real();
        raster.DepthClipEnable = in.whole();
        raster.ScissorEnable = TRUE;
        raster.MultisampleEnable = p.samples > 1;
        need(d->CreateRasterizerState(&raster, p.raster.put()), "a rasterizer's state");

        D3D11_DEPTH_STENCIL_DESC depth = {};
        depth.DepthEnable = !in.none();
        depth.DepthFunc = depth.DepthEnable ? D3D11_COMPARISON_FUNC(in.whole() + 1) : D3D11_COMPARISON_ALWAYS;
        p.writes_depth = in.whole();
        depth.DepthWriteMask = p.writes_depth ? D3D11_DEPTH_WRITE_MASK_ALL : D3D11_DEPTH_WRITE_MASK_ZERO;
        depth.StencilEnable = in.whole();
        p.reads_depth = depth.DepthEnable || depth.StencilEnable;
        p.writes_stencil = depth.StencilEnable;
        depth.StencilReadMask = UINT8(in.whole()), depth.StencilWriteMask = UINT8(in.whole());
        for (auto *f : {&depth.FrontFace, &depth.BackFace}) {
            f->StencilFailOp = D3D11_STENCIL_OP(in.whole() + 1), f->StencilDepthFailOp = D3D11_STENCIL_OP(in.whole() + 1), f->StencilPassOp = D3D11_STENCIL_OP(in.whole() + 1);
            f->StencilFunc = D3D11_COMPARISON_FUNC(in.whole() + 1);
        }
        need(d->CreateDepthStencilState(&depth, p.depth.put()), "a depth state");
        pipelines.push_back(p);
    }

    // In the order of `Text::command` in record.rs.
    void command(const string &w) {
        // By hand: conditions are numbers in memory, not queries.
        static const string held_back[] = {"clear", "cleardepth", "draw", "drawindexed", "dispatch", "indirect", "fill", "copybuffer", "copytexture", "upload", "resolve"};
        if (held && std::find(std::begin(held_back), std::end(held_back), w) != std::end(held_back)) {
            in.at = in.text.find('\n', in.at);
        } else if (w == "set") {
            Pipeline &p = pipelines.at(in.number());
            (p.compute ? compute : graphics) = &p;
        } else if (w == "heaps") {
            heap = in.number(), sampler_heap = in.number();
        } else if (w == "root") {
            int which = in.whole(), first = in.whole();
            u64 count = in.number();
            for (u64 n = 0; n < count; n++) root[which][first + n] = uint32_t(in.number());
        } else if (w == "vertices") {
            Stream &s = vertices[in.number()];
            s.at = place();
            s.stride = in.whole();
        } else if (w == "indices") {
            indices = place();
            wide = in.whole();
        } else if (w == "viewports") {
            viewports.resize(in.number());
            for (D3D11_VIEWPORT &v : viewports)
                for (float *f : {&v.TopLeftX, &v.TopLeftY, &v.Width, &v.Height, &v.MinDepth, &v.MaxDepth}) *f = in.real();
        } else if (w == "scissors") {
            scissors = rects();
        } else if (w == "constant") {
            for (float &f : constant) f = in.real();
        } else if (w == "reference") {
            reference = in.whole();
        } else if (w == "targets") {
            color.resize(in.number());
            for (Attachment &a : color) a = attachment();
            depth = attachment();
        } else if (w == "clear") {
            Attachment a = attachment();
            float v[4];
            for (float &f : v) f = in.real();
            vector<D3D11_RECT> areas = rects();
            if (areas.empty()) c->ClearRenderTargetView(target(a).get(), v);
            else c->ClearView(target(a).get(), v, areas.data(), UINT(areas.size()));
        } else if (w == "cleardepth") {
            Attachment a = attachment();
            bool has_depth = !in.none();
            float value = has_depth ? in.real() : 0;
            bool has_stencil = !in.none();
            UINT stencil = has_stencil ? in.whole() : 0;
            vector<D3D11_RECT> areas = rects();
            UINT flags = (has_depth ? D3D11_CLEAR_DEPTH : 0) | (has_stencil ? D3D11_CLEAR_STENCIL : 0);
            if (areas.empty()) c->ClearDepthStencilView(depth_target(a, 0).get(), flags, value, UINT8(stencil));
            else clear_areas(a, has_depth, value, has_stencil, stencil, areas);
        } else if (w == "draw") {
            UINT count = in.whole(), instances = in.whole(), first = in.whole();
            draw(false, count, instances, first, 0, in.whole());
        } else if (w == "drawindexed") {
            UINT count = in.whole(), instances = in.whole(), first = in.whole();
            int base = in.whole();
            draw(true, count, instances, first, base, in.whole());
        } else if (w == "dispatch") {
            UINT x = in.whole(), y = in.whole();
            dispatch(x, y, in.whole());
        } else if (w == "indirect") {
            indirect();
        } else if (w == "fill") {
            Range to = range();
            vector<uint32_t> data(to.size / 4, uint32_t(in.number()));
            store(to, data.data());
        } else if (w == "copybuffer") {
            Range from = range();
            move(from, range());
        } else if (w == "copytexture") {
            Part from = part();
            Area a = area();
            Part to = part();
            UINT x = in.whole(), y = in.whole();
            copy_texture(from, a, to, x, y, in.whole());
        } else if (w == "upload") {
            Range from = range();
            UINT row = in.whole(), slice = in.whole();
            Part to = part();
            linear(to, area(), from, row, slice, true);
        } else if (w == "download") {
            Part from = part();
            Area a = area();
            Range to = range();
            UINT row = in.whole();
            linear(from, a, to, row, in.whole(), false);
            picture = load(to); // the last one's is the scene's
        } else if (w == "resolve") {
            Part from = part(), to = part();
            Texture &t = textures.at(to.texture), &f = textures.at(from.texture);
            c->ResolveSubresource(t.r.get(), to.mip + to.layer * t.mips, f.r.get(), from.mip + from.layer * f.mips, DXGI_FORMAT(in.whole()));
        } else if (w == "begin") {
            static const D3D11_QUERY kinds[] = {D3D11_QUERY_OCCLUSION, D3D11_QUERY_OCCLUSION_PREDICATE, D3D11_QUERY_TIMESTAMP, D3D11_QUERY_PIPELINE_STATISTICS};
            D3D11_QUERY_DESC desc = {kinds[in.whole()], 0};
            Range to = range();
            Ptr<ID3D11Query> &q = queries[{to.memory, to.offset}];
            need(d->CreateQuery(&desc, q.put()), "a query");
            c->Begin(q.get());
        } else if (w == "finish") {
            int kind = in.whole();
            finish_query(kind, range());
        } else if (w == "predicate") {
            Range from = range();
            bool zero = in.whole();
            held = false;
            if (from.there) {
                Bytes v = load({true, from.memory, from.offset, 8});
                held = (word(v, 0) == 0 && word(v, 1) == 0) == zero;
            }
        } else {
            throw std::runtime_error("no such word: " + w);
        }
    }

    Bytes run() {
        c->ClearState();
        for (string w = in.word(); w != "end"; w = in.word()) {
            if (w == "memory") read_memory();
            else if (w == "texture") read_texture();
            else if (w == "view") read_view();
            else if (w == "sampler") read_sampler();
            else if (w == "pipeline") read_pipeline();
            else command(w);
        }
        return picture;
    }
};

int main(int count, char **args) {
    if (count != 4 && count != 6 && count != 7) {
        fprintf(stderr, "warp <folder of .hlsl> <folder of .scene> <end> [<part> <parts> [dirty]]\n");
        return 2;
    }
    size_t part = count >= 6 ? atoi(args[4]) : 0, parts = count >= 6 ? atoi(args[5]) : 1;
    vector<std::filesystem::path> scenes;
    for (auto &f : std::filesystem::directory_iterator(args[2]))
        if (f.path().extension() == ".scene") scenes.push_back(f.path());
    std::sort(scenes.begin(), scenes.end());
    int failed = 0;
    try {
        Device device(args[1]);
        device.dirty = count == 7;
        for (size_t n = part; n < scenes.size(); n += parts) {
            try {
                Bytes picture = Scene(device, slurp(scenes[n])).run();
                string wrong = device.complaints();
                if (!wrong.empty()) throw std::runtime_error(wrong);
                std::ofstream out(scenes[n].replace_extension(args[3]), std::ios::binary);
                out.write(reinterpret_cast<const char *>(picture.data()), std::streamsize(picture.size()));
                if (!out) throw std::runtime_error("cannot write the picture");
            } catch (const std::exception &e) {
                fprintf(stderr, "%s: %s\n", scenes[n].stem().string().c_str(), e.what());
                failed = 1;
            }
        }
    } catch (const std::exception &e) {
        fprintf(stderr, "%s\n", e.what());
        failed = 1;
    }
    return failed;
}
