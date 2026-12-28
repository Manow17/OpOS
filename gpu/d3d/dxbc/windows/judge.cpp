// Compiles OpOS's own HLSL test shaders with Windows's compiler, runs each on
// WARP, Windows's software GPU, and writes down what came out, so that OpOS's
// reading of the bytecode can be compared. Opens no window, never uses the
// PC's card.
//
//   g++ -O1 -Wall -o judge.exe judge.cpp -ld3d11 -ld3dcompiler
//   judge.exe [-I <folder of world.hlsl>] <out folder> <file.hlsl|file.dxbc>...
//
// Writes world.bin (what every shader finds bound) and records.bin (each case:
// its bytecode, what it left). A case runs twice and is refused if the runs
// differ. JUDGE_DEBUG=1 turns the debug layer on where Windows has it,
// JUDGE_LIST=1 prints each case's listing, JUDGE_WARN=1 the compiler's warnings.
#include <windows.h>
#include <d3d11_1.h>
#include <d3d11sdklayers.h>
#include <d3dcompiler.h>

#include <algorithm>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <functional>
#include <map>
#include <string>
#include <vector>

typedef std::vector<uint8_t> Bytes;
using std::string;
using std::vector;

struct Refused { string why; }; // one case cannot be judged

static string number(long long n) { return std::to_string(n); }
static void need(HRESULT hr, const string &what) {
    char code[16];
    snprintf(code, sizeof code, ": %08lx", long(hr));
    if (FAILED(hr)) throw Refused{what + code};
}

template <class T> struct Com {
    T *p = nullptr;
    Com() {}
    Com(const Com &o) : p(o.p) { if (p) p->AddRef(); }
    Com &operator=(Com o) { std::swap(p, o.p); return *this; }
    ~Com() { if (p) p->Release(); }
    T **operator&() { return &p; }
    T *operator->() const { return p; }
    operator T *() const { return p; }
};

struct Chunk {
    char kind;
    uint8_t index;
    Bytes data;
    bool operator==(const Chunk &o) const { return kind == o.kind && index == o.index && data == o.data; }
};
typedef vector<Chunk> Chunks;

static void put(Bytes &to, const void *data, size_t size) {
    const uint8_t *p = static_cast<const uint8_t *>(data);
    to.insert(to.end(), p, p + size);
}
static void put32(Bytes &to, uint32_t v) { put(to, &v, 4); }
static void put(Bytes &to, const Chunks &chunks) {
    for (const Chunk &c : chunks) {
        uint8_t head[4] = {uint8_t(c.kind), c.index, 0, 0};
        put(to, head, 4);
        put32(to, uint32_t(c.data.size()));
        put(to, c.data.data(), c.data.size());
    }
}

static Bytes load(const string &path) {
    FILE *f = fopen(path.c_str(), "rb");
    if (!f) throw Refused{"cannot open " + path};
    Bytes b;
    for (int c; (c = fgetc(f)) != EOF;) b.push_back(uint8_t(c));
    fclose(f);
    return b;
}
static void save(const string &path, const Bytes &b) {
    FILE *f = fopen(path.c_str(), "wb");
    if (!f || fwrite(b.data(), 1, b.size(), f) != b.size()) {
        perror(path.c_str());
        exit(1);
    }
    fclose(f);
}

// ---- The compiler ----

static vector<string> folders; // where #include looks

struct Include : ID3DInclude {
    HRESULT __stdcall Open(D3D_INCLUDE_TYPE, LPCSTR name, LPCVOID, LPCVOID *data, UINT *size) override {
        for (const string &folder : folders) {
            try {
                Bytes b = load(folder + "/" + name);
                uint8_t *copy = new uint8_t[b.size() + 1];
                std::copy(b.begin(), b.end(), copy);
                *data = copy;
                *size = UINT(b.size());
                return S_OK;
            } catch (Refused &) {}
        }
        return E_FAIL;
    }
    HRESULT __stdcall Close(LPCVOID data) override {
        delete[] static_cast<const uint8_t *>(data);
        return S_OK;
    }
};

static Bytes compile(const string &text, const string &name, const string &profile, UINT flags = 0, const D3D_SHADER_MACRO *macros = nullptr) {
    Include include;
    Com<ID3DBlob> code, words, bare;
    HRESULT hr = D3DCompile(text.data(), text.size(), name.c_str(), macros, &include, "main", profile.c_str(), flags, 0, &code, &words);
    string said = words ? static_cast<char *>(words->GetBufferPointer()) : "";
    if (FAILED(hr)) throw Refused{"does not compile\n" + said};
    if (!said.empty() && getenv("JUDGE_WARN")) printf("%s", said.c_str());
    need(D3DStripShader(code->GetBufferPointer(), code->GetBufferSize(), D3DCOMPILER_STRIP_REFLECTION_DATA | D3DCOMPILER_STRIP_DEBUG_INFO, &bare), "strip");
    const uint8_t *p = static_cast<uint8_t *>(bare->GetBufferPointer());
    return Bytes(p, p + bare->GetBufferSize());
}

// ---- What the judge has to know of a shader's bytecode ----

struct Element {
    string name;
    uint32_t index, system, type, reg, stream; // type: 1 uint, 2 int, 3 float
    uint8_t mask;
    int count() const { return __builtin_popcount(mask); }
};
typedef vector<Element> Signature;

static bool same(const Signature &a, const Signature &b) {
    return std::equal(a.begin(), a.end(), b.begin(), b.end(), [](const Element &x, const Element &y) { return x.name == y.name && x.index == y.index && x.reg == y.reg && x.mask == y.mask && x.type == y.type && x.stream == y.stream; });
}
static uint32_t bytes_of(const Signature &s, int stream = -1) {
    uint32_t n = 0;
    for (const Element &e : s)
        if (stream < 0 || int(e.stream) == stream) n += 4 * e.count();
    return n;
}

struct Shader {
    Bytes code;
    string stage; // "ps", ...
    Signature in, out, patch;
    uint32_t gs_input = 0, gs_output = 0, points_in = 0, points_out = 0, domain = 0, output = 0;
    uint32_t stride0 = 0; // of a structured buffer at u0

    explicit Shader(const Bytes &b) : code(b) {
        static const char *STAGES[] = {"ps", "vs", "gs", "hs", "ds", "cs"};
        if (b.size() < 32 || memcmp(&b[0], "DXBC", 4)) throw Refused{"no DXBC container"};
        for (uint32_t i = 0; i < word(28); i++) {
            uint32_t at = word(32 + 4 * i), size = word(at + 4);
            string tag(reinterpret_cast<const char *>(&b[at]), 4);
            at += 8;
            if (tag == "ISGN") in = signature(at, 24, 0);
            if (tag == "ISG1") in = signature(at, 32, 4);
            if (tag == "OSGN") out = signature(at, 24, 0);
            if (tag == "OSG5") out = signature(at, 28, 4);
            if (tag == "OSG1") out = signature(at, 32, 4);
            if (tag == "PCSG") patch = signature(at, 24, 0);
            if (tag == "PSG1") patch = signature(at, 32, 4);
            if (tag != "SHDR" && tag != "SHEX") continue;
            if (word(at) >> 16 > 5) throw Refused{"no stage of Direct3D 11"};
            stage = STAGES[word(at) >> 16];
            for (uint32_t t = at + 8, end = at + size; t < end;) {
                uint32_t w = word(t), op = w & 0x7ff, value = w >> 11, length = op == 53 ? word(t + 4) : w >> 24 & 0x7f;
                if (op == 92) gs_output = value & 0x7f;
                if (op == 93) gs_input = value & 0x3f;
                if (op == 147) points_in = value & 0x3f;
                if (op == 148) points_out = value & 0x3f;
                if (op == 149) domain = value & 3;
                if (op == 151) output = value & 7;
                if (op == 158 && word(t + 8) == 0) stride0 = word(t + (length > 4 ? 20 : 12));
                if (!length) throw Refused{"instruction " + number(op) + " without length"};
                t += 4 * length;
            }
        }
        if (stage.empty()) throw Refused{"no bytecode of models 4 and 5"};
    }
    const void *data() const { return code.data(); }
    size_t size() const { return code.size(); }

private:
    uint32_t word(uint32_t at) const {
        uint32_t v;
        if (at + 4 > code.size()) throw Refused{"a container cut short"};
        memcpy(&v, &code[at], 4);
        return v;
    }
    Signature signature(uint32_t at, uint32_t step, uint32_t skip) const {
        Signature s;
        for (uint32_t i = 0; i < word(at); i++) {
            uint32_t e = at + 8 + i * step, n = e + skip;
            s.push_back({reinterpret_cast<const char *>(&code[at + word(n)]), word(n + 4), word(n + 8), word(n + 12), word(n + 16), skip ? word(e) : 0, uint8_t(word(n + 20))});
        }
        return s;
    }
};

// ---- The judge's own shaders about a hull or domain shader ----

static const char *DOMAINS[] = {"", "isoline", "tri", "quad"};

// A struct's fields in HLSL that get the registers of `s`, and what each
// element is called there. What stands in one column of registers one after
// the other has to be an array, or the compiler would pack it otherwise.
static string declare(const Signature &s, vector<string> &names) {
    static const char *TYPES[] = {"uint", "int", "float"};
    string text;
    names.assign(s.size(), "");
    for (size_t i = 0; i < s.size(); i++) {
        if (!names[i].empty()) continue;
        string name = "e" + number(i);
        vector<size_t> run = {i};
        for (bool more = true; more;) {
            const Element &last = s[run.back()];
            more = false;
            for (size_t j = i + 1; j < s.size() && !more; j++)
                if (s[j].name == last.name && s[j].index == last.index + 1 && s[j].reg == last.reg + 1 && s[j].mask == last.mask && s[j].type == last.type) {
                    run.push_back(j);
                    more = true;
                }
        }
        for (size_t k = 0; k < run.size(); k++) names[run[k]] = run.size() > 1 ? name + "[" + number(k) + "]" : name;
        text += string("    ") + TYPES[s[i].type - 1] + (s[i].count() > 1 ? number(s[i].count()) : "") + " " + name + (run.size() > 1 ? "[" + number(run.size()) + "]" : "") + " : " + s[i].name + number(s[i].index) + ";\n";
    }
    return text;
}

// A domain shader that stores all it sees of its patch: 1, the patch constants,
// the control points. It gives the place in the domain and the patch's number.
static Bytes seeing(const Signature &points, uint32_t count, const Signature &patch, uint32_t domain) {
    vector<string> c, p;
    string fields_c = declare(points, c), fields_p = declare(patch, p), stores;
    uint32_t at = 4;
    auto store = [&](const Signature &s, const vector<string> &names, const string &from) {
        for (size_t i = 0; i < s.size(); at += 4 * s[i].count(), i++) stores += "    o.Store" + (s[i].count() > 1 ? number(s[i].count()) : "") + "(b + " + number(at) + ", asuint(" + from + names[i] + "));\n";
    };
    store(patch, p, "k.");
    for (uint32_t i = 0; i < count; i++) store(points, c, "c[" + number(i) + "].");
    string text = "struct C {\n" + fields_c + "};\nstruct P {\n" + fields_p + "};\nRWByteAddressBuffer o : register(u8);\n[domain(\"" + DOMAINS[domain] + "\")]\nuint4 main(P k, float" + (domain == 2 ? "3" : "2") +
                  " l : SV_DomainLocation, const OutputPatch<C, " + number(count) + "> c, uint id : SV_PrimitiveID) : AT {\n    uint b = id * " + number(at) + ";\n    o.Store(b, 1);\n" + stores + "    return uint4(asuint(" + (domain == 2 ? "l" : "float3(l, 0)") + "), id);\n}\n";
    Bytes code = compile(text, "seeing", "ds_5_0");
    Shader made(code);
    if (!same(made.in, points) || !same(made.patch, patch)) throw Refused{"the judge cannot declare its patch anew:\n" + text};
    return code;
}

// A hull shader that gives the domain shader `s` what it wants: numbers made
// of the vertices, and always the same factors.
static Bytes feeding(const Shader &s, uint32_t count) {
    vector<string> c, p;
    string fields_c = declare(s.in, c), fields_p = declare(s.patch, p), points, constants;
    auto fill = [](const Signature &sig, const vector<string> &names, const string &to, const string &vertex, string &text) {
        static const char *PARTS[] = {"", ".x", ".xy", ".xyz", ""};
        for (size_t i = 0; i < sig.size(); i++) {
            const Element &e = sig[i];
            static const char *EDGES[] = {"2", "3", "4", "1"}, *LINES[] = {"2", "5"}, *INSIDES[] = {"3", "2"};
            string value;
            if (e.system == 11 || e.system == 13) value = EDGES[e.index & 3];
            else if (e.system == 12 || e.system == 14) value = INSIDES[e.index & 1];
            else if (e.system == 15 || e.system == 16) value = LINES[e.index & 1];
            else if (e.type == 3) value = "(" + vertex + ".p * " + number(i + 1) + " + " + number(i) + ")" + PARTS[e.count()];
            else value = "(" + vertex + ".n + " + number(i) + ")" + PARTS[e.count()];
            text += "    " + to + names[i] + " = " + value + ";\n";
        }
    };
    fill(s.in, c, "c.", "v[i]", points);
    fill(s.patch, p, "k.", "v[id % " + number(count) + "]", constants);
    string n = number(count);
    Bytes code = compile("struct V { float4 p : SV_Position; float4 a : A; nointerpolation uint4 n : N; };\nstruct C {\n" + fields_c + "};\nstruct P {\n" + fields_p + "};\nP patch(InputPatch<V, " + n + "> v, uint id : SV_PrimitiveID) {\n    P k;\n" + constants +
                             "    return k;\n}\n[domain(\"" + DOMAINS[s.domain] + "\")] [partitioning(\"integer\")] [outputtopology(\"" + (s.domain == 1 ? "line" : "triangle_cw") + "\")] [outputcontrolpoints(" + n + ")] [patchconstantfunc(\"patch\")]\nC main(InputPatch<V, " + n +
                             "> v, uint i : SV_OutputControlPointID) {\n    C c;\n" + points + "    return c;\n}\n",
                         "feeding", "hs_5_0");
    Shader made(code);
    if (!same(made.out, s.in) || !same(made.patch, s.patch)) throw Refused{"the judge cannot make the patch it wants"};
    return code;
}

// ---- What every shader finds bound ----

// The same numbers as OpOS's tests make elsewhere (splitmix64).
struct Random {
    uint64_t state;
    uint64_t next() {
        uint64_t z = state += 0x9e3779b97f4a7c15ull;
        z = (z ^ (z >> 30)) * 0xbf58476d1ce4e5b9ull;
        z = (z ^ (z >> 27)) * 0x94d049bb133111ebull;
        return z ^ (z >> 31);
    }
    uint32_t below(uint32_t n) { return uint32_t((next() >> 32) * n >> 32); }
    // A quarter, not 0, from -8 to 8.
    float small() { float f = float(1 + below(32)) / 4; return below(2) ? -f : f; }
    // Of any size, often one at an edge.
    uint32_t whole() {
        static const uint32_t EDGES[] = {0, 1, 0xffffffff, 0x80000000, 0x7fffffff, 31, 32, 33, 0xffff, 0x10000, 0xffffff00, 0x80000001};
        if (!below(4)) return EDGES[below(12)];
        uint32_t v = uint32_t(next() >> 32) >> below(32);
        return below(2) ? 0 - v : v;
    }
    Bytes smalls(uint32_t n) { Bytes b; while (n--) { float f = small(); put(b, &f, 4); } return b; }
    Bytes wholes(uint32_t n) { Bytes b; while (n--) put32(b, whole()); return b; }
    Bytes bytes(uint32_t n) { Bytes b; while (n--) b.push_back(uint8_t(next() >> 56)); return b; }
    Bytes parts(uint32_t n) { Bytes b; while (n--) { float f = float(below(17)) / 16; put(b, &f, 4); } return b; } // 0 to 1
    Bytes halves(uint32_t n) { // as half floats
        Bytes b;
        while (n--) {
            float f = small();
            uint32_t w;
            memcpy(&w, &f, 4);
            uint16_t h = uint16_t((w >> 16 & 0x8000) | (((w >> 23 & 255) - 112) << 10) | (w >> 13 & 0x3ff));
            put(b, &h, 2);
        }
        return b;
    }
};

// A texture's shape; its bytes lie layer by layer, in each mip by mip, slice by slice.
struct Shape {
    int dims;
    DXGI_FORMAT format;
    uint32_t texel, w, h, d, mips, layers, samples;
    bool cube;
    uint32_t wide(uint32_t mip) const { return std::max(w >> mip, 1u); }
    uint32_t high(uint32_t mip) const { return std::max(h >> mip, 1u); }
    uint32_t deep(uint32_t mip) const { return std::max(d >> mip, 1u); }
    uint32_t texels() const {
        uint32_t n = 0;
        for (uint32_t m = 0; m < mips; m++) n += wide(m) * high(m) * deep(m);
        return n * layers * samples;
    }
};

struct Storage { // one of u0 to u7
    Com<ID3D11Resource> resource;
    Com<ID3D11UnorderedAccessView> view;
    Shape shape; // of a buffer: dims 0, w bytes
    Bytes start;
};
static const uint32_t COUNTERS[9] = {~0u, 5, ~0u, ~0u, 0, 40, ~0u, ~0u, ~0u};
static const uint32_t RESULTS = 16384, STREAM = 4 << 20, PATCHES = 1 << 20;

// The stages have the same methods with other names.
#define EACH_STAGE(X) X(VS) X(HS) X(DS) X(GS) X(PS) X(CS)

struct Judge {
    Com<ID3D11Device> device;
    Com<ID3D11DeviceContext> context;
    Com<ID3D11InfoQueue> infos;
    Com<ID3D11Buffer> constants[3], vertices, streams[4], unpacked, seen;
    Com<ID3D11ShaderResourceView> views[16];
    Com<ID3D11SamplerState> samplers[5];
    Com<ID3D11UnorderedAccessView> unpacked_view, seen_view;
    Com<ID3D11RasterizerState> raster;
    Com<ID3D11DepthStencilState> depth;
    Com<ID3D11VertexShader> whole_target, plain_vertex;
    Com<ID3D11InputLayout> plain_layout;
    Com<ID3D11ComputeShader> unpack[3];
    Storage storage[8];
    Chunks world;

    Judge() {
        D3D_FEATURE_LEVEL want[] = {D3D_FEATURE_LEVEL_12_1, D3D_FEATURE_LEVEL_12_0, D3D_FEATURE_LEVEL_11_1}, got;
        HRESULT hr = E_FAIL;
        for (UINT flags = getenv("JUDGE_DEBUG") ? D3D11_CREATE_DEVICE_DEBUG : 0;; flags = 0) {
            hr = D3D11CreateDevice(nullptr, D3D_DRIVER_TYPE_WARP, nullptr, flags, want, 3, D3D11_SDK_VERSION, &device, &got, &context);
            if (SUCCEEDED(hr) || !flags) break;
            printf("no debug layer (%08lx)\n", long(hr));
        }
        need(hr, "device");
        device->QueryInterface(__uuidof(ID3D11InfoQueue), reinterpret_cast<void **>(&infos));
        D3D11_RASTERIZER_DESC r = {D3D11_FILL_SOLID, D3D11_CULL_NONE, FALSE, 0, 0, 0, TRUE, TRUE, FALSE, FALSE};
        need(device->CreateRasterizerState(&r, &raster), "rasterizer state");
        D3D11_DEPTH_STENCIL_DESC d = {};
        d.DepthEnable = TRUE;
        d.DepthWriteMask = D3D11_DEPTH_WRITE_MASK_ALL;
        d.DepthFunc = D3D11_COMPARISON_ALWAYS;
        need(device->CreateDepthStencilState(&d, &depth), "depth state");
        make_fixed();
        make_buffers();
        make_textures();
        make_samplers();
        make_storage();
        record_pixels();
    }

    // ---- Making things ----

    Com<ID3D11Buffer> buffer(const Bytes *data, uint32_t size, UINT bind, UINT misc = 0, UINT stride = 0, D3D11_USAGE usage = D3D11_USAGE_DEFAULT) {
        D3D11_BUFFER_DESC d = {size, usage, bind, usage == D3D11_USAGE_STAGING ? UINT(D3D11_CPU_ACCESS_READ) : 0, misc, stride};
        D3D11_SUBRESOURCE_DATA init = {data ? data->data() : nullptr, 0, 0};
        Com<ID3D11Buffer> b;
        need(device->CreateBuffer(&d, data ? &init : nullptr, &b), "buffer");
        return b;
    }
    Com<ID3D11Resource> texture(const Shape &s, UINT bind, const Bytes *data, bool staging = false) {
        vector<D3D11_SUBRESOURCE_DATA> init;
        if (data) each(s, [&](uint32_t, uint32_t mip, uint32_t at) { init.push_back({&(*data)[at], s.wide(mip) * s.texel, s.wide(mip) * s.high(mip) * s.texel}); });
        D3D11_USAGE usage = staging ? D3D11_USAGE_STAGING : D3D11_USAGE_DEFAULT;
        UINT access = staging ? D3D11_CPU_ACCESS_READ : 0;
        Com<ID3D11Resource> r;
        if (s.dims == 1) {
            D3D11_TEXTURE1D_DESC d = {s.w, s.mips, s.layers, s.format, usage, bind, access, 0};
            need(device->CreateTexture1D(&d, data ? init.data() : nullptr, reinterpret_cast<ID3D11Texture1D **>(&r)), "texture");
        } else if (s.dims == 2) {
            D3D11_TEXTURE2D_DESC d = {s.w, s.h, s.mips, s.layers, s.format, {s.samples, s.samples > 1 ? UINT(D3D11_STANDARD_MULTISAMPLE_PATTERN) : 0}, usage, bind, access, UINT(s.cube && !staging ? D3D11_RESOURCE_MISC_TEXTURECUBE : 0)};
            need(device->CreateTexture2D(&d, data ? init.data() : nullptr, reinterpret_cast<ID3D11Texture2D **>(&r)), "texture");
        } else {
            D3D11_TEXTURE3D_DESC d = {s.w, s.h, s.d, s.mips, s.format, usage, bind, access, 0};
            need(device->CreateTexture3D(&d, data ? init.data() : nullptr, reinterpret_cast<ID3D11Texture3D **>(&r)), "texture");
        }
        return r;
    }
    // Every subresource in the order of its number, with where its bytes begin.
    static void each(const Shape &s, const std::function<void(uint32_t, uint32_t, uint32_t)> &f) {
        for (uint32_t l = 0, at = 0; l < s.layers; l++)
            for (uint32_t m = 0; m < s.mips; at += s.wide(m) * s.high(m) * s.deep(m) * s.texel, m++) f(l * s.mips + m, m, at);
    }
    Com<ID3D11ShaderResourceView> view(ID3D11Resource *r, const D3D11_SHADER_RESOURCE_VIEW_DESC *d = nullptr) {
        Com<ID3D11ShaderResourceView> v;
        need(device->CreateShaderResourceView(r, d, &v), "resource view");
        return v;
    }
    static D3D11_SHADER_RESOURCE_VIEW_DESC elements(DXGI_FORMAT format, UINT first, UINT count, UINT flags = 0) {
        D3D11_SHADER_RESOURCE_VIEW_DESC d = {};
        d.Format = format;
        d.ViewDimension = D3D11_SRV_DIMENSION_BUFFEREX;
        d.BufferEx.FirstElement = first;
        d.BufferEx.NumElements = count;
        d.BufferEx.Flags = flags;
        return d;
    }
    Com<ID3D11UnorderedAccessView> storage_view(ID3D11Resource *r, DXGI_FORMAT format, UINT count, UINT flags) {
        D3D11_UNORDERED_ACCESS_VIEW_DESC d = {};
        d.Format = format;
        d.ViewDimension = D3D11_UAV_DIMENSION_BUFFER;
        d.Buffer.NumElements = count;
        d.Buffer.Flags = flags;
        Com<ID3D11UnorderedAccessView> v;
        need(device->CreateUnorderedAccessView(r, count ? &d : nullptr, &v), "storage view");
        return v;
    }
    Com<ID3D11VertexShader> vertex_shader(const Bytes &code) {
        Com<ID3D11VertexShader> s;
        need(device->CreateVertexShader(code.data(), code.size(), nullptr, &s), "vertex shader");
        return s;
    }
    Com<ID3D11PixelShader> pixel_shader(const Bytes &code) {
        Com<ID3D11PixelShader> s;
        need(device->CreatePixelShader(code.data(), code.size(), nullptr, &s), "pixel shader");
        return s;
    }
    Com<ID3D11InputLayout> layout(const Bytes &code) {
        D3D11_INPUT_ELEMENT_DESC d[] = {
            {"P", 0, DXGI_FORMAT_R32G32B32A32_FLOAT, 0, 0, D3D11_INPUT_PER_VERTEX_DATA, 0},
            {"N", 0, DXGI_FORMAT_R32G32B32A32_UINT, 0, 16, D3D11_INPUT_PER_VERTEX_DATA, 0},
        };
        Com<ID3D11InputLayout> l;
        need(device->CreateInputLayout(d, 2, code.data(), code.size(), &l), "input layout");
        return l;
    }

    // ---- Reading back ----

    Bytes read(ID3D11Buffer *b, uint32_t size) {
        Com<ID3D11Buffer> s = buffer(nullptr, size, 0, 0, 0, D3D11_USAGE_STAGING);
        D3D11_BOX box = {0, 0, 0, size, 1, 1};
        context->CopySubresourceRegion(s, 0, 0, 0, 0, b, 0, &box);
        D3D11_MAPPED_SUBRESOURCE m;
        need(context->Map(s, 0, D3D11_MAP_READ, 0, &m), "map");
        Bytes out(static_cast<uint8_t *>(m.pData), static_cast<uint8_t *>(m.pData) + size);
        context->Unmap(s, 0);
        return out;
    }
    Bytes read(ID3D11Resource *r, const Shape &shape) {
        if (shape.samples > 1) return read_samples(r, shape);
        Com<ID3D11Resource> s = texture(shape, 0, nullptr, true);
        context->CopyResource(s, r);
        Bytes out;
        each(shape, [&](uint32_t sub, uint32_t mip, uint32_t) {
            D3D11_MAPPED_SUBRESOURCE m;
            need(context->Map(s, sub, D3D11_MAP_READ, 0, &m), "map");
            for (uint32_t z = 0; z < shape.deep(mip); z++)
                for (uint32_t y = 0; y < shape.high(mip); y++) put(out, static_cast<uint8_t *>(m.pData) + z * m.DepthPitch + y * m.RowPitch, shape.wide(mip) * shape.texel);
            context->Unmap(s, sub);
        });
        return out;
    }
    // Several samples can only be read by a shader; as integers, so no bit is lost.
    Bytes read_samples(ID3D11Resource *r, const Shape &shape) {
        int way = shape.format == DXGI_FORMAT_R8G8B8A8_TYPELESS ? 0 : shape.format == DXGI_FORMAT_R32_TYPELESS ? 1 : 2;
        static const DXGI_FORMAT FORMATS[] = {DXGI_FORMAT_R8G8B8A8_UINT, DXGI_FORMAT_R32_UINT, DXGI_FORMAT_R32G32B32A32_UINT};
        D3D11_SHADER_RESOURCE_VIEW_DESC d = {};
        d.Format = FORMATS[way];
        d.ViewDimension = D3D11_SRV_DIMENSION_TEXTURE2DMSARRAY;
        d.Texture2DMSArray.ArraySize = shape.layers;
        Com<ID3D11ShaderResourceView> v = view(r, &d);
        context->ClearState();
        context->CSSetShader(unpack[way], nullptr, 0);
        context->CSSetShaderResources(0, 1, &v);
        context->CSSetUnorderedAccessViews(0, 1, &unpacked_view, nullptr);
        context->Dispatch(1, 1, shape.layers);
        context->ClearState();
        return read(unpacked, shape.texels() * shape.texel);
    }

    // ---- The world ----

    void make_fixed() {
        whole_target = vertex_shader(compile(R"(
            struct Out { float4 at : SV_Position; float4 a : A; float4 b : B; nointerpolation uint4 n : N; float4 c : C; float4 d : D; };
            Out main(uint v : SV_VertexID) {
                float x = v == 1 ? 2 : 0, y = v == 2 ? 2 : 0; // 0 to 1 over the target
                Out o;
                o.at = float4(x - 1, 1 - y, 0.25 + x * 0.25 + y * 0.125, 1);
                o.a = float4(x, y, 1 - x * 3 + y, x * 4 + y * 8 - 5);
                o.b = float4(x * 8 - 4, y * 8 - 4, (x - y) * 4, (x + y) * 4 - 4);
                o.n = uint4(5, 2, 0x80000001, -100) + v;
                o.c = float4(y * 2 - 1, x * 2 - 1, x * 16, y * 16);
                o.d = float4(x * 16, y * 16, x + y, y - x);
                return o;
            })", "whole target", "vs_5_0"));
        Bytes code = compile(R"(
            struct Out { float4 p : SV_Position; float4 a : A; nointerpolation uint4 n : N; };
            Out main(float4 p : P, uint4 n : N) { Out o = { p, p * 0.5 + 1, n }; return o; })", "plain vertex", "vs_5_0");
        plain_vertex = vertex_shader(code);
        plain_layout = layout(code);
        for (int way = 0; way < 3; way++) {
            string w = number(way);
            D3D_SHADER_MACRO macros[] = {{"WAY", w.c_str()}, {nullptr, nullptr}};
            Bytes b = compile(R"(
                Texture2DMSArray<uint4, 4> t : register(t0);
                RWByteAddressBuffer o : register(u0);
                [numthreads(8, 8, 1)] void main(uint3 i : SV_DispatchThreadID) {
                    for (uint s = 0; s < 4; s++) {
                        uint at = (i.z * 64 + i.y * 8 + i.x) * 4 + s;
                        uint4 v = t.Load(i, s);
                #if WAY == 0
                        o.Store(at * 4, v.x | v.y << 8 | v.z << 16 | v.w << 24);
                #elif WAY == 1
                        o.Store(at * 4, v.x);
                #else
                        o.Store4(at * 16, v);
                #endif
                    }
                })", "unpack", "cs_5_0", 0, macros);
            need(device->CreateComputeShader(b.data(), b.size(), nullptr, &unpack[way]), "unpack");
        }
        unpacked = buffer(nullptr, 65536, D3D11_BIND_UNORDERED_ACCESS, D3D11_RESOURCE_MISC_BUFFER_ALLOW_RAW_VIEWS);
        unpacked_view = storage_view(unpacked, DXGI_FORMAT_R32_TYPELESS, 16384, D3D11_BUFFER_UAV_FLAG_RAW);
        seen = buffer(nullptr, PATCHES, D3D11_BIND_UNORDERED_ACCESS, D3D11_RESOURCE_MISC_BUFFER_ALLOW_RAW_VIEWS);
        seen_view = storage_view(seen, DXGI_FORMAT_R32_TYPELESS, PATCHES / 4, D3D11_BUFFER_UAV_FLAG_RAW);
        bound[8] = seen_view;
        for (auto &s : streams) s = buffer(nullptr, STREAM, D3D11_BIND_STREAM_OUTPUT);
    }

    void make_buffers() {
        Random r = {1};
        Bytes f = r.smalls(64), g, n;
        for (int i = 0; i < 16; i++) {
            float v;
            memcpy(&v, &f[i * 4], 4);
            v = v * 2 + 1;
            put(g, &v, 4);
        }
        for (uint32_t v : {0u, 1u, 2u, 3u, 3u, 1u, 2u, 0u, 0x80000000u, 0xffffffffu, 31u, 32u, 0x7fffffffu, 0u, 1u, 0xffffff9cu}) put32(n, v);
        put(n, r.wholes(48).data(), 192);
        const Bytes *all[] = {&f, &n, &g};
        for (uint8_t i = 0; i < 3; i++) {
            constants[i] = buffer(all[i], uint32_t(all[i]->size()), D3D11_BIND_CONSTANT_BUFFER);
            world.push_back({'b', i, *all[i]});
        }
        Bytes p = r.smalls(128), q = r.wholes(128), both;
        for (int i = 0; i < 32; i++) {
            put(both, &p[i * 16], 16);
            put(both, &q[i * 16], 16);
        }
        vertices = buffer(&both, 1024, D3D11_BIND_VERTEX_BUFFER);
        world.push_back({'i', 32, p});
        world.push_back({'i', 33, q});

        Bytes things;
        for (int i = 0; i < 32; i++) {
            put(things, r.smalls(4).data(), 16);
            put(things, r.wholes(3).data(), 12);
            put(things, r.smalls(1).data(), 4);
        }
        Bytes raw = r.smalls(128);
        put(raw, r.wholes(128).data(), 512);
        struct { uint8_t t; Bytes data; UINT misc, stride; D3D11_SHADER_RESOURCE_VIEW_DESC view; } list[] = {
            {0, r.smalls(256), 0, 0, elements(DXGI_FORMAT_R32G32B32A32_FLOAT, 0, 64)},
            {1, things, D3D11_RESOURCE_MISC_BUFFER_STRUCTURED, 32, elements(DXGI_FORMAT_UNKNOWN, 0, 32)},
            {2, raw, D3D11_RESOURCE_MISC_BUFFER_ALLOW_RAW_VIEWS, 0, elements(DXGI_FORMAT_R32_TYPELESS, 0, 256, D3D11_BUFFEREX_SRV_FLAG_RAW)},
            {15, r.bytes(128), 0, 0, elements(DXGI_FORMAT_R8G8B8A8_UINT, 0, 32)},
        };
        for (auto &l : list) {
            views[l.t] = view(buffer(&l.data, uint32_t(l.data.size()), D3D11_BIND_SHADER_RESOURCE, l.misc, l.stride), &l.view);
            world.push_back({'t', l.t, l.data});
        }
    }

    void make_textures() {
        Random r = {2};
        const DXGI_FORMAT F4 = DXGI_FORMAT_R32G32B32A32_FLOAT, H4 = DXGI_FORMAT_R16G16B16A16_FLOAT, B4 = DXGI_FORMAT_R8G8B8A8_UNORM, F1 = DXGI_FORMAT_R32_FLOAT;
        struct { uint8_t t; Shape s; char fill; } list[] = {
            {3, {2, B4, 4, 16, 8, 1, 5, 1, 1, false}, 'b'},
            {4, {2, F4, 16, 8, 8, 1, 4, 3, 1, false}, 'f'},
            {5, {3, H4, 8, 8, 4, 4, 4, 1, 1, false}, 'h'},
            {6, {2, B4, 4, 8, 8, 1, 4, 6, 1, true}, 'b'},
            {7, {2, B4, 4, 8, 8, 1, 4, 12, 1, true}, 'b'},
            {8, {2, DXGI_FORMAT_R32G32B32A32_UINT, 16, 8, 8, 1, 1, 1, 1, false}, 'n'},
            {9, {2, DXGI_FORMAT_R8G8B8A8_TYPELESS, 4, 8, 8, 1, 1, 1, 4, false}, 'b'},
            {10, {1, F1, 4, 16, 1, 1, 5, 1, 1, false}, 'f'},
            {11, {1, F1, 4, 16, 1, 1, 5, 3, 1, false}, 'f'},
            {12, {2, F1, 4, 16, 16, 1, 5, 1, 1, false}, 'p'},
            {13, {2, DXGI_FORMAT_R8G8B8A8_SINT, 4, 8, 8, 1, 1, 1, 1, false}, 'b'},
            {14, {2, DXGI_FORMAT_R8G8B8A8_TYPELESS, 4, 8, 8, 1, 1, 2, 4, false}, 'b'},
        };
        for (auto &l : list) {
            uint32_t bytes = l.s.texels() * l.s.texel;
            Bytes data = l.fill == 'b' ? r.bytes(bytes) : l.fill == 'f' ? r.smalls(bytes / 4) : l.fill == 'h' ? r.halves(bytes / 2) : l.fill == 'p' ? r.parts(bytes / 4) : r.wholes(bytes / 4);
            world.push_back({'t', l.t, data});
            if (l.s.samples > 1) {
                views[l.t] = draw_samples(l.s, data);
                continue;
            }
            D3D11_SHADER_RESOURCE_VIEW_DESC d = {};
            d.Format = l.s.format;
            d.ViewDimension = l.t == 6 ? D3D11_SRV_DIMENSION_TEXTURECUBE : D3D11_SRV_DIMENSION_TEXTURECUBEARRAY;
            d.TextureCubeArray.MipLevels = l.s.mips;
            if (l.t == 7) d.TextureCubeArray.NumCubes = 2;
            views[l.t] = view(texture(l.s, D3D11_BIND_SHADER_RESOURCE, &data), l.s.cube ? &d : nullptr);
        }
    }
    // A texture of four samples, each drawn on its own.
    Com<ID3D11ShaderResourceView> draw_samples(const Shape &s, const Bytes &data) {
        static const char *TEXT = R"(
            Buffer<uint4> b : register(t0);
            uint4 main(float4 at : SV_Position, uint s : SV_SampleIndex) : SV_Target { return b[(uint(at.y) * 8 + uint(at.x)) * 4 + s]; })";
        Com<ID3D11PixelShader> shader = pixel_shader(compile(TEXT, "samples", "ps_5_0"));
        Com<ID3D11Resource> t = texture(s, D3D11_BIND_SHADER_RESOURCE | D3D11_BIND_RENDER_TARGET, nullptr);
        Com<ID3D11Buffer> from = buffer(&data, uint32_t(data.size()), D3D11_BIND_SHADER_RESOURCE);
        for (UINT layer = 0; layer < s.layers; layer++) {
            D3D11_SHADER_RESOURCE_VIEW_DESC d = elements(DXGI_FORMAT_R8G8B8A8_UINT, layer * 256, 256);
            Com<ID3D11ShaderResourceView> v = view(from, &d);
            Com<ID3D11RenderTargetView> target = target_view(t, DXGI_FORMAT_R8G8B8A8_UINT, 4, layer);
            context->ClearState();
            context->PSSetShaderResources(0, 1, &v);
            context->OMSetRenderTargets(1, &target, nullptr);
            draw_target(shader);
        }
        if (read(t, s) != data) throw Refused{"the samples were not drawn as asked"};
        D3D11_SHADER_RESOURCE_VIEW_DESC d = {};
        d.Format = DXGI_FORMAT_R8G8B8A8_UNORM;
        d.ViewDimension = s.layers > 1 ? D3D11_SRV_DIMENSION_TEXTURE2DMSARRAY : D3D11_SRV_DIMENSION_TEXTURE2DMS;
        if (s.layers > 1) d.Texture2DMSArray.ArraySize = s.layers;
        return view(t, &d);
    }
    Com<ID3D11RenderTargetView> target_view(ID3D11Resource *r, DXGI_FORMAT format, UINT samples, UINT layer = 0) {
        D3D11_RENDER_TARGET_VIEW_DESC d = {};
        d.Format = format;
        d.ViewDimension = samples > 1 ? D3D11_RTV_DIMENSION_TEXTURE2DMSARRAY : D3D11_RTV_DIMENSION_TEXTURE2D;
        if (samples > 1) {
            d.Texture2DMSArray.FirstArraySlice = layer;
            d.Texture2DMSArray.ArraySize = 1;
        }
        Com<ID3D11RenderTargetView> v;
        need(device->CreateRenderTargetView(r, &d, &v), "target view");
        return v;
    }

    void make_samplers() {
        const D3D11_TEXTURE_ADDRESS_MODE W = D3D11_TEXTURE_ADDRESS_WRAP, M = D3D11_TEXTURE_ADDRESS_MIRROR, C = D3D11_TEXTURE_ADDRESS_CLAMP;
        const float M0 = 0, M1 = D3D11_FLOAT32_MAX;
        D3D11_SAMPLER_DESC list[] = {
            {D3D11_FILTER_MIN_MAG_MIP_POINT, W, W, W, 0, 1, D3D11_COMPARISON_NEVER, {}, M0, M1},
            {D3D11_FILTER_MIN_MAG_LINEAR_MIP_POINT, C, C, C, 0, 1, D3D11_COMPARISON_NEVER, {}, M0, M1},
            {D3D11_FILTER_MIN_MAG_MIP_LINEAR, W, M, C, 0, 1, D3D11_COMPARISON_NEVER, {}, M0, M1},
            {D3D11_FILTER_COMPARISON_MIN_MAG_LINEAR_MIP_POINT, C, C, C, 0, 1, D3D11_COMPARISON_LESS_EQUAL, {}, M0, M1},
            {D3D11_FILTER_COMPARISON_MIN_MAG_MIP_POINT, W, W, W, 0, 1, D3D11_COMPARISON_GREATER, {}, M0, M1},
        };
        for (int i = 0; i < 5; i++) need(device->CreateSamplerState(&list[i], &samplers[i]), "sampler");
    }

    void make_storage() {
        Random r = {3};
        const UINT S = D3D11_RESOURCE_MISC_BUFFER_STRUCTURED, U = D3D11_BIND_UNORDERED_ACCESS;
        auto keep = [&](int i, Shape s, const Bytes &start, UINT misc = 0, UINT stride = 0, DXGI_FORMAT format = DXGI_FORMAT_UNKNOWN, UINT count = 0, UINT flags = 0) {
            Storage &u = storage[i];
            u.shape = s;
            u.start = start;
            if (s.dims) u.resource = texture(s, U, &start);
            else {
                Com<ID3D11Buffer> b = buffer(&start, s.w, U, misc, stride);
                b->QueryInterface(__uuidof(ID3D11Resource), reinterpret_cast<void **>(&u.resource));
            }
            u.view = storage_view(u.resource, format, count, flags);
            world.push_back({'u', uint8_t(i), start});
            if (COUNTERS[i] != ~0u) world.push_back({'c', uint8_t(i), Bytes(reinterpret_cast<const uint8_t *>(&COUNTERS[i]), reinterpret_cast<const uint8_t *>(&COUNTERS[i] + 1))});
        };
        auto flat = [](uint32_t bytes) { return Shape{0, DXGI_FORMAT_UNKNOWN, 1, bytes, 1, 1, 1, 1, 1, false}; };
        keep(0, flat(RESULTS), Bytes(RESULTS), D3D11_RESOURCE_MISC_BUFFER_ALLOW_RAW_VIEWS, 0, DXGI_FORMAT_R32_TYPELESS, RESULTS / 4, D3D11_BUFFER_UAV_FLAG_RAW);
        keep(1, flat(1024), r.wholes(256), S, 16, DXGI_FORMAT_UNKNOWN, 64, D3D11_BUFFER_UAV_FLAG_COUNTER);
        keep(2, {2, DXGI_FORMAT_R32_UINT, 4, 16, 16, 1, 1, 1, 1, false}, r.wholes(256));
        keep(3, flat(256), r.wholes(64), 0, 0, DXGI_FORMAT_R32_SINT, 64);
        keep(4, flat(256), r.wholes(64), S, 4, DXGI_FORMAT_UNKNOWN, 64, D3D11_BUFFER_UAV_FLAG_APPEND);
        keep(5, flat(256), r.wholes(64), S, 4, DXGI_FORMAT_UNKNOWN, 64, D3D11_BUFFER_UAV_FLAG_APPEND);
        keep(6, {2, DXGI_FORMAT_R32G32B32A32_FLOAT, 16, 8, 8, 1, 1, 3, 1, false}, r.smalls(768));
        keep(7, {3, DXGI_FORMAT_R32_FLOAT, 4, 8, 4, 4, 1, 1, 1, false}, r.smalls(128));
    }

    // What the fixed triangle gives a pixel shader, as WARP itself says.
    void record_pixels() {
        static const string HEAD = "#define NO_WORLD\n#include \"world.hlsl\"\n";
        Bytes all = compile(HEAD + R"(
            struct T { uint4 t[6] : SV_Target; };
            T main(Pixel p) {
                T t;
                t.t[0] = asuint(p.at); t.t[1] = asuint(p.a); t.t[2] = asuint(p.b); t.t[3] = p.n; t.t[4] = asuint(p.c); t.t[5] = asuint(p.d);
                return t;
            })", "inputs", "ps_5_0");
        Bytes centroid = compile(HEAD + "uint4 main(Pixel p) : SV_Target { return asuint(p.c); }", "centroid", "ps_5_0");
        for (int step = 0; step < 3; step++)
            for (Chunk &c : pixels(Shader(step < 2 ? all : centroid), step ? 4 : 1)) {
                if (c.kind != 'o') continue;
                if (step == 2) { // the same for all samples of a pixel
                    Bytes one;
                    for (int i = 0; i < 64; i++) put(one, &c.data[i * 64], 16);
                    c.data = one;
                }
                world.push_back({'i', uint8_t(c.index + (step == 0 ? 0 : step == 1 ? 16 : 22)), c.data});
            }
    }

    // ---- Running ----

    // Everything as at the start, bound for all stages.
    void reset(const Shader &s) {
        context->ClearState();
        for (Storage &u : storage) {
            if (!u.shape.dims) context->UpdateSubresource(u.resource, 0, nullptr, u.start.data(), 0, 0);
            else each(u.shape, [&](uint32_t sub, uint32_t mip, uint32_t at) { context->UpdateSubresource(u.resource, sub, nullptr, &u.start[at], u.shape.wide(mip) * u.shape.texel, u.shape.wide(mip) * u.shape.high(mip) * u.shape.texel); });
        }
        own_storage = Storage();
        if (s.stride0) { // it declares u0 as a structured buffer of its own
            uint32_t count = RESULTS / s.stride0;
            Bytes zeros(count * s.stride0);
            Com<ID3D11Buffer> b = buffer(&zeros, uint32_t(zeros.size()), D3D11_BIND_UNORDERED_ACCESS, D3D11_RESOURCE_MISC_BUFFER_STRUCTURED, s.stride0);
            own_storage.view = storage_view(b, DXGI_FORMAT_UNKNOWN, count, 0);
            own_storage.shape.w = uint32_t(zeros.size());
        }
        for (int i = 0; i < 8; i++) bound[i] = i || !s.stride0 ? storage[i].view : own_storage.view;
#define BIND(X)                                                                                       \
    context->X##SetConstantBuffers(0, 3, reinterpret_cast<ID3D11Buffer **>(constants));               \
    context->X##SetShaderResources(0, 16, reinterpret_cast<ID3D11ShaderResourceView **>(views));      \
    context->X##SetSamplers(0, 5, reinterpret_cast<ID3D11SamplerState **>(samplers));
        EACH_STAGE(BIND)
#undef BIND
    }
    Storage own_storage;
    ID3D11UnorderedAccessView *bound[9] = {};

    // What the storage from `first` on holds now, where that is not what it began with.
    void changes(Chunks &to, int first) {
        for (uint8_t i = uint8_t(first); i < 8; i++) {
            Storage &u = storage[i];
            Bytes now;
            if (!i && own_storage.view) {
                Com<ID3D11Resource> r;
                own_storage.view->GetResource(&r);
                now = read(static_cast<ID3D11Buffer *>(static_cast<ID3D11Resource *>(r)), own_storage.shape.w);
                now.resize(RESULTS);
            } else if (!u.shape.dims) now = read(static_cast<ID3D11Buffer *>(static_cast<ID3D11Resource *>(u.resource)), u.shape.w);
            else now = read(u.resource, u.shape);
            if (now != u.start) to.push_back({'u', i, now});
            if (COUNTERS[i] == ~0u) continue;
            Com<ID3D11Buffer> count = buffer(nullptr, 16, D3D11_BIND_VERTEX_BUFFER);
            context->CopyStructureCount(count, 0, u.view);
            Bytes c = read(count, 4);
            if (memcmp(c.data(), &COUNTERS[i], 4)) to.push_back({'c', i, c});
        }
    }

    Chunks compute(const Shader &s) {
        Com<ID3D11ComputeShader> shader;
        need(device->CreateComputeShader(s.data(), s.size(), nullptr, &shader), "compute shader");
        reset(s);
        context->CSSetShader(shader, nullptr, 0);
        context->CSSetUnorderedAccessViews(0, 8, bound, COUNTERS);
        context->Dispatch(2, 1, 1);
        Chunks out;
        changes(out, 0);
        return out;
    }

    // A triangle over the whole 8 x 8 target. It just fits a viewport twice as
    // wide and high: WARP cuts one that does not in two, and shades the pixels
    // where they meet twice, each time with some of the samples.
    void draw_target(ID3D11PixelShader *shader) {
        D3D11_VIEWPORT v = {0, 0, 16, 16, 0, 1};
        D3D11_RECT inside = {0, 0, 8, 8};
        context->RSSetViewports(1, &v);
        context->RSSetScissorRects(1, &inside);
        context->RSSetState(raster);
        context->OMSetDepthStencilState(depth, 0);
        context->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        context->VSSetShader(whole_target, nullptr, 0);
        context->PSSetShader(shader, nullptr, 0);
        context->Draw(3, 0);
    }
    Chunks pixels(const Shader &s, uint32_t samples) {
        Com<ID3D11PixelShader> shader = pixel_shader(s.code);
        Com<ID3D11Resource> targets[8], z;
        Com<ID3D11RenderTargetView> target_views[8];
        Com<ID3D11DepthStencilView> z_view;
        Shape shape = {2, DXGI_FORMAT_R32G32B32A32_TYPELESS, 16, 8, 8, 1, 1, 1, samples, false}, z_shape = shape;
        z_shape.format = DXGI_FORMAT_R32_TYPELESS;
        z_shape.texel = 4;
        reset(s);
        UINT count = 0;
        for (const Element &e : s.out) {
            if (e.reg >= 8) continue; // depth, coverage
            static const DXGI_FORMAT FORMATS[] = {DXGI_FORMAT_R32G32B32A32_UINT, DXGI_FORMAT_R32G32B32A32_SINT, DXGI_FORMAT_R32G32B32A32_FLOAT};
            targets[e.reg] = texture(shape, D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE, nullptr);
            target_views[e.reg] = target_view(targets[e.reg], FORMATS[e.type - 1], samples);
            const float zero[4] = {};
            context->ClearRenderTargetView(target_views[e.reg], zero);
            count = std::max(count, e.reg + 1);
        }
        z = texture(z_shape, D3D11_BIND_DEPTH_STENCIL | D3D11_BIND_SHADER_RESOURCE, nullptr);
        D3D11_DEPTH_STENCIL_VIEW_DESC d = {};
        d.Format = DXGI_FORMAT_D32_FLOAT;
        d.ViewDimension = samples > 1 ? D3D11_DSV_DIMENSION_TEXTURE2DMS : D3D11_DSV_DIMENSION_TEXTURE2D;
        need(device->CreateDepthStencilView(z, &d, &z_view), "depth view");
        context->ClearDepthStencilView(z_view, D3D11_CLEAR_DEPTH, 0.5f, 0);
        bool stores = count <= 4;
        context->OMSetRenderTargetsAndUnorderedAccessViews(count, reinterpret_cast<ID3D11RenderTargetView **>(target_views), z_view, stores ? 4 : count, stores ? 4 : 0, stores ? bound + 4 : nullptr, stores ? COUNTERS + 4 : nullptr);
        draw_target(shader);
        context->OMSetRenderTargets(0, nullptr, nullptr);
        Chunks out;
        for (uint8_t i = 0; i < 8; i++)
            if (targets[i]) out.push_back({'o', i, read(targets[i], shape)});
        out.push_back({'d', 0, read(z, z_shape)});
        if (stores) changes(out, 4);
        return out;
    }

    // Draws with the last stage before the rasterizer, `s`, streamed out: a
    // record is its output registers in the order of the signature, tight.
    // `points` are the vertices of a primitive it gives.
    Chunks stream(const Shader &s, uint32_t points, const std::function<void()> &draw) {
        vector<D3D11_SO_DECLARATION_ENTRY> entries;
        vector<uint8_t> used;
        UINT strides[4] = {};
        for (uint8_t i = 0; i < 4; i++) {
            if (!bytes_of(s.out, i)) continue;
            strides[used.size()] = bytes_of(s.out, i);
            for (const Element &e : s.out)
                if (e.stream == i) entries.push_back({i, e.name.c_str(), e.index, 0, BYTE(e.count()), BYTE(used.size())});
            used.push_back(i);
        }
        if (used.empty()) throw Refused{"it has no output"};
        Com<ID3D11GeometryShader> shader;
        need(device->CreateGeometryShaderWithStreamOutput(s.data(), s.size(), entries.data(), UINT(entries.size()), strides, UINT(used.size()), D3D11_SO_NO_RASTERIZED_STREAM, nullptr, &shader), "stream output");
        context->GSSetShader(shader, nullptr, 0);
        UINT zeros[4] = {};
        context->SOSetTargets(UINT(used.size()), reinterpret_cast<ID3D11Buffer **>(streams), zeros);
        context->OMSetRenderTargetsAndUnorderedAccessViews(0, nullptr, nullptr, 0, 9, bound, COUNTERS);
        Com<ID3D11Query> queries[4];
        for (size_t i = 0; i < used.size(); i++) {
            D3D11_QUERY_DESC d = {D3D11_QUERY(D3D11_QUERY_SO_STATISTICS_STREAM0 + 2 * used[i]), 0};
            need(device->CreateQuery(&d, &queries[i]), "query");
            context->Begin(queries[i]);
        }
        draw();
        for (size_t i = 0; i < used.size(); i++) context->End(queries[i]);
        context->SOSetTargets(0, nullptr, nullptr);
        Chunks out;
        for (size_t i = 0; i < used.size(); i++) {
            D3D11_QUERY_DATA_SO_STATISTICS n = {};
            while (context->GetData(queries[i], &n, sizeof n, 0) == S_FALSE) Sleep(0);
            if (n.NumPrimitivesWritten != n.PrimitivesStorageNeeded) throw Refused{"it streams out too much"};
            uint32_t bytes = uint32_t(n.NumPrimitivesWritten) * points * strides[i];
            out.push_back({'s', used[i], bytes ? read(streams[i], bytes) : Bytes()});
        }
        return out;
    }
    void draw_vertices(ID3D11VertexShader *shader, ID3D11InputLayout *layout, D3D11_PRIMITIVE_TOPOLOGY topology, UINT instances) {
        UINT stride = 32, zero = 0;
        context->IASetVertexBuffers(0, 1, &vertices, &stride, &zero);
        context->IASetInputLayout(layout);
        context->IASetPrimitiveTopology(topology);
        context->VSSetShader(shader, nullptr, 0);
        context->DrawInstanced(32, instances, 0, 0);
    }

    Chunks vertex(const Shader &s) {
        Com<ID3D11VertexShader> shader = vertex_shader(s.code);
        Com<ID3D11InputLayout> l = layout(s.code);
        reset(s);
        Chunks out = stream(s, 1, [&] { draw_vertices(shader, l, D3D11_PRIMITIVE_TOPOLOGY_POINTLIST, 2); });
        changes(out, 0);
        return out;
    }

    Chunks geometry(const Shader &s) {
        uint32_t in = s.gs_input;
        int topology = in == 1 ? 1 : in == 2 ? 2 : in == 3 ? 4 : in == 6 ? 10 : in == 7 ? 12 : in >= 8 ? 33 + int(in) - 8 : 0;
        reset(s);
        Chunks out = stream(s, s.gs_output == 1 ? 1 : s.gs_output == 3 ? 2 : 3, [&] { draw_vertices(plain_vertex, plain_layout, D3D11_PRIMITIVE_TOPOLOGY(topology), 1); });
        changes(out, 0);
        return out;
    }

    // Draws the vertices as patches through both stages; `domain` streams out.
    Chunks patches(const Shader &hull, const Shader &domain) {
        Com<ID3D11HullShader> h;
        Com<ID3D11DomainShader> d;
        need(device->CreateHullShader(hull.data(), hull.size(), nullptr, &h), "hull shader");
        need(device->CreateDomainShader(domain.data(), domain.size(), nullptr, &d), "domain shader");
        reset(hull);
        const UINT zeros[4] = {};
        context->ClearUnorderedAccessViewUint(seen_view, zeros);
        context->HSSetShader(h, nullptr, 0);
        context->DSSetShader(d, nullptr, 0);
        return stream(domain, std::min(hull.output, 3u), [&] { draw_vertices(plain_vertex, plain_layout, D3D11_PRIMITIVE_TOPOLOGY(32 + hull.points_in), 1); });
    }
    // The patches as a domain shader after `hull` sees them: the places in the
    // domain (i0) and each one's patch (i1) in the order streamed out; the
    // control points, the constants, and whether a domain shader ran, of each patch.
    Chunks patches_seen(const Shader &hull, char kind, uint8_t index, bool all) {
        uint32_t points = bytes_of(hull.out) * hull.points_out, constants = bytes_of(hull.patch), step = 4 + points + constants, count = 32 / hull.points_in;
        if (step * count > PATCHES) throw Refused{"its patches are too large"};
        Shader see(seeing(hull.out, hull.points_out, hull.patch, hull.domain));
        Bytes places = patches(hull, see)[0].data, what = read(seen, step * count);
        Chunks out = {{'i', 0, {}}, {'i', 1, {}}, {kind, index, {}}, {kind, uint8_t(index + 1), {}}, {kind, uint8_t(index + 2), {}}};
        for (size_t at = 0; at < places.size(); at += 16) {
            put(out[0].data, &places[at], 12);
            put(out[1].data, &places[at + 12], 4);
        }
        for (uint32_t i = 0; i < count; i++) {
            const uint8_t *p = &what[i * step];
            put(out[2].data, p + 4 + constants, points);
            put(out[3].data, p + 4, constants);
            put(out[4].data, p, 4);
        }
        if (!all) out.pop_back();
        return out;
    }
    Chunks hull(const Shader &s) {
        Chunks out = patches_seen(s, 's', 0, true);
        changes(out, 0);
        return out;
    }
    Chunks domain(const Shader &s) {
        Shader feed(feeding(s, std::max(s.points_in, 1u)));
        Chunks out = patches(feed, s);
        changes(out, 0);
        Chunks in = patches_seen(feed, 'i', 2, false);
        if (out[0].data.size() / bytes_of(s.out) != in[0].data.size() / 12) throw Refused{"two domain shaders ran on other points"};
        in.insert(in.end(), out.begin(), out.end());
        return in;
    }

    Chunks run(const Shader &s, uint32_t samples) {
        if (s.stage == "cs") return compute(s);
        if (s.stage == "ps") return pixels(s, samples);
        if (s.stage == "vs") return vertex(s);
        if (s.stage == "gs") return geometry(s);
        return s.stage == "hs" ? hull(s) : domain(s);
    }
    // Twice, to see that nothing depends on the order of WARP's threads.
    Chunks judge(const Shader &s, uint32_t samples) {
        if (infos) infos->ClearStoredMessages();
        Chunks first = run(s, samples), second = run(s, samples);
        for (UINT64 i = 0, n = infos ? infos->GetNumStoredMessages() : 0; i < n; i++) {
            SIZE_T size = 0;
            infos->GetMessage(i, nullptr, &size);
            Bytes b(size);
            D3D11_MESSAGE *m = reinterpret_cast<D3D11_MESSAGE *>(b.data());
            if (SUCCEEDED(infos->GetMessage(i, m, &size)) && m->Severity < D3D11_MESSAGE_SEVERITY_INFO) printf("  %s\n", m->pDescription);
        }
        need(device->GetDeviceRemovedReason(), "the device is lost");
        if (!(first == second)) throw Refused{"two runs differ"};
        return first;
    }
};

// ---- Cases ----

struct Case {
    string name;
    Bytes code, runs; // Direct3D 11 takes no model 5.1: there the same file compiled for 5.0 runs
    uint8_t samples;
    bool inexact;
};

// Each model of a shader file with each way to compile it, without equals.
static void compile_cases(const string &path, const string &stem, vector<Case> &to, int &failed) {
    Bytes b = load(path);
    string text(b.begin(), b.end()), stage;
    vector<string> models;
    uint8_t samples = 1;
    bool inexact = false;
    for (size_t at = 0; text.compare(at, 2, "//") == 0;) {
        size_t end = std::min(text.find('\n', at), text.size());
        vector<string> words(1);
        for (char c : text.substr(at + 2, end - at - 2))
            if (!isspace(uint8_t(c))) words.back() += c;
            else if (!words.back().empty()) words.push_back("");
        if (words.back().empty() && words.size() > 1) words.pop_back();
        if (words[0] == "stage" && words.size() > 1) stage = words[1];
        if (words[0] == "models") models.assign(words.begin() + 1, words.end());
        if (words[0] == "samples" && words.size() > 1) samples = uint8_t(atoi(words[1].c_str()));
        if (words[0] == "inexact") inexact = true;
        at = std::min(end + 1, text.size());
    }
    if (stage.empty() || models.empty() || (samples != 1 && samples != 4)) throw Refused{"its first lines do not say stage, models and samples as they must"};
    for (const string &model : models) {
        if (model.size() != 3) throw Refused{"no model " + model};
        // The compiler does not say itself for which model it works, unlike Microsoft's
        // newer one. Model 4.0 has no inputs per sample; there `Pixel::d` is an ordinary one.
        auto as = [&](const string &model, UINT flags) {
            string major = model.substr(0, 1), minor = model.substr(2);
            D3D_SHADER_MACRO macros[] = {{"__SHADER_TARGET_MAJOR", major.c_str()}, {"__SHADER_TARGET_MINOR", minor.c_str()}, {model == "4_0" ? "sample" : nullptr, ""}, {nullptr, nullptr}};
            return compile(text, path, stage + "_" + model, flags, macros);
        };
        vector<Bytes> seen;
        static const struct { const char *name; UINT flags; } WAYS[] = {{"Od", D3DCOMPILE_SKIP_OPTIMIZATION}, {"O1", 0}, {"O3", D3DCOMPILE_OPTIMIZATION_LEVEL3}};
        for (auto &way : WAYS) {
            string name = stem + " " + model + " " + way.name;
            try {
                Bytes code = as(model, way.flags);
                if (std::find(seen.begin(), seen.end(), code) != seen.end()) continue;
                seen.push_back(code);
                to.push_back({name, code, model == "5_1" ? as("5_0", way.flags) : code, samples, inexact});
            } catch (Refused &r) {
                failed++;
                printf("%s (%s), FAILED: %s\n", name.c_str(), stage.c_str(), r.why.c_str());
            }
        }
    }
}

static string folder_of(const string &path) {
    size_t at = path.find_last_of("/\\");
    return at == string::npos ? "." : path.substr(0, at);
}

int main(int argc, char **argv) {
    vector<string> rest;
    for (int i = 1; i < argc; i++)
        if (string(argv[i]) == "-I" && i + 1 < argc) folders.push_back(argv[++i]);
        else rest.push_back(argv[i]);
    if (rest.empty()) {
        fprintf(stderr, "judge [-I <folder of world.hlsl>] <out folder> <file.hlsl|file.dxbc>...\n");
        return 1;
    }
    for (size_t i = 1; i < rest.size(); i++)
        for (const string &f : {folder_of(rest[i]), folder_of(rest[i]) + "/.."})
            if (std::find(folders.begin(), folders.end(), f) == folders.end()) folders.push_back(f);
    folders.push_back(folder_of(argv[0]));

    Bytes world, records;
    int ran = 0, failed = 0;
    try {
        Judge *judge = new Judge();
        put(world, judge->world);
        for (size_t i = 1; i < rest.size(); i++) {
            string file = rest[i].substr(rest[i].find_last_of("/\\") + 1), stem = file.substr(0, file.find_last_of('.'));
            bool ready = file.size() > 5 && file.substr(file.size() - 5) == ".dxbc", inexact = false;
            auto marked = [&](const char *with) {
                size_t mark = stem.rfind(with);
                if (mark != string::npos) stem.resize(mark);
                return mark != string::npos;
            };
            inexact = marked(".inexact");
            const uint8_t samples = marked(".samples4") ? 4 : 1;
            if (stem.size() > 3 && stem[2] == '-') stem = stem.substr(3);
            vector<Case> cases;
            try {
                if (ready) {
                    Bytes code = load(rest[i]);
                    cases.push_back({stem, code, code, samples, inexact});
                }
                else compile_cases(rest[i], stem, cases, failed);
            } catch (Refused &r) {
                failed++;
                printf("%s, FAILED: %s\n", file.c_str(), r.why.c_str());
            }
            for (Case &c : cases) {
                printf("%s", c.name.c_str());
                try {
                    Shader s(c.code);
                    printf(" (%s): %u bytes", s.stage.c_str(), unsigned(c.code.size()));
                    fflush(stdout);
                    if (getenv("JUDGE_LIST")) {
                        Com<ID3DBlob> listing;
                        need(D3DDisassemble(s.data(), s.size(), 0, nullptr, &listing), "listing");
                        printf("\n%s", static_cast<char *>(listing->GetBufferPointer()));
                    }
                    Shader runs(c.runs);
                    if (!same(s.in, runs.in) || !same(s.out, runs.out) || !same(s.patch, runs.patch)) throw Refused{"model 5.0 gives it another signature"};
                    Chunks out = judge->judge(runs, c.samples);
                    static const string STAGES = "psvsgshsdscs";
                    uint8_t tail[4] = {uint8_t(STAGES.find(s.stage) / 2), c.samples, uint8_t(c.inexact), 0};
                    uint16_t length = uint16_t(c.name.size());
                    put(records, "CASE", 4);
                    put(records, &length, 2);
                    put(records, c.name.data(), length);
                    put(records, tail, 4);
                    put32(records, uint32_t(c.code.size()));
                    put(records, c.code.data(), c.code.size());
                    put32(records, uint32_t(out.size()));
                    put(records, out);
                    printf(",");
                    for (const Chunk &k : out) printf(" %c%u:%u", k.kind, k.index, unsigned(k.data.size()));
                    printf("\n");
                    ran++;
                } catch (Refused &r) {
                    failed++;
                    printf(", FAILED: %s\n", r.why.c_str());
                    if (FAILED(judge->device->GetDeviceRemovedReason())) judge = new Judge(); // the old one is of no use, not even to free
                }
            }
        }
    } catch (Refused &r) {
        fprintf(stderr, "the judge itself fails: %s\n", r.why.c_str());
        return 1;
    }
    save(rest[0] + "/world.bin", world);
    save(rest[0] + "/records.bin", records);
    printf("%d cases ran, %d failed\n", ran, failed);
    return failed ? 2 : 0;
}
