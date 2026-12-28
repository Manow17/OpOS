// What WARP makes of our containers, for ../tests/warp.rs, which says how to
// build and run it. Nothing uses the graphics card.
//
//   warp.exe <opos>/gpu/d3d/dxbc/windows <folder>
//
// Of the folder's run/*.dxbc and only/*.dxbc it writes in taken.txt which ones
// WARP takes: Direct3D 11 those of the models 4_0 to 5_0, Direct3D 12 those of
// 5_1, in a pipeline with other stages made for them. Then the judge of
// opos-dxbc runs those of run/, and leaves world.bin and records.bin.
#define NOMINMAX
#include <intrin.h>
#include <windows.h>
#include <d3d12.h>
#include <dxgi1_4.h>
#include <filesystem>
#undef small // rpcndr.h's
#define __builtin_popcount __popcnt
#define main judge
#include "../../../../gpu/d3d/dxbc/windows/judge.cpp"
#undef main

struct Taker {
    Com<ID3D11Device> old;
    Com<ID3D12Device> device;
    Com<ID3D12RootSignature> root;

    Taker() {
        const D3D_FEATURE_LEVEL levels[] = {D3D_FEATURE_LEVEL_12_1, D3D_FEATURE_LEVEL_11_1};
        need(D3D11CreateDevice(nullptr, D3D_DRIVER_TYPE_WARP, nullptr, 0, levels, 2, D3D11_SDK_VERSION, &old, nullptr, nullptr), "WARP");
        Com<IDXGIFactory4> factory;
        Com<IDXGIAdapter> warp;
        need(CreateDXGIFactory1(__uuidof(IDXGIFactory4), reinterpret_cast<void **>(&factory)), "factory");
        need(factory->EnumWarpAdapter(__uuidof(IDXGIAdapter), reinterpret_cast<void **>(&warp)), "WARP's adapter");
        need(D3D12CreateDevice(warp, D3D_FEATURE_LEVEL_11_0, __uuidof(ID3D12Device), reinterpret_cast<void **>(&device)), "WARP");
        // Every register of ten spaces, for every stage.
        vector<D3D12_DESCRIPTOR_RANGE> ranges;
        for (UINT space = 0; space < 10; space++)
            for (int type = 0; type < 4; type++) ranges.push_back({D3D12_DESCRIPTOR_RANGE_TYPE(type), UINT_MAX, 0, space, 0});
        vector<D3D12_ROOT_PARAMETER> tables(ranges.size());
        for (size_t i = 0; i < tables.size(); i++) {
            tables[i].ParameterType = D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE;
            tables[i].DescriptorTable = {1, &ranges[i]};
        }
        const D3D12_ROOT_SIGNATURE_DESC desc = {UINT(tables.size()), tables.data(), 0, nullptr, D3D12_ROOT_SIGNATURE_FLAG_ALLOW_INPUT_ASSEMBLER_INPUT_LAYOUT | D3D12_ROOT_SIGNATURE_FLAG_ALLOW_STREAM_OUTPUT};
        Com<ID3DBlob> bytes;
        need(D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &bytes, nullptr), "root signature");
        need(device->CreateRootSignature(0, bytes->GetBufferPointer(), bytes->GetBufferSize(), __uuidof(ID3D12RootSignature), reinterpret_cast<void **>(&root)), "root signature");
    }

    void take(const Shader &s) {
        Com<ID3D11DeviceChild> made;
        HRESULT hr = E_FAIL;
        if (is_5_1(s)) return take_new(s);
#define MAKE(X) hr = old->Create##X##Shader(s.data(), s.size(), nullptr, reinterpret_cast<ID3D11##X##Shader **>(&made))
        if (s.stage == "ps") MAKE(Pixel);
        if (s.stage == "vs") MAKE(Vertex);
        if (s.stage == "gs") MAKE(Geometry);
        if (s.stage == "hs") MAKE(Hull);
        if (s.stage == "ds") MAKE(Domain);
        if (s.stage == "cs") MAKE(Compute);
#undef MAKE
        need(hr, "Direct3D 11");
    }

private:
    static bool is_5_1(const Shader &s) {
        for (size_t at = 32; at + 4 <= s.size(); at += 4) {
            uint32_t part;
            memcpy(&part, &s.code[at], 4);
            if (part > s.size() - 9) break;
            if (!memcmp(&s.code[part], "SHEX", 4)) return s.code[part + 8] == 0x51;
        }
        return false;
    }

    // A vertex shader that gives what `s` reads.
    static Bytes before(const Signature &s) {
        vector<string> names;
        Signature given;
        for (const Element &e : s)
            if (e.system != 6 && e.system != 7 && e.system != 8 && e.system != 9 && e.system != 10) given.push_back(e); // the hardware's own
        const string fields = declare(given, names);
        const bool placed = std::any_of(given.begin(), given.end(), [](const Element &e) { return e.system == 1; });
        return compile("struct V {\n" + fields + (placed ? "" : "    float4 at : SV_Position;\n") + "};\nV main(uint4 n : N) { return (V)n.x; }\n", "before", "vs_5_0");
    }

    void take_new(const Shader &s) {
        Com<ID3D12PipelineState> made;
        const D3D12_SHADER_BYTECODE own = {s.data(), s.size()};
        if (s.stage == "cs") {
            D3D12_COMPUTE_PIPELINE_STATE_DESC d = {};
            d.pRootSignature = root, d.CS = own;
            return need(device->CreateComputePipelineState(&d, __uuidof(ID3D12PipelineState), reinterpret_cast<void **>(&made)), "Direct3D 12");
        }
        D3D12_GRAPHICS_PIPELINE_STATE_DESC d = {};
        d.pRootSignature = root;
        d.SampleMask = UINT_MAX;
        d.SampleDesc.Count = 1;
        d.RasterizerState.FillMode = D3D12_FILL_MODE_SOLID;
        d.RasterizerState.CullMode = D3D12_CULL_MODE_NONE;
        d.PrimitiveTopologyType = D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE;
        const string plain = "struct V { float4 p : SV_Position; float4 a : A; nointerpolation uint4 n : N; };\nV main(float4 p : P, uint4 n : N) { V o = { p, p * 0.5 + 1, n }; return o; }";
        Bytes vertex, other;
        if (s.stage == "vs") d.VS = own;
        else vertex = s.stage == "ds" || s.stage == "hs" ? compile(plain, "plain vertex", "vs_5_0") : before(s.in);
        if (s.stage == "ps") d.PS = own;
        if (s.stage == "gs") {
            static const D3D12_PRIMITIVE_TOPOLOGY_TYPE TYPES[] = {D3D12_PRIMITIVE_TOPOLOGY_TYPE_UNDEFINED, D3D12_PRIMITIVE_TOPOLOGY_TYPE_POINT, D3D12_PRIMITIVE_TOPOLOGY_TYPE_LINE, D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE};
            const uint32_t in = s.gs_input;
            d.GS = own;
            d.PrimitiveTopologyType = in <= 3 ? TYPES[in] : in == 6 ? TYPES[2] : in == 7 ? TYPES[3] : D3D12_PRIMITIVE_TOPOLOGY_TYPE_PATCH;
        }
        if (s.stage == "hs") {
            other = seeing(s.out, s.points_out, s.patch, s.domain);
            d.HS = own, d.DS = {other.data(), other.size()};
        }
        if (s.stage == "ds") {
            other = feeding(s, std::max(s.points_in, 1u));
            d.DS = own, d.HS = {other.data(), other.size()};
        }
        if (d.HS.BytecodeLength) d.PrimitiveTopologyType = D3D12_PRIMITIVE_TOPOLOGY_TYPE_PATCH;
        if (!vertex.empty()) d.VS = {vertex.data(), vertex.size()};
        if (s.stage == "ps")
            for (const Element &e : s.out) {
                static const DXGI_FORMAT FORMATS[] = {DXGI_FORMAT_R32G32B32A32_UINT, DXGI_FORMAT_R32G32B32A32_SINT, DXGI_FORMAT_R32G32B32A32_FLOAT};
                if (e.reg >= 8) d.DSVFormat = DXGI_FORMAT_D32_FLOAT;
                else d.RTVFormats[e.reg] = FORMATS[e.type - 1], d.NumRenderTargets = std::max(d.NumRenderTargets, e.reg + 1);
            }
        // Everything a vertex shader reads that the hardware does not give.
        const Shader first(Bytes(static_cast<const uint8_t *>(d.VS.pShaderBytecode), static_cast<const uint8_t *>(d.VS.pShaderBytecode) + d.VS.BytecodeLength));
        vector<D3D12_INPUT_ELEMENT_DESC> layout;
        for (const Element &e : first.in) {
            static const DXGI_FORMAT FORMATS[] = {DXGI_FORMAT_R32G32B32A32_UINT, DXGI_FORMAT_R32G32B32A32_SINT, DXGI_FORMAT_R32G32B32A32_FLOAT};
            if (!e.system) layout.push_back({e.name.c_str(), e.index, FORMATS[e.type - 1], 0, 0, D3D12_INPUT_CLASSIFICATION_PER_VERTEX_DATA, 0});
        }
        d.InputLayout = {layout.data(), UINT(layout.size())};
        need(device->CreateGraphicsPipelineState(&d, __uuidof(ID3D12PipelineState), reinterpret_cast<void **>(&made)), "Direct3D 12");
    }
};

int main(int argc, char **argv) {
    if (argc != 3) {
        fprintf(stderr, "warp <opos>/gpu/d3d/dxbc/windows <folder>\n");
        return 1;
    }
    const string folder = argv[2];
    vector<string> run = {argv[0], "-I", argv[1], folder}, said;
    try {
        Taker taker;
        for (const char *part : {"/run", "/only"})
            for (const auto &entry : std::filesystem::directory_iterator(folder + part)) {
                const string path = entry.path().string(), file = entry.path().filename().string();
                if (part[1] == 'r') run.push_back(path);
                try {
                    taker.take(Shader(load(path)));
                    said.push_back("taken " + file);
                } catch (Refused &r) {
                    said.push_back("refused " + file + ": " + r.why);
                }
            }
    } catch (Refused &r) {
        fprintf(stderr, "%s\n", r.why.c_str());
        return 1;
    }
    string text;
    for (const string &line : said) text += line + "\n";
    save(folder + "/taken.txt", Bytes(text.begin(), text.end()));
    vector<char *> args;
    for (string &a : run) args.push_back(a.data());
    return judge(int(args.size()), args.data());
}
