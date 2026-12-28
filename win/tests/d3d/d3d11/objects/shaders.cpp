// Direct3D 11: shaders of each stage, what is refused; input layouts against a
// signature; stream output's declarations.
// waits: 114
// shader: vertex vs_5_0
// shader: bare vs_5_0
// shader: pixel ps_5_0
// shader: compute cs_5_0
// shader: geometry gs_5_0
// shader: streams gs_5_0
// shader: hull hs_5_0
// shader: domain ds_5_0
#include "grid.h"
#include <shaders.h>
#include <vector>

static ID3D11Device *device;

static HRESULT take(int stage, const void *code, SIZE_T size, ID3D11ClassLinkage *linkage = nullptr) {
    switch (stage) {
    case 0: return device->CreateVertexShader(code, size, linkage, nullptr);
    case 1: return device->CreateHullShader(code, size, linkage, nullptr);
    case 2: return device->CreateDomainShader(code, size, linkage, nullptr);
    case 3: return device->CreateGeometryShader(code, size, linkage, nullptr);
    case 4: return device->CreatePixelShader(code, size, linkage, nullptr);
    default: return device->CreateComputeShader(code, size, linkage, nullptr);
    }
}

using Element = D3D11_INPUT_ELEMENT_DESC;
using Entry = D3D11_SO_DECLARATION_ENTRY;
static const auto VERTEX = D3D11_INPUT_PER_VERTEX_DATA, INSTANCE = D3D11_INPUT_PER_INSTANCE_DATA;
static const UINT NEXT = D3D11_APPEND_ALIGNED_ELEMENT;

static std::vector<Element> good() {
    return {
        {"POSITION", 0, DXGI_FORMAT_R32G32B32_FLOAT, 0, 0, VERTEX, 0},
        {"NORMAL", 0, DXGI_FORMAT_R32G32B32_FLOAT, 0, 12, VERTEX, 0},
        {"TEXCOORD", 0, DXGI_FORMAT_R32G32_FLOAT, 1, 0, VERTEX, 0},
        {"TEXCOORD", 1, DXGI_FORMAT_R16G16_UNORM, 1, 8, VERTEX, 0},
        {"BONES", 0, DXGI_FORMAT_R8G8B8A8_UINT, 0, 24, VERTEX, 0},
        {"SIDE", 1, DXGI_FORMAT_R32_SINT, 2, 0, INSTANCE, 1},
    };
}
static HRESULT layout(const std::vector<Element> &e) { return device->CreateInputLayout(e.data(), (UINT)e.size(), vertex, sizeof vertex, nullptr); }
#define LAYOUT(...) { auto e = good(); __VA_ARGS__; result(#__VA_ARGS__, layout(e)); }

static std::vector<Entry> all() { return {{0, "SV_Position", 0, 0, 4, 0}, {0, "TEXCOORD", 0, 0, 2, 0}, {0, "COLOR", 1, 0, 3, 0}}; }
struct Stream {
    std::vector<Entry> e = all();
    std::vector<UINT> strides = {36};
    UINT drawn = 0;
    const void *code = geometry;
    SIZE_T size = sizeof geometry;
    HRESULT take() const { return device->CreateGeometryShaderWithStreamOutput(code, size, e.data(), (UINT)e.size(), strides.data(), (UINT)strides.size(), drawn, nullptr, nullptr); }
};
#define STREAM(...) { Stream s; auto &e = s.e; __VA_ARGS__; (void)e; result(#__VA_ARGS__, s.take()); }

int main() {
    ID3D11DeviceContext *context = nullptr;
    device = judge::eleven(&context);
    const struct { const char *name; const BYTE *code; SIZE_T size; } codes[] = {{"vertex", vertex, sizeof vertex}, {"hull", hull, sizeof hull}, {"domain", domain, sizeof domain}, {"geometry", geometry, sizeof geometry}, {"pixel", pixel, sizeof pixel}, {"compute", compute, sizeof compute}};
    for (int stage = 0; stage < 6; stage++) {
        Line line("stage %d takes vertex, hull, domain, geometry, pixel, compute: ", stage);
        for (auto &c : codes) line.add(take(stage, c.code, c.size));
    }
    // Bytes that are none.
    for (int stage = 0; stage < 6; stage++) {
        auto &c = codes[stage];
        std::vector<BYTE> bytes(c.code, c.code + c.size);
        Line line("%s: ", c.name);
        line.add(take(stage, nullptr, 0)), line.add(take(stage, nullptr, 100)), line.add(take(stage, bytes.data(), 0));
        for (SIZE_T cut : {(SIZE_T)4, (SIZE_T)31, (SIZE_T)32, c.size / 2, c.size - 4, c.size - 1}) line.add(take(stage, bytes.data(), cut));
        bytes.resize(c.size + 64);
        line.add(take(stage, bytes.data(), bytes.size()));
        bytes.resize(c.size), line.add(' ');
        // One byte different: the magic, the checksum, the version, the size, a count, the last.
        for (SIZE_T at : {(SIZE_T)0, (SIZE_T)4, (SIZE_T)19, (SIZE_T)20, (SIZE_T)24, (SIZE_T)28, c.size / 2, c.size - 1}) {
            bytes[at] ^= 1, line.add(take(stage, bytes.data(), bytes.size())), bytes[at] ^= 1;
        }
        // From an odd address.
        bytes.insert(bytes.begin(), 0);
        line.add(' '), line.add(take(stage, bytes.data() + 1, c.size));
    }
    {
        ID3D11VertexShader *a = nullptr, *b = nullptr;
        result("CreateVertexShader", device->CreateVertexShader(vertex, sizeof vertex, nullptr, &a));
        device->CreateVertexShader(vertex, sizeof vertex, nullptr, &b);
        say("two of the same bytes are one %d", a == b);
        IUnknown *as = nullptr;
        say("as a pixel shader %08lx, as a child %08lx", a->QueryInterface(__uuidof(ID3D11PixelShader), (void **)&as), a->QueryInterface(__uuidof(ID3D11DeviceChild), (void **)&as));
        grid::drop(as), a->Release(), b->Release();
        a = (ID3D11VertexShader *)1;
        result("a pixel shader's bytes", device->CreateVertexShader(pixel, sizeof pixel, nullptr, &a));
        say("the place for it %d", !!a);
        ID3D11ClassLinkage *linkage = nullptr;
        device->CreateClassLinkage(&linkage);
        for (int stage = 0; stage < 6; stage++) say("with a linkage: %08lx", take(stage, codes[stage].code, codes[stage].size, linkage));
        ID3D11ClassInstance *instance = nullptr;
        result("an instance", linkage->CreateClassInstance("Nobody", 0, 0, 0, 0, &instance));
        linkage->Release();
    }

    // Input layouts. What stands here changes the good one.
    LAYOUT(e = good())
    LAYOUT(e.pop_back())
    LAYOUT(e.clear())
    LAYOUT(e.push_back({"MORE", 0, DXGI_FORMAT_R32_FLOAT, 3, 0, VERTEX, 0}))
    LAYOUT(e.push_back(e[0]))
    LAYOUT(e.push_back(e[0]); e.back().InputSlot = 5)
    LAYOUT(std::swap(e[0], e[4]))
    LAYOUT(e[0].SemanticName = "position")
    LAYOUT(e[0].SemanticName = "POSITION0"; e[0].SemanticIndex = 0)
    LAYOUT(e[0].SemanticName = nullptr)
    LAYOUT(e[0].SemanticName = "")
    LAYOUT(e[0].SemanticIndex = 1)
    LAYOUT(e.push_back({"SV_VertexID", 0, DXGI_FORMAT_R32_UINT, 3, 0, VERTEX, 0}))
    LAYOUT(e[0].InputSlot = 15)
    LAYOUT(e[0].InputSlot = 31)
    LAYOUT(e[0].InputSlot = 32)
    LAYOUT(e[0].AlignedByteOffset = 1)
    LAYOUT(e[0].AlignedByteOffset = 2)
    LAYOUT(e[0].AlignedByteOffset = 2036)
    LAYOUT(e[0].AlignedByteOffset = 2040)
    LAYOUT(e[0].AlignedByteOffset = 2044)
    LAYOUT(e[0].AlignedByteOffset = 2048)
    LAYOUT(e[0].AlignedByteOffset = 4096)
    LAYOUT(e[0].AlignedByteOffset = 0xfffffff0)
    LAYOUT(e[1].AlignedByteOffset = 4)
    LAYOUT(e[1].AlignedByteOffset = NEXT; e[4].AlignedByteOffset = NEXT)
    LAYOUT(e[3].AlignedByteOffset = 6)
    LAYOUT(e[3].AlignedByteOffset = 7)
    LAYOUT(e[0].InputSlotClass = INSTANCE)
    LAYOUT(e[0].InputSlotClass = (D3D11_INPUT_CLASSIFICATION)2)
    LAYOUT(e[0].InstanceDataStepRate = 1)
    LAYOUT(e[5].InstanceDataStepRate = 0)
    LAYOUT(e[5].InstanceDataStepRate = 0xffffffff)
    LAYOUT(for (auto &x : e) x.InputSlotClass = INSTANCE)
    LAYOUT(e.resize(33, {"MORE", 0, DXGI_FORMAT_R32_FLOAT, 3, 0, VERTEX, 0}); for (UINT i = 6; i < 33; i++) e[i].SemanticIndex = i)
    LAYOUT(e.resize(32, {"MORE", 0, DXGI_FORMAT_R32_FLOAT, 3, 0, VERTEX, 0}); for (UINT i = 6; i < 32; i++) e[i].SemanticIndex = i)
    result("no elements, no count", device->CreateInputLayout(nullptr, 0, vertex, sizeof vertex, nullptr));
    result("no elements for a shader without any", device->CreateInputLayout(nullptr, 0, bare, sizeof bare, nullptr));
    result("no elements, but a count", device->CreateInputLayout(nullptr, 2, vertex, sizeof vertex, nullptr));
    result("too many for a shader that needs none", device->CreateInputLayout(good().data(), 6, bare, sizeof bare, nullptr));
    result("no shader", device->CreateInputLayout(good().data(), 6, nullptr, 0, nullptr));
    result("a pixel shader's signature", device->CreateInputLayout(good().data(), 6, pixel, sizeof pixel, nullptr));
    {
        std::vector<BYTE> cut(vertex, vertex + sizeof vertex);
        result("a shader cut short", device->CreateInputLayout(good().data(), 6, cut.data(), cut.size() - 4, nullptr));
        cut[5] ^= 1;
        ID3D11InputLayout *place = (ID3D11InputLayout *)1;
        device->CreateInputLayout(good().data(), 6, cut.data(), cut.size() - 4, &place);
        say("the place for it %d", !!place);
        result("a wrong checksum", device->CreateInputLayout(good().data(), 6, cut.data(), cut.size(), nullptr));
    }
    // Every format, for a float, an unsigned and a signed input.
    {
        // 16-bit colours are not read as vertices: ours is what cards do.
        for (UINT which : {0u, 4u, 5u}) {
            Line line("formats 0 to 133 for %s: ", good()[which].SemanticName);
            for (UINT f = 0; f < 134; f++) {
                if (f == 85 || f == 86 || f == 115 || f == 89 || f == 68 || f == 69 || (f >= 100 && f <= 114)) continue;
                auto e = good();
                e[which].Format = (DXGI_FORMAT)f;
                line.add(layout(e));
            }
        }
        Line line("RGBA32, RG16, R16, R8 formats at offsets 0 to 8: ");
        for (UINT f : {2u, 35u, 56u, 61u, 28u})
            for (UINT offset = 0; offset < 9; offset++) {
                auto e = good();
                e[2].Format = (DXGI_FORMAT)f, e[2].AlignedByteOffset = offset, e[3].AlignedByteOffset = 100;
                line.add(layout(e));
            }
    }

    // Stream output.
    STREAM(e = all())
    STREAM(e.clear())
    STREAM(s.code = vertex; s.size = sizeof vertex; e = all())
    STREAM(s.code = domain; s.size = sizeof domain; e = all())
    STREAM(s.code = pixel; s.size = sizeof pixel)
    STREAM(s.code = hull; s.size = sizeof hull)
    STREAM(s.code = compute; s.size = sizeof compute)
    STREAM(e.pop_back())
    STREAM(s.strides = {})
    STREAM(s.strides = {32})
    STREAM(s.strides = {40})
    STREAM(s.strides = {37})
    STREAM(s.strides = {0})
    STREAM(s.strides = {2048})
    STREAM(s.strides = {2052})
    STREAM(s.strides = {36, 0})
    STREAM(s.strides = {36, 16}; e[1].OutputSlot = 1)
    STREAM(s.strides = {36, 8}; e[1].OutputSlot = 1)
    STREAM(e[1].OutputSlot = 1)
    STREAM(e[1].OutputSlot = 3; s.strides = {28, 0, 0, 8})
    STREAM(e[1].OutputSlot = 4; s.strides = {28, 0, 0, 8, 8})
    STREAM(e[0].SemanticName = "sv_position")
    STREAM(e[0].SemanticName = "NOBODY")
    STREAM(e[0].SemanticName = nullptr)
    STREAM(e[0].SemanticIndex = 1)
    STREAM(e[1].StartComponent = 1)
    STREAM(e[0].ComponentCount = 2; e.push_back({0, "SV_Position", 0, 2, 2, 0}))
    STREAM(e[0].ComponentCount = 2; e.insert(e.begin() + 1, {0, "SV_Position", 0, 2, 2, 0}))
    STREAM(e[1].StartComponent = 1; e[1].ComponentCount = 1)
    STREAM(e[1].ComponentCount = 0)
    STREAM(e[1].ComponentCount = 1)
    STREAM(e[1].ComponentCount = 3)
    STREAM(e[0].ComponentCount = 5)
    STREAM(e[0].StartComponent = 4; e[0].ComponentCount = 1)
    STREAM(std::swap(e[0], e[2]))
    STREAM(e.push_back(e[1]); s.strides = {44})
    STREAM(e.insert(e.begin() + 1, {0, nullptr, 0, 0, 3, 0}); s.strides = {48})
    STREAM(e.insert(e.begin() + 1, {0, nullptr, 0, 0, 4, 0}); s.strides = {52})
    STREAM(e.insert(e.begin() + 1, {0, nullptr, 0, 0, 5, 0}); s.strides = {56})
    STREAM(e.insert(e.begin() + 1, {0, nullptr, 0, 1, 2, 0}); s.strides = {44})
    STREAM(e.insert(e.begin() + 1, {0, nullptr, 3, 0, 2, 0}); s.strides = {44})
    STREAM(e = {{0, nullptr, 0, 0, 4, 0}}; s.strides = {16})
    STREAM(s.drawn = 1)
    STREAM(s.drawn = 3)
    STREAM(s.drawn = 4)
    STREAM(s.drawn = D3D11_SO_NO_RASTERIZED_STREAM)
    STREAM(e[0].Stream = 1)
    STREAM(for (auto &x : e) x.Stream = 1)
    STREAM(s.code = streams; s.size = sizeof streams)
    STREAM(s.code = streams; s.size = sizeof streams; e.push_back({1, "SV_Position", 0, 0, 4, 1}); s.strides = {36, 16})
    STREAM(s.code = streams; s.size = sizeof streams; e.push_back({1, "SV_Position", 0, 0, 4, 0}); s.strides = {52})
    STREAM(s.code = streams; s.size = sizeof streams; e.push_back({1, "TEXCOORD", 0, 0, 2, 1}); s.strides = {36, 16})
    STREAM(s.code = streams; s.size = sizeof streams; e = {{1, "SV_Position", 0, 0, 4, 0}}; s.strides = {16}; s.drawn = 1)
    STREAM(s.code = streams; s.size = sizeof streams; e = {{2, "SV_Position", 0, 0, 4, 0}}; s.strides = {16})
    STREAM(s.code = streams; s.size = sizeof streams; e = {{4, "SV_Position", 0, 0, 4, 0}}; s.strides = {16})
    STREAM(s.code = nullptr; s.size = 0)
    result("nothing at all", device->CreateGeometryShaderWithStreamOutput(geometry, sizeof geometry, nullptr, 0, nullptr, 0, 0, nullptr, nullptr));
    context->Release(), device->Release();
}
