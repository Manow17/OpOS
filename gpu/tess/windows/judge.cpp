// Runs factors through the tessellator of WARP, Windows's software GPU, and
// writes down the corners that come out through stream output. Opens no window,
// never uses the PC's card.
//
//   g++ -O2 -Wall -static -o judge.exe judge.cpp -ld3d11 -ld3dcompiler
//   judge.exe <line|triangle|quad> <whole|pow2|odd|even> <point|line|cw|ccw> <factors> <out> [corners]
//
// factors: six floats a patch (four edges, two inside). out: for each patch the
// number of corners (u32), the domain shader's runs if [corners] was asked for
// (u32, else 0) and a hash of all corners (u64); with `corners` these follow as
// two floats each. The hash is FNV-1a over 32-bit words.
#include <windows.h>
#include <d3d11.h>
#include <d3dcompiler.h>

#include <algorithm>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <string>
#include <vector>

using std::string;
using std::vector;

static void need(HRESULT hr, const char *what) {
    if (SUCCEEDED(hr)) return;
    fprintf(stderr, "%s: %08lx\n", what, long(hr));
    exit(1);
}

static ID3DBlob *compile(const string &text, const char *entry, const char *profile) {
    ID3DBlob *code = nullptr, *words = nullptr;
    HRESULT hr = D3DCompile(text.data(), text.size(), "tess", nullptr, nullptr, entry, profile, 0, 0, &code, &words);
    if (words && FAILED(hr)) fprintf(stderr, "%s\n", static_cast<char *>(words->GetBufferPointer()));
    need(hr, entry);
    return code;
}

struct Set { float factor[6]; };

// More corners than any patch with these factors makes.
static size_t most(const Set &s, int domain) {
    auto f = [&](int i) { float x = s.factor[i]; return x > 0 ? size_t(std::min(x, 64.f)) + 3 : size_t(4); };
    if (domain == 0) return f(0) * f(1) * 2;
    if (domain == 1) return (f(4) * f(4) * 2 + (f(0) + f(1) + f(2) + 3 * f(4)) * 2) * 3;
    return (f(4) * f(5) * 2 + (f(0) + f(1) + f(2) + f(3) + 2 * f(4) + 2 * f(5)) * 2) * 3;
}

int main(int count, char **words) {
    if (count < 6) return fprintf(stderr, "see the head of judge.cpp\n"), 2;
    auto pick = [&](int at, vector<string> names) {
        for (size_t i = 0; i < names.size(); i++) if (names[i] == words[at]) return int(i);
        fprintf(stderr, "what is %s?\n", words[at]);
        exit(2);
    };
    int domain = pick(1, {"line", "triangle", "quad"}), partition = pick(2, {"whole", "pow2", "odd", "even"}), output = pick(3, {"point", "line", "cw", "ccw"});
    bool corners = count > 6;

    vector<Set> sets;
    FILE *in = fopen(words[4], "rb");
    if (!in) return perror(words[4]), 1;
    for (Set s; fread(&s, sizeof s, 1, in) == 1;) sets.push_back(s);
    fclose(in);

    const char *domains[] = {"isoline", "tri", "quad"}, *partitions[] = {"integer", "pow2", "fractional_odd", "fractional_even"}, *outputs[] = {"point", "line", "triangle_cw", "triangle_ccw"};
    int edges[] = {2, 3, 4}, insides[] = {0, 1, 2};
    string e = std::to_string(edges[domain]), i = std::to_string(insides[domain]);
    string patch = "struct K { float e[" + e + "] : SV_TessFactor; " + (domain ? "float i" + (domain == 2 ? "[2]" : string()) + " : SV_InsideTessFactor; " : "") + "};\n";
    string give = "K patch(uint id : SV_PrimitiveID) { K k; [unroll] for (uint n = 0; n < " + e + "; n++) k.e[n] = asfloat(f.Load((id * 6 + n) * 4)); " +
                  (domain == 2 ? "k.i[0] = asfloat(f.Load(id * 24 + 16)); k.i[1] = asfloat(f.Load(id * 24 + 20)); " : domain == 1 ? "k.i = asfloat(f.Load(id * 24 + 16)); " : "") + "return k; }\n";
    string text = "ByteAddressBuffer f : register(t0);\nstruct C { float x : X; };\n" + patch + give +
                  "C vertex() { C c; c.x = 0; return c; }\n"
                  "[domain(\"" + domains[domain] + "\")] [partitioning(\"" + partitions[partition] + "\")] [outputtopology(\"" + outputs[output] + "\")] [outputcontrolpoints(1)] [patchconstantfunc(\"patch\")]\n"
                  "C hull(InputPatch<C, 1> c) { return c[0]; }\n"
                  "struct O { float2 at : AT; uint id : ID; };\n"
                  "[domain(\"" + domains[domain] + "\")] O domain_(K k, float" + (domain == 1 ? "3" : "2") + " l : SV_DomainLocation, uint id : SV_PrimitiveID, const OutputPatch<C, 1> c) { O o; o.at = l.xy; o.id = id; return o; }\n";
    ID3DBlob *vs = compile(text, "vertex", "vs_5_0"), *hs = compile(text, "hull", "hs_5_0"), *ds = compile(text, "domain_", "ds_5_0");

    ID3D11Device *device;
    ID3D11DeviceContext *context;
    D3D_FEATURE_LEVEL want = D3D_FEATURE_LEVEL_11_0;
    need(D3D11CreateDevice(nullptr, D3D_DRIVER_TYPE_WARP, nullptr, 0, &want, 1, D3D11_SDK_VERSION, &device, nullptr, &context), "WARP");
    ID3D11VertexShader *vertex;
    ID3D11HullShader *hull;
    ID3D11DomainShader *domain_;
    ID3D11GeometryShader *stream;
    need(device->CreateVertexShader(vs->GetBufferPointer(), vs->GetBufferSize(), nullptr, &vertex), "vertex shader");
    need(device->CreateHullShader(hs->GetBufferPointer(), hs->GetBufferSize(), nullptr, &hull), "hull shader");
    need(device->CreateDomainShader(ds->GetBufferPointer(), ds->GetBufferSize(), nullptr, &domain_), "domain shader");
    D3D11_SO_DECLARATION_ENTRY entries[] = {{0, "AT", 0, 0, 2, 0}, {0, "ID", 0, 0, 1, 0}};
    UINT stride = 12, zero = 0;
    need(device->CreateGeometryShaderWithStreamOutput(ds->GetBufferPointer(), ds->GetBufferSize(), entries, 2, &stride, 1, D3D11_SO_NO_RASTERIZED_STREAM, nullptr, &stream), "stream output");

    const UINT ROOM = 48u << 20;
    ID3D11Buffer *streamed, *back;
    D3D11_BUFFER_DESC desc = {ROOM, D3D11_USAGE_DEFAULT, D3D11_BIND_STREAM_OUTPUT, 0, 0, 0};
    need(device->CreateBuffer(&desc, nullptr, &streamed), "buffer");
    desc = {ROOM, D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ, 0, 0};
    need(device->CreateBuffer(&desc, nullptr, &back), "buffer");
    ID3D11Query *written, *counted;
    D3D11_QUERY_DESC ask = {D3D11_QUERY_SO_STATISTICS, 0};
    need(device->CreateQuery(&ask, &written), "query");
    ask = {D3D11_QUERY_PIPELINE_STATISTICS, 0};
    need(device->CreateQuery(&ask, &counted), "query");

    context->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_1_CONTROL_POINT_PATCHLIST);
    context->VSSetShader(vertex, nullptr, 0);
    context->HSSetShader(hull, nullptr, 0);
    context->DSSetShader(domain_, nullptr, 0);
    context->GSSetShader(stream, nullptr, 0);

    FILE *out = fopen(words[5], "wb");
    if (!out) return perror(words[5]), 1;
    int each = output == 0 ? 1 : output == 1 ? 2 : 3;
    struct Corner { uint32_t u, v, id; };
    for (size_t first = 0; first < sets.size();) {
        size_t n = 0, room = 0;
        while (first + n < sets.size() && n < 4096 && (n == 0 || !corners)) {
            room += most(sets[first + n], domain) * stride;
            if (room > ROOM) break;
            n++;
        }
        D3D11_BUFFER_DESC factors = {UINT(n * sizeof(Set)), D3D11_USAGE_IMMUTABLE, D3D11_BIND_SHADER_RESOURCE, 0, D3D11_RESOURCE_MISC_BUFFER_ALLOW_RAW_VIEWS, 0};
        D3D11_SUBRESOURCE_DATA data = {&sets[first], 0, 0};
        ID3D11Buffer *buffer;
        need(device->CreateBuffer(&factors, &data, &buffer), "factors");
        D3D11_SHADER_RESOURCE_VIEW_DESC raw = {};
        raw.Format = DXGI_FORMAT_R32_TYPELESS;
        raw.ViewDimension = D3D11_SRV_DIMENSION_BUFFEREX;
        raw.BufferEx = {0, UINT(n * 6), D3D11_BUFFEREX_SRV_FLAG_RAW};
        ID3D11ShaderResourceView *view;
        need(device->CreateShaderResourceView(buffer, &raw, &view), "view");
        context->HSSetShaderResources(0, 1, &view);
        context->SOSetTargets(1, &streamed, &zero);
        context->Begin(written);
        context->Begin(counted);
        context->Draw(UINT(n), 0);
        context->End(counted);
        context->End(written);
        D3D11_QUERY_DATA_SO_STATISTICS got;
        D3D11_QUERY_DATA_PIPELINE_STATISTICS runs;
        while (context->GetData(written, &got, sizeof got, 0) == S_FALSE) Sleep(0);
        while (context->GetData(counted, &runs, sizeof runs, 0) == S_FALSE) Sleep(0);
        if (got.NumPrimitivesWritten != got.PrimitivesStorageNeeded) return fprintf(stderr, "the buffer is too small\n"), 1;
        UINT size = UINT(got.NumPrimitivesWritten * each * stride);
        D3D11_MAPPED_SUBRESOURCE map = {};
        if (size) {
            D3D11_BOX box = {0, 0, 0, size, 1, 1};
            context->CopySubresourceRegion(back, 0, 0, 0, 0, streamed, 0, &box);
            need(context->Map(back, 0, D3D11_MAP_READ, 0, &map), "map");
        }
        const Corner *c = static_cast<const Corner *>(map.pData), *end = c + size / stride;
        for (size_t p = 0; p < n; p++) {
            const Corner *start = c;
            uint64_t hash = 0xcbf29ce484222325;
            for (; c != end && c->id == p; c++) hash = ((hash ^ c->u) * 0x100000001b3 ^ c->v) * 0x100000001b3;
            uint32_t head[2] = {uint32_t(c - start), corners ? uint32_t(runs.DSInvocations) : 0};
            fwrite(head, 4, 2, out);
            fwrite(&hash, 8, 1, out);
            if (corners) for (; start != c; start++) fwrite(start, 4, 2, out);
        }
        if (c != end) return fprintf(stderr, "corners out of order\n"), 1;
        if (size) context->Unmap(back, 0);
        view->Release();
        buffer->Release();
        first += n;
    }
    fclose(out);
    return 0;
}
