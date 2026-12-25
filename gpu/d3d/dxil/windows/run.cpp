// Runs the test shaders of ../tests/shaders on WARP, Windows's software GPU,
// and records what they wrote: `../tests/windows.bin`, which holds for each
// shader and variant the signed container and the outputs, so that the test of
// the translator needs neither Windows nor a compiler of HLSL. Opens no window
// and never uses the PC's card.
//
//   g++ -O1 -static -o run.exe run.cpp -ld3d12 -ldxgi
//   run.exe ..\tests\shaders ..\tests\windows.bin
//   run.exe ..\tests\shaders - math/ [folder]     prints the outputs of the
//       shaders whose names hold "math/"; listings go to the folder
//
// dxcompiler.dll and dxil.dll are taken from the Windows SDK, or from the
// folder that DXC_DIR names. Each shader sees the same resources ("the world"),
// made anew for every run from the rule `word` below; comments at the top of a
// shader say how it is run:
//
//   // run cs_6_0 -O0 | cs_6_6     variants; a draw says 6_0 and has `vs`, `ps`
//   // groups 1 1 1    // draw 3 1    // samples 4
//   // out u0:1024 c1 target0 depth     // about 1e-5     // only
//
// A .ll file holds the text of a DXIL module of our own (its directives behind
// `;`), which is assembled and validated; `unsigned` as a directive keeps one
// the validator refuses. `-O...` of its variants means nothing.
#define WIDL_EXPLICIT_AGGREGATE_RETURNS
#include <windows.h>
#include <initguid.h>
#include <d3d12.h>
#include <dxgi1_4.h>
#include <dxcapi.h>
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <algorithm>
#include <filesystem>
#include <fstream>
#include <sstream>
#include <string>
#include <vector>
typedef uint8_t u8; typedef uint32_t u32; typedef uint64_t u64;
using std::string; using std::vector; using std::wstring;
namespace fs = std::filesystem;

static void die(const char *what, HRESULT h) { fprintf(stderr, "%s: %08lx\n", what, (long)h); exit(1); }
struct Lost { HRESULT why; }; // the device, by a shader that WARP cannot bear
static void must(HRESULT h, const char *what) { if (h == DXGI_ERROR_DEVICE_REMOVED || h == DXGI_ERROR_DEVICE_HUNG || h == DXGI_ERROR_DEVICE_RESET) throw Lost{h}; if (h < 0) die(what, h); }

// A COM pointer that lets go of its object.
template <class T> struct P {
    T *p = 0;
    P() {}
    P(const P &o) : p(o.p) { if (p) p->AddRef(); }
    P &operator=(const P &o) { if (o.p) o.p->AddRef(); if (p) p->Release(); p = o.p; return *this; }
    ~P() { if (p) p->Release(); }
    T *operator->() const { return p; }
    operator T *() const { return p; }
    T **operator&() { if (p) p->Release(); p = 0; return &p; }
};

// ---- The world's numbers.

static u64 mix(u64 x) { x = (x ^ (x >> 30)) * 0xbf58476d1ce4e5b9ull; x = (x ^ (x >> 27)) * 0x94d049bb133111ebull; return x ^ (x >> 31); }
static u32 word(u32 r, u32 k) { return (u32)mix(((u64)r << 32 | k) + 0x9e3779b97f4a7c15ull); }
static u32 bits(float f) { u32 u; memcpy(&u, &f, 4); return u; }
static u32 nice(u32 w) { return bits((float)((int32_t)w >> 8) / 65536.0f); }
static u32 unit(u32 w) { return bits((float)(w & 0xffff) / 65536.0f); }

enum Rule { W, NICE, UNIT, ZERO, CONSTS, RAW, STRUCTS, VERTS };
static u32 value(Rule rule, u32 r, u32 k) {
    static const float EF[] = {0, -0.f, 1, -1, 0.5, -0.5, 1.5, 2.5, -2.5, 0.99999994f, 1.0000001f, 1e-39f, -1e-39f, 1.17549435e-38f, 3.4028235e38f, -3.4028235e38f, INFINITY, -INFINITY, 0, 8388607.5f, 2147483648.f, 4294967296.f, 1e-19f, 1e19f, 3.14159265f, 100, -100, 65504, 65520, 6.1e-5f, 5.96e-8f, 0.333333343f};
    static const u32 EI[] = {0, 1, 2, 3, 31, 32, 33, 0x7fffffff, 0x80000000, 0xffffffff, 0xfffffffe, 0xffff, 0x8000, 0x7fff, 0x10000, 0xff, 0x80, 0x7f, 0x100, 0x12345678, 0xdeadbeef, 0x55555555, 0xaaaaaaaa, 7};
    u32 w = word(r, k);
    switch (rule) {
    case NICE: return nice(w);
    case UNIT: return unit(w);
    case ZERO: return 0;
    case CONSTS: return k < 32 ? nice(w) : k < 48 ? w & 15 : w;
    case RAW: return k < 64 ? (k % 32 == 18 ? 0x7fc00000 : bits(EF[k % 32])) : k < 128 ? EI[(k - 64) % 24] : k < 256 ? nice(w) : k < 768 ? w : unit(w);
    case STRUCTS: case VERTS: return k % 8 < 4 ? nice(w) : w;
    default: return w;
    }
}
static const u32 ROOT[8] = {1, 2, 3, 4, 0x3fc00000, 0xc0100000, 0x80000001, 77};

// ---- The device.

static P<ID3D12Device> dev; static P<ID3D12CommandQueue> queue; static P<ID3D12RootSignature> root;
static P<ID3D12Resource> msaa; // t12, drawn once
static P<IDxcCompiler3> compiler; static P<IDxcUtils> utils; static P<IDxcAssembler> assembler; static P<IDxcValidator> validator; static DxcCreateInstanceProc from_dxc;

static void h_lost() { HRESULT h = dev->GetDeviceRemovedReason(); if (h < 0) throw Lost{h}; }

struct List { // of commands, run at once
    P<ID3D12CommandAllocator> a; P<ID3D12GraphicsCommandList> l;
    List() { must(dev->CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT, IID_PPV_ARGS(&a)), "allocator"); must(dev->CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, a, 0, IID_PPV_ARGS(&l)), "list"); }
    ID3D12GraphicsCommandList *operator->() { return l; }
    void go() {
        must(l->Close(), "Close"); ID3D12CommandList *c = l; queue->ExecuteCommandLists(1, &c);
        P<ID3D12Fence> f; must(dev->CreateFence(0, D3D12_FENCE_FLAG_NONE, IID_PPV_ARGS(&f)), "fence"); queue->Signal(f, 1);
        HANDLE e = CreateEventA(0, 0, 0, 0); f->SetEventOnCompletion(1, e);
        if (WaitForSingleObject(e, 120000)) die("the shader hangs", 0);
        CloseHandle(e); h_lost();
    }
    void turn(ID3D12Resource *r, D3D12_RESOURCE_STATES from, D3D12_RESOURCE_STATES to) {
        D3D12_RESOURCE_BARRIER b = {}; b.Transition = {r, D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES, from, to};
        if (from != to) l->ResourceBarrier(1, &b);
    }
};

static D3D12_RESOURCE_DESC shape(D3D12_RESOURCE_DIMENSION dim, DXGI_FORMAT f, u64 w, u32 h, u32 d, u32 mips, D3D12_RESOURCE_FLAGS flags = D3D12_RESOURCE_FLAG_NONE, u32 samples = 1) {
    D3D12_RESOURCE_DESC r = {}; r.Dimension = dim; r.Width = w; r.Height = h; r.DepthOrArraySize = d; r.MipLevels = mips; r.Format = f; r.SampleDesc.Count = samples; r.Flags = flags;
    if (dim == D3D12_RESOURCE_DIMENSION_BUFFER) r.Layout = D3D12_TEXTURE_LAYOUT_ROW_MAJOR;
    return r;
}
static D3D12_RESOURCE_DESC bytes(u64 n, D3D12_RESOURCE_FLAGS flags = D3D12_RESOURCE_FLAG_NONE) { return shape(D3D12_RESOURCE_DIMENSION_BUFFER, DXGI_FORMAT_UNKNOWN, n, 1, 1, 1, flags); }
static P<ID3D12Resource> make(const D3D12_RESOURCE_DESC &d, D3D12_HEAP_TYPE type, D3D12_RESOURCE_STATES state, const D3D12_CLEAR_VALUE *clear = 0) {
    D3D12_HEAP_PROPERTIES hp = {}; hp.Type = type; P<ID3D12Resource> r;
    must(dev->CreateCommittedResource(&hp, D3D12_HEAP_FLAG_NONE, &d, state, clear, IID_PPV_ARGS(&r)), "CreateCommittedResource"); return r;
}

// Copies a resource to or from a buffer. `tight` says how the bytes lie: rows
// without gaps, subresource after subresource.
struct Foot { vector<D3D12_PLACED_SUBRESOURCE_FOOTPRINT> at; vector<UINT> rows; vector<UINT64> size; UINT64 total = 0; u32 tight = 0; };
static Foot foot(D3D12_RESOURCE_DESC d) {
    Foot f; u32 n = d.MipLevels * (d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D ? 1 : d.DepthOrArraySize);
    f.at.resize(n); f.rows.resize(n); f.size.resize(n);
    dev->GetCopyableFootprints(&d, 0, n, 0, f.at.data(), f.rows.data(), f.size.data(), &f.total);
    for (u32 i = 0; i < n; i++) f.tight += f.size[i] * f.rows[i] * f.at[i].Footprint.Depth;
    return f;
}
static void tight(const Foot &f, u8 *mapped, u8 *data, bool up) {
    for (u32 i = 0; i < f.at.size(); i++) for (u32 z = 0; z < f.at[i].Footprint.Depth; z++) for (u32 y = 0; y < f.rows[i]; y++, data += f.size[i]) {
        u8 *m = mapped + f.at[i].Offset + (u64)f.at[i].Footprint.RowPitch * (z * f.rows[i] + y);
        if (up) memcpy(m, data, f.size[i]); else memcpy(data, m, f.size[i]);
    }
}
static void copy(List &l, ID3D12Resource *tex, ID3D12Resource *buf, const Foot &f, bool up) {
    if (tex->GetDesc().Dimension == D3D12_RESOURCE_DIMENSION_BUFFER) { if (up) l->CopyResource(tex, buf); else l->CopyResource(buf, tex); return; }
    for (u32 i = 0; i < f.at.size(); i++) {
        D3D12_TEXTURE_COPY_LOCATION t = {}, b = {}; t.pResource = tex; t.Type = D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX; t.SubresourceIndex = i;
        b.pResource = buf; b.Type = D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT; b.PlacedFootprint = f.at[i];
        l->CopyTextureRegion(up ? &t : &b, 0, 0, 0, up ? &b : &t, 0);
    }
}

// ---- The world's resources.

struct Thing { const char *name; u32 id; Rule rule; D3D12_RESOURCE_DESC d; bool uav; P<ID3D12Resource> up, r; };
static vector<Thing> things;
static Thing &thing(const string &n) { for (auto &t : things) if (n == t.name) return t; die(n.c_str(), 0); return things[0]; }

static void plan() {
    const DXGI_FORMAT C = DXGI_FORMAT_R8G8B8A8_UNORM, R32 = DXGI_FORMAT_R32_UINT; const auto D1 = D3D12_RESOURCE_DIMENSION_TEXTURE1D, D2 = D3D12_RESOURCE_DIMENSION_TEXTURE2D, D3 = D3D12_RESOURCE_DIMENSION_TEXTURE3D;
    const auto UA = D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
    auto add = [](const char *n, u32 id, Rule rule, D3D12_RESOURCE_DESC d) { things.push_back({n, id, rule, d, (d.Flags & D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS) != 0}); };
    add("b0", 200, CONSTS, bytes(256)); add("b2", 202, CONSTS, bytes(256)); add("t40", 40, W, bytes(1024)); add("u20", 120, W, bytes(1024, UA));
    add("t0", 0, RAW, bytes(4096)); add("t1", 1, STRUCTS, bytes(32 * 64)); add("t2", 2, W, bytes(256)); add("t3", 3, W, bytes(256)); add("t4", 4, NICE, bytes(512));
    add("t5", 5, W, shape(D1, C, 16, 1, 1, 5)); add("t6", 6, W, shape(D1, C, 16, 1, 3, 5)); add("t7", 7, W, shape(D2, C, 16, 16, 1, 5)); add("t8", 8, W, shape(D2, C, 16, 8, 3, 5));
    add("t9", 9, W, shape(D3, C, 8, 8, 8, 4)); add("t10", 10, W, shape(D2, C, 8, 8, 6, 4)); add("t11", 11, W, shape(D2, C, 8, 8, 12, 4));
    add("t13", 13, UNIT, shape(D2, DXGI_FORMAT_R32_FLOAT, 16, 16, 1, 1)); add("t14", 14, W, shape(D2, R32, 16, 16, 1, 1));
    add("t16", 16, W, shape(D2, C, 4, 4, 1, 1)); add("t17", 17, W, shape(D2, C, 4, 4, 1, 1)); add("t18", 18, W, shape(D2, C, 4, 4, 1, 1)); add("t19", 19, W, shape(D2, C, 4, 4, 1, 1));
    add("u0", 100, ZERO, bytes(16384, UA)); add("u1", 101, W, bytes(1024, UA)); add("u2", 102, W, bytes(256, UA)); add("u3", 103, NICE, bytes(1024, UA));
    add("u4", 104, NICE, shape(D2, DXGI_FORMAT_R32G32B32A32_FLOAT, 8, 8, 1, 1, UA)); add("u5", 105, W, shape(D2, R32, 8, 8, 1, 1, UA)); add("u6", 106, W, shape(D1, R32, 8, 1, 1, 1, UA));
    add("u7", 107, W, shape(D2, R32, 8, 8, 2, 1, UA)); add("u8", 108, W, shape(D3, R32, 4, 4, 4, 1, UA)); add("u9", 109, W, shape(D2, DXGI_FORMAT_R32G32_UINT, 8, 8, 1, 1, UA));
    add("u10", 110, W, bytes(256, UA)); add("u11", 111, W, shape(D1, R32, 8, 1, 2, 1, UA));
    add("c1", 0, ZERO, bytes(4, UA)); add("v0", 300, VERTS, bytes(32 * 256)); add("v1", 301, NICE, bytes(16 * 64));
    for (auto &t : things) {
        Foot f = foot(t.d); vector<u32> data(f.tight / 4);
        for (u32 k = 0; k < data.size(); k++) data[k] = !strcmp(t.name, "c1") ? 5 : value(t.rule, t.id, k);
        bool buf = t.d.Dimension == D3D12_RESOURCE_DIMENSION_BUFFER;
        t.up = make(bytes(buf ? t.d.Width : f.total), D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ);
        u8 *m; must(t.up->Map(0, 0, (void **)&m), "Map"); if (buf) memcpy(m, data.data(), f.tight); else tight(f, m, (u8 *)data.data(), true); t.up->Unmap(0, 0);
    }
}

struct Heap { P<ID3D12DescriptorHeap> h; u32 step; D3D12_CPU_DESCRIPTOR_HANDLE at(u32 i) { auto c = h->GetCPUDescriptorHandleForHeapStart(); c.ptr += (u64)i * step; return c; } };
static Heap heap(D3D12_DESCRIPTOR_HEAP_TYPE type, u32 n) {
    bool seen = type == D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV || type == D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER;
    D3D12_DESCRIPTOR_HEAP_DESC d = {type, n, seen ? D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE : D3D12_DESCRIPTOR_HEAP_FLAG_NONE, 0};
    Heap h; must(dev->CreateDescriptorHeap(&d, IID_PPV_ARGS(&h.h)), "CreateDescriptorHeap"); h.step = dev->GetDescriptorHandleIncrementSize(type); return h;
}

static Heap views, samplers;
static void describe() {
    D3D12_CONSTANT_BUFFER_VIEW_DESC cb = {thing("b0").r->GetGPUVirtualAddress(), 256}; dev->CreateConstantBufferView(&cb, views.at(0));
    const DXGI_FORMAT C = DXGI_FORMAT_R8G8B8A8_UNORM, R32 = DXGI_FORMAT_R32_UINT;
    for (u32 i = 0; i < 30; i++) {
        D3D12_SHADER_RESOURCE_VIEW_DESC s = {}; s.Shader4ComponentMapping = D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING; s.Format = C;
        string n = "t" + std::to_string(i); ID3D12Resource *r = i == 12 ? (ID3D12Resource *)msaa : i < 20 && i != 15 ? (ID3D12Resource *)thing(n).r : 0;
        auto buf = [&](DXGI_FORMAT f, u32 count, u32 stride, D3D12_BUFFER_SRV_FLAGS fl) { s.Format = f; s.ViewDimension = D3D12_SRV_DIMENSION_BUFFER; s.Buffer = {0, count, stride, fl}; };
        switch (i) {
        case 0: buf(DXGI_FORMAT_R32_TYPELESS, 1024, 0, D3D12_BUFFER_SRV_FLAG_RAW); break;
        case 1: buf(DXGI_FORMAT_UNKNOWN, 64, 32, D3D12_BUFFER_SRV_FLAG_NONE); break;
        case 2: buf(C, 64, 0, D3D12_BUFFER_SRV_FLAG_NONE); break;
        case 3: buf(R32, 64, 0, D3D12_BUFFER_SRV_FLAG_NONE); break;
        case 4: buf(DXGI_FORMAT_R32G32_FLOAT, 64, 0, D3D12_BUFFER_SRV_FLAG_NONE); break;
        case 5: s.ViewDimension = D3D12_SRV_DIMENSION_TEXTURE1D; s.Texture1D.MipLevels = 5; break;
        case 6: s.ViewDimension = D3D12_SRV_DIMENSION_TEXTURE1DARRAY; s.Texture1DArray.MipLevels = 5; s.Texture1DArray.ArraySize = 3; break;
        case 8: s.ViewDimension = D3D12_SRV_DIMENSION_TEXTURE2DARRAY; s.Texture2DArray.MipLevels = 5; s.Texture2DArray.ArraySize = 3; break;
        case 9: s.ViewDimension = D3D12_SRV_DIMENSION_TEXTURE3D; s.Texture3D.MipLevels = 4; break;
        case 10: s.ViewDimension = D3D12_SRV_DIMENSION_TEXTURECUBE; s.TextureCube.MipLevels = 4; break;
        case 11: s.ViewDimension = D3D12_SRV_DIMENSION_TEXTURECUBEARRAY; s.TextureCubeArray.MipLevels = 4; s.TextureCubeArray.NumCubes = 2; break;
        case 12: s.ViewDimension = D3D12_SRV_DIMENSION_TEXTURE2DMS; break;
        default:
            if (i >= 20) { buf(DXGI_FORMAT_R32_TYPELESS, 0, 0, D3D12_BUFFER_SRV_FLAG_RAW); break; }
            s.Format = i == 13 ? DXGI_FORMAT_R32_FLOAT : i == 14 ? R32 : C; s.ViewDimension = D3D12_SRV_DIMENSION_TEXTURE2D; s.Texture2D.MipLevels = i == 7 ? 5 : 1;
        }
        dev->CreateShaderResourceView(r, &s, views.at(1 + i));
    }
    for (u32 i = 0; i < 16; i++) {
        D3D12_UNORDERED_ACCESS_VIEW_DESC s = {}; s.Format = R32; ID3D12Resource *r = i < 12 ? (ID3D12Resource *)thing("u" + std::to_string(i)).r : 0;
        auto buf = [&](DXGI_FORMAT f, u32 count, u32 stride, D3D12_BUFFER_UAV_FLAGS fl) { s.Format = f; s.ViewDimension = D3D12_UAV_DIMENSION_BUFFER; s.Buffer = {0, count, stride, 0, fl}; };
        switch (i) {
        case 0: buf(DXGI_FORMAT_R32_TYPELESS, 4096, 0, D3D12_BUFFER_UAV_FLAG_RAW); break;
        case 1: buf(DXGI_FORMAT_UNKNOWN, 64, 16, D3D12_BUFFER_UAV_FLAG_NONE); break;
        case 2: buf(R32, 64, 0, D3D12_BUFFER_UAV_FLAG_NONE); break;
        case 3: buf(DXGI_FORMAT_R32G32B32A32_FLOAT, 64, 0, D3D12_BUFFER_UAV_FLAG_NONE); break;
        case 4: s.Format = DXGI_FORMAT_R32G32B32A32_FLOAT; s.ViewDimension = D3D12_UAV_DIMENSION_TEXTURE2D; break;
        case 6: s.ViewDimension = D3D12_UAV_DIMENSION_TEXTURE1D; break;
        case 7: s.ViewDimension = D3D12_UAV_DIMENSION_TEXTURE2DARRAY; s.Texture2DArray.ArraySize = 2; break;
        case 8: s.ViewDimension = D3D12_UAV_DIMENSION_TEXTURE3D; s.Texture3D.WSize = 4; break;
        case 10: buf(DXGI_FORMAT_R32_SINT, 64, 0, D3D12_BUFFER_UAV_FLAG_NONE); break;
        case 11: s.ViewDimension = D3D12_UAV_DIMENSION_TEXTURE1DARRAY; s.Texture1DArray.ArraySize = 2; break;
        default:
            if (i >= 12) { buf(DXGI_FORMAT_R32_TYPELESS, 0, 0, D3D12_BUFFER_UAV_FLAG_RAW); break; }
            if (i == 9) s.Format = DXGI_FORMAT_R32G32_UINT;
            s.ViewDimension = D3D12_UAV_DIMENSION_TEXTURE2D;
        }
        dev->CreateUnorderedAccessView(r, i == 1 ? (ID3D12Resource *)thing("c1").r : 0, &s, views.at(31 + i));
    }
}

static void sampling() {
    samplers = heap(D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER, 6);
    const auto WR = D3D12_TEXTURE_ADDRESS_MODE_WRAP, CL = D3D12_TEXTURE_ADDRESS_MODE_CLAMP, MI = D3D12_TEXTURE_ADDRESS_MODE_MIRROR, BO = D3D12_TEXTURE_ADDRESS_MODE_BORDER, MO = D3D12_TEXTURE_ADDRESS_MODE_MIRROR_ONCE;
    const auto NEVER = D3D12_COMPARISON_FUNC_NEVER, LE = D3D12_COMPARISON_FUNC_LESS_EQUAL; const float MAX = D3D12_FLOAT32_MAX;
    const D3D12_SAMPLER_DESC s[6] = {
        {D3D12_FILTER_MIN_MAG_MIP_LINEAR, WR, WR, WR, 0, 1, NEVER, {}, 0, MAX}, {D3D12_FILTER_MIN_MAG_MIP_POINT, CL, CL, CL, 0, 1, NEVER, {}, 0, MAX},
        {D3D12_FILTER_COMPARISON_MIN_MAG_MIP_LINEAR, CL, CL, CL, 0, 1, LE, {}, 0, MAX}, {D3D12_FILTER_MIN_MAG_MIP_LINEAR, MI, MI, MI, 0, 1, NEVER, {}, 0, MAX},
        {D3D12_FILTER_MIN_MAG_MIP_LINEAR, BO, BO, BO, 0, 1, NEVER, {1, 1, 1, 1}, 0, MAX}, {D3D12_FILTER_MIN_MAG_LINEAR_MIP_POINT, MO, MO, MO, 0.5f, 1, NEVER, {}, 0, 3}};
    for (u32 i = 0; i < 6; i++) dev->CreateSampler(&s[i], samplers.at(i));
}

static void signature() {
    const auto CB = D3D12_DESCRIPTOR_RANGE_TYPE_CBV, SR = D3D12_DESCRIPTOR_RANGE_TYPE_SRV, UA = D3D12_DESCRIPTOR_RANGE_TYPE_UAV, SA = D3D12_DESCRIPTOR_RANGE_TYPE_SAMPLER;
    const D3D12_DESCRIPTOR_RANGE all[3] = {{CB, 1, 0, 0, 0}, {SR, 30, 0, 0, 1}, {UA, 16, 0, 0, 31}}, smp = {SA, 6, 0, 0, 0}, many = {SR, UINT_MAX, 0, 1, 0};
    D3D12_ROOT_PARAMETER p[7] = {};
    p[0].DescriptorTable = {3, all}; p[1].DescriptorTable = {1, &smp}; p[6].DescriptorTable = {1, &many};
    p[2].ParameterType = D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS; p[2].Constants = {1, 0, 8};
    p[3].ParameterType = D3D12_ROOT_PARAMETER_TYPE_CBV; p[3].Descriptor = {2, 0};
    p[4].ParameterType = D3D12_ROOT_PARAMETER_TYPE_SRV; p[4].Descriptor = {40, 0};
    p[5].ParameterType = D3D12_ROOT_PARAMETER_TYPE_UAV; p[5].Descriptor = {20, 0};
    D3D12_STATIC_SAMPLER_DESC st = {}; st.Filter = D3D12_FILTER_MIN_MAG_MIP_LINEAR; st.AddressU = st.AddressV = st.AddressW = D3D12_TEXTURE_ADDRESS_MODE_CLAMP; st.MaxAnisotropy = 1; st.ComparisonFunc = D3D12_COMPARISON_FUNC_NEVER; st.MaxLOD = D3D12_FLOAT32_MAX; st.RegisterSpace = 2;
    D3D12_ROOT_SIGNATURE_DESC d = {7, p, 1, &st, D3D12_ROOT_SIGNATURE_FLAG_ALLOW_INPUT_ASSEMBLER_INPUT_LAYOUT | D3D12_ROOT_SIGNATURE_FLAG_CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED | D3D12_ROOT_SIGNATURE_FLAG_SAMPLER_HEAP_DIRECTLY_INDEXED};
    P<ID3DBlob> b, e; HRESULT h = D3D12SerializeRootSignature(&d, D3D_ROOT_SIGNATURE_VERSION_1_0, &b, &e); if (h) die(e ? (char *)e->GetBufferPointer() : "root signature", h);
    must(dev->CreateRootSignature(0, b->GetBufferPointer(), b->GetBufferSize(), IID_PPV_ARGS(&root)), "CreateRootSignature");
}

// ---- Compiling.

typedef vector<u8> Blob;
static wstring wide(const string &s) { return wstring(s.begin(), s.end()); }

static Blob compile(const string &source, const string &target, const string &entry, const vector<string> &flags, string &complaint) {
    vector<wstring> a = {L"-T", wide(target), L"-Qstrip_debug", L"-Qstrip_reflect", L"-no-warnings"};
    if (!entry.empty()) { a.push_back(L"-E"); a.push_back(wide(entry)); }
    for (auto &f : flags) a.push_back(wide(f));
    vector<LPCWSTR> p; for (auto &s : a) p.push_back(s.c_str());
    DxcBuffer b = {source.data(), source.size(), DXC_CP_UTF8}; P<IDxcResult> r; must(compiler->Compile(&b, p.data(), p.size(), 0, IID_PPV_ARGS(&r)), "Compile");
    HRESULT h; r->GetStatus(&h); P<IDxcBlobEncoding> e; r->GetErrorBuffer(&e); if (e && e->GetBufferSize() > 1) complaint.assign((char *)e->GetBufferPointer(), e->GetBufferSize());
    P<IDxcBlob> o; if (h >= 0) r->GetResult(&o);
    return o ? Blob((u8 *)o->GetBufferPointer(), (u8 *)o->GetBufferPointer() + o->GetBufferSize()) : Blob();
}

static Blob assemble(const string &text, bool keep, string &complaint) {
    P<IDxcBlobEncoding> in, e; must(utils->CreateBlob(text.data(), text.size(), DXC_CP_UTF8, &in), "CreateBlob");
    P<IDxcOperationResult> r; HRESULT h; must(assembler->AssembleToContainer(in, &r), "Assemble"); r->GetStatus(&h);
    r->GetErrorBuffer(&e); if (e && e->GetBufferSize() > 1) complaint.assign((char *)e->GetBufferPointer(), e->GetBufferSize());
    if (h < 0) return {};
    P<IDxcBlob> o; r->GetResult(&o); P<IDxcOperationResult> v;
    P<IDxcContainerBuilder> builder; must(from_dxc(CLSID_DxcContainerBuilder, IID_PPV_ARGS(&builder)), "container builder"); // good for one container
    if (builder->Load(o) >= 0 && builder->RemovePart(DXC_PART_REFLECTION_DATA) >= 0 && builder->SerializeContainer(&r) >= 0) r->GetResult(&o); // as -Qstrip_reflect does
    must(validator->Validate(o, DxcValidatorFlags_InPlaceEdit, &v), "Validate"); v->GetStatus(&h);
    if (h < 0) { v->GetErrorBuffer(&e); if (e) complaint.assign((char *)e->GetBufferPointer(), e->GetBufferSize()); if (!keep) return {}; }
    return Blob((u8 *)o->GetBufferPointer(), (u8 *)o->GetBufferPointer() + o->GetBufferSize());
}

static string listing(const Blob &b) {
    DxcBuffer d = {b.data(), b.size(), 0}; P<IDxcResult> r; if (compiler->Disassemble(&d, IID_PPV_ARGS(&r)) < 0) return "";
    P<IDxcBlob> o; r->GetResult(&o); return o ? string((char *)o->GetBufferPointer(), o->GetBufferSize()) : "";
}

// ---- Running.

struct Out { string name; u32 which, limit; Blob data; };
struct Shader { string name, source; bool text, draw = false, only = false, keep = false; vector<string> variants; u32 n[3] = {1, 1, 1}, samples = 1; float about = 0; vector<Out> out; };

static D3D12_SHADER_BYTECODE code(const Blob &b) { return {b.data(), b.size()}; }

static HRESULT pipeline(const Shader &s, const vector<Blob> &blobs, P<ID3D12PipelineState> &pso) {
    if (!s.draw) { D3D12_COMPUTE_PIPELINE_STATE_DESC d = {}; d.pRootSignature = root; d.CS = code(blobs[0]); return dev->CreateComputePipelineState(&d, IID_PPV_ARGS(&pso)); }
    const D3D12_INPUT_ELEMENT_DESC in[3] = {{"ATTR", 0, DXGI_FORMAT_R32G32B32A32_FLOAT, 0, 0, D3D12_INPUT_CLASSIFICATION_PER_VERTEX_DATA, 0}, {"ATTR", 1, DXGI_FORMAT_R32G32B32A32_UINT, 0, 16, D3D12_INPUT_CLASSIFICATION_PER_VERTEX_DATA, 0}, {"INST", 0, DXGI_FORMAT_R32G32B32A32_FLOAT, 1, 0, D3D12_INPUT_CLASSIFICATION_PER_INSTANCE_DATA, 1}};
    D3D12_GRAPHICS_PIPELINE_STATE_DESC d = {}; d.pRootSignature = root; d.VS = code(blobs[0]); d.PS = code(blobs[1]); d.InputLayout = {in, 3};
    for (auto &t : d.BlendState.RenderTarget) t.RenderTargetWriteMask = 15;
    d.SampleMask = ~0u; d.RasterizerState.FillMode = D3D12_FILL_MODE_SOLID; d.RasterizerState.CullMode = D3D12_CULL_MODE_NONE; d.RasterizerState.DepthClipEnable = TRUE; d.RasterizerState.MultisampleEnable = s.samples > 1;
    d.DepthStencilState.DepthEnable = TRUE; d.DepthStencilState.DepthWriteMask = D3D12_DEPTH_WRITE_MASK_ALL; d.DepthStencilState.DepthFunc = D3D12_COMPARISON_FUNC_ALWAYS;
    d.PrimitiveTopologyType = D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE; d.NumRenderTargets = 4; for (int i = 0; i < 4; i++) d.RTVFormats[i] = DXGI_FORMAT_R32G32B32A32_FLOAT;
    d.DSVFormat = DXGI_FORMAT_D32_FLOAT; d.SampleDesc.Count = s.samples; return dev->CreateGraphicsPipelineState(&d, IID_PPV_ARGS(&pso));
}

static void bind(List &l, bool draw) {
    ID3D12DescriptorHeap *h[2] = {views.h, samplers.h}; l->SetDescriptorHeaps(2, h);
    auto v = views.h->GetGPUDescriptorHandleForHeapStart(), s = samplers.h->GetGPUDescriptorHandleForHeapStart(), m = v; m.ptr += 17 * views.step;
    auto b2 = thing("b2").r->GetGPUVirtualAddress(), t40 = thing("t40").r->GetGPUVirtualAddress(), u20 = thing("u20").r->GetGPUVirtualAddress();
    if (draw) {
        l->SetGraphicsRootSignature(root); l->SetGraphicsRootDescriptorTable(0, v); l->SetGraphicsRootDescriptorTable(1, s); l->SetGraphicsRoot32BitConstants(2, 8, ROOT, 0);
        l->SetGraphicsRootConstantBufferView(3, b2); l->SetGraphicsRootShaderResourceView(4, t40); l->SetGraphicsRootUnorderedAccessView(5, u20); l->SetGraphicsRootDescriptorTable(6, m);
    } else {
        l->SetComputeRootSignature(root); l->SetComputeRootDescriptorTable(0, v); l->SetComputeRootDescriptorTable(1, s); l->SetComputeRoot32BitConstants(2, 8, ROOT, 0);
        l->SetComputeRootConstantBufferView(3, b2); l->SetComputeRootShaderResourceView(4, t40); l->SetComputeRootUnorderedAccessView(5, u20); l->SetComputeRootDescriptorTable(6, m);
    }
}

// Runs a pipeline in a fresh world and fills the outputs.
static void run(Shader &s, ID3D12PipelineState *pso) {
    List l; const auto READ = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE | D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE | D3D12_RESOURCE_STATE_VERTEX_AND_CONSTANT_BUFFER, WRITE = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
    const auto TREAD = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE | D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE;
    for (auto &t : things) {
        t.r = make(t.d, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON); l.turn(t.r, D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATE_COPY_DEST);
        copy(l, t.r, t.up, foot(t.d), true); l.turn(t.r, D3D12_RESOURCE_STATE_COPY_DEST, t.uav ? WRITE : t.d.Dimension == D3D12_RESOURCE_DIMENSION_BUFFER ? READ : TREAD);
    }
    describe(); bind(l, s.draw); l->SetPipelineState(pso);
    P<ID3D12Resource> targets[4], depth; Heap rt = heap(D3D12_DESCRIPTOR_HEAP_TYPE_RTV, 4), ds = heap(D3D12_DESCRIPTOR_HEAP_TYPE_DSV, 1);
    if (s.draw) {
        const float none[4] = {}; auto c = rt.at(0), d = ds.at(0);
        for (int i = 0; i < 4; i++) {
            targets[i] = make(shape(D3D12_RESOURCE_DIMENSION_TEXTURE2D, DXGI_FORMAT_R32G32B32A32_FLOAT, 16, 16, 1, 1, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET, s.samples), D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_RENDER_TARGET);
            dev->CreateRenderTargetView(targets[i], 0, rt.at(i)); l->ClearRenderTargetView(rt.at(i), none, 0, 0);
        }
        depth = make(shape(D3D12_RESOURCE_DIMENSION_TEXTURE2D, DXGI_FORMAT_D32_FLOAT, 16, 16, 1, 1, D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL, s.samples), D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_DEPTH_WRITE);
        dev->CreateDepthStencilView(depth, 0, d); l->ClearDepthStencilView(d, D3D12_CLEAR_FLAG_DEPTH, 1, 0, 0, 0); l->OMSetRenderTargets(4, &c, TRUE, &d);
        D3D12_VIEWPORT vp = {0, 0, 16, 16, 0, 1}; D3D12_RECT sc = {0, 0, 16, 16}; l->RSSetViewports(1, &vp); l->RSSetScissorRects(1, &sc);
        D3D12_VERTEX_BUFFER_VIEW vb[2] = {{thing("v0").r->GetGPUVirtualAddress(), 32 * 256, 32}, {thing("v1").r->GetGPUVirtualAddress(), 16 * 64, 16}};
        l->IASetVertexBuffers(0, 2, vb); l->IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST); l->DrawInstanced(s.n[0], s.n[1], 0, 0);
    } else l->Dispatch(s.n[0], s.n[1], s.n[2]);
    vector<P<ID3D12Resource>> back; vector<Foot> feet;
    for (auto &o : s.out) {
        bool target = o.which >= 100, dep = o.which == 110; ID3D12Resource *r = dep ? depth : target ? targets[o.which - 100] : thing(o.name).r;
        l.turn(r, dep ? D3D12_RESOURCE_STATE_DEPTH_WRITE : target ? D3D12_RESOURCE_STATE_RENDER_TARGET : WRITE, D3D12_RESOURCE_STATE_COPY_SOURCE);
        auto d = r->GetDesc(); Foot f = foot(d); back.push_back(make(bytes(d.Dimension == D3D12_RESOURCE_DIMENSION_BUFFER ? d.Width : f.total), D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST)); feet.push_back(f);
        copy(l, r, back.back(), f, false);
    }
    l.go();
    for (u32 i = 0; i < s.out.size(); i++) {
        u8 *m; must(back[i]->Map(0, 0, (void **)&m), "Map"); Blob b(feet[i].tight); tight(feet[i], m, b.data(), false);
        if (s.out[i].limit < b.size()) b.resize(s.out[i].limit);
        D3D12_RANGE none = {}; back[i]->Unmap(0, &none); s.out[i].data = b;
    }
}

// t12: each sample of each texel says which one it is.
static void multisampled() {
    const string hlsl = "float4 vs(uint i:SV_VertexID):SV_Position{return float4(i==1?3:-1,i==2?-3:1,0,1);}float4 ps(float4 p:SV_Position,uint s:SV_SampleIndex):SV_Target{uint2 q=p.xy;return float4((q.x*16+s)/255.0,q.y*16/255.0,s*64/255.0,1);}";
    string e; Blob v = compile(hlsl, "vs_6_0", "vs", {}, e), p = compile(hlsl, "ps_6_0", "ps", {}, e); if (v.empty() || p.empty()) die(e.c_str(), 0);
    D3D12_GRAPHICS_PIPELINE_STATE_DESC d = {}; d.pRootSignature = root; d.VS = code(v); d.PS = code(p); d.BlendState.RenderTarget[0].RenderTargetWriteMask = 15; d.SampleMask = ~0u;
    d.RasterizerState.FillMode = D3D12_FILL_MODE_SOLID; d.RasterizerState.CullMode = D3D12_CULL_MODE_NONE; d.PrimitiveTopologyType = D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE; d.NumRenderTargets = 1; d.RTVFormats[0] = DXGI_FORMAT_R8G8B8A8_UNORM; d.SampleDesc.Count = 4;
    P<ID3D12PipelineState> pso; must(dev->CreateGraphicsPipelineState(&d, IID_PPV_ARGS(&pso)), "t12's pipeline");
    msaa = make(shape(D3D12_RESOURCE_DIMENSION_TEXTURE2D, DXGI_FORMAT_R8G8B8A8_UNORM, 8, 8, 1, 1, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET, 4), D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_RENDER_TARGET);
    Heap rt = heap(D3D12_DESCRIPTOR_HEAP_TYPE_RTV, 1); dev->CreateRenderTargetView(msaa, 0, rt.at(0)); auto c = rt.at(0);
    List l; l->SetPipelineState(pso); l->SetGraphicsRootSignature(root); l->OMSetRenderTargets(1, &c, FALSE, 0); D3D12_VIEWPORT vp = {0, 0, 8, 8, 0, 1}; D3D12_RECT sc = {0, 0, 8, 8}; l->RSSetViewports(1, &vp); l->RSSetScissorRects(1, &sc);
    l->IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST); l->DrawInstanced(3, 1, 0, 0);
    l.turn(msaa, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE | D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE); l.go();
}

// ---- The start, and what WARP can do.

static void abilities() {
    D3D12_FEATURE_DATA_SHADER_MODEL m = {(D3D_SHADER_MODEL)0x69}; while (m.HighestShaderModel > 0x60 && dev->CheckFeatureSupport(D3D12_FEATURE_SHADER_MODEL, &m, sizeof m) < 0) m.HighestShaderModel = (D3D_SHADER_MODEL)(m.HighestShaderModel - 1);
    D3D12_FEATURE_DATA_D3D12_OPTIONS o = {}; D3D12_FEATURE_DATA_D3D12_OPTIONS1 o1 = {}; D3D12_FEATURE_DATA_D3D12_OPTIONS3 o3 = {}; D3D12_FEATURE_DATA_D3D12_OPTIONS4 o4 = {}; D3D12_FEATURE_DATA_D3D12_OPTIONS9 o9 = {}; D3D12_FEATURE_DATA_D3D12_OPTIONS11 o11 = {}; D3D12_FEATURE_DATA_D3D12_OPTIONS14 o14 = {};
    dev->CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS, &o, sizeof o); dev->CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS1, &o1, sizeof o1); dev->CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS3, &o3, sizeof o3); dev->CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS4, &o4, sizeof o4);
    dev->CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS9, &o9, sizeof o9); dev->CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS11, &o11, sizeof o11); dev->CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS14, &o14, sizeof o14);
    printf("shader model 6.%d, native 16-bit %d, int64 %d, doubles %d, min precision %d, waves %d (%u to %u lanes, %u in all), 64-bit atomics: typed %d groupshared %d heap %d\n", m.HighestShaderModel & 15, o4.Native16BitShaderOpsSupported, o1.Int64ShaderOps, o.DoublePrecisionFloatShaderOps, o.MinPrecisionSupport, o1.WaveOps, o1.WaveLaneCountMin, o1.WaveLaneCountMax, o1.TotalLaneCount, o9.AtomicInt64OnTypedResourceSupported, o9.AtomicInt64OnGroupSharedSupported, o11.AtomicInt64OnDescriptorHeapResourceSupported);
    printf("barycentrics %d, typed UAV load %d, rasterizer ordered %d, stencil reference %d, tiled resources tier %d, binding tier %d, conservative raster tier %d, view instancing tier %d, texture ops %d\n", o3.BarycentricsSupported, o.TypedUAVLoadAdditionalFormats, o.ROVsSupported, o.PSSpecifiedStencilRefSupported, o.TiledResourcesTier, o.ResourceBindingTier, o.ConservativeRasterizationTier, o3.ViewInstancingTier, o14.AdvancedTextureOpsSupported);
}

static void device(bool tell) {
    things.clear(); views = samplers = Heap(); msaa = P<ID3D12Resource>(); root = P<ID3D12RootSignature>(); queue = P<ID3D12CommandQueue>(); dev = P<ID3D12Device>(); // a lost one goes only when nothing holds it
    P<IDXGIFactory4> f; must(CreateDXGIFactory1(IID_PPV_ARGS(&f)), "factory"); P<IDXGIAdapter> a; must(f->EnumWarpAdapter(IID_PPV_ARGS(&a)), "WARP");
    must(D3D12CreateDevice(a, D3D_FEATURE_LEVEL_12_0, IID_PPV_ARGS(&dev)), "device");
    D3D12_COMMAND_QUEUE_DESC q = {}; must(dev->CreateCommandQueue(&q, IID_PPV_ARGS(&queue)), "queue");
    if (tell) abilities();
    signature(); views = heap(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, 47); sampling(); plan(); multisampled();
}

static void start() {
    string dir = getenv("DXC_DIR") ? getenv("DXC_DIR") : "C:\\Program Files (x86)\\Windows Kits\\10\\bin\\10.0.26100.0\\x64";
    HMODULE dxil = LoadLibraryExA((dir + "\\dxil.dll").c_str(), 0, LOAD_WITH_ALTERED_SEARCH_PATH), dxc = LoadLibraryExA((dir + "\\dxcompiler.dll").c_str(), 0, LOAD_WITH_ALTERED_SEARCH_PATH);
    if (!dxil || !dxc) die("dxil.dll and dxcompiler.dll: set DXC_DIR", GetLastError());
    auto make_c = (DxcCreateInstanceProc)(void *)GetProcAddress(dxc, "DxcCreateInstance"), make_v = (DxcCreateInstanceProc)(void *)GetProcAddress(dxil, "DxcCreateInstance");
    must(make_c(CLSID_DxcCompiler, IID_PPV_ARGS(&compiler)), "compiler"); must(make_c(CLSID_DxcUtils, IID_PPV_ARGS(&utils)), "utils"); must(make_c(CLSID_DxcAssembler, IID_PPV_ARGS(&assembler)), "assembler"); from_dxc = make_c; must(make_v(CLSID_DxcValidator, IID_PPV_ARGS(&validator)), "validator");
    P<ID3D12Debug> debug; if (getenv("D3D_DEBUG") && D3D12GetDebugInterface(IID_PPV_ARGS(&debug)) >= 0) debug->EnableDebugLayer();
    device(true);
}

// ---- The shader files.

static vector<string> words(const string &s) { std::istringstream i(s); vector<string> r; for (string w; i >> w;) r.push_back(w); return r; }
static string trim(string s) { while (!s.empty() && isspace((u8)s.back())) s.pop_back(); size_t i = 0; while (i < s.size() && isspace((u8)s[i])) i++; return s.substr(i); }

static Shader read(const fs::path &file, const string &name) {
    std::ifstream f(file, std::ios::binary); std::stringstream b; b << f.rdbuf();
    Shader s; s.name = name; s.source = b.str(); s.text = file.extension() == ".ll"; const string mark = s.text ? ";" : "//";
    std::istringstream lines(s.source);
    for (string l; std::getline(lines, l);) {
        l = trim(l); if (l.empty()) continue; if (l.compare(0, mark.size(), mark)) break;
        vector<string> w = words(l.substr(mark.size())); if (w.empty()) continue;
        if (w[0] == "run") { std::istringstream v(l.substr(l.find("run") + 3)); for (string x; std::getline(v, x, '|');) s.variants.push_back(trim(x)); }
        else if (w[0] == "groups" && w.size() == 4) for (int i = 0; i < 3; i++) s.n[i] = stoul(w[i + 1]);
        else if (w[0] == "draw" && w.size() == 3) { s.draw = true; for (int i = 0; i < 2; i++) s.n[i] = stoul(w[i + 1]); }
        else if (w[0] == "samples" && w.size() == 2) s.samples = stoul(w[1]);
        else if (w[0] == "about" && w.size() == 2) s.about = stof(w[1]);
        else if (w[0] == "only" && w.size() == 1) s.only = true;
        else if (w[0] == "unsigned" && w.size() == 1) s.only = s.keep = true;
        else if (w[0] == "out") for (u32 i = 1; i < w.size(); i++) {
            size_t c = w[i].find(':'); Out o; o.name = w[i].substr(0, c); o.limit = c == string::npos ? ~0u : stoul(w[i].substr(c + 1));
            o.which = o.name == "depth" ? 110 : o.name[0] == 't' ? 100 + stoul(o.name.substr(6)) : (o.name[0] == 'c' ? 50 : 0) + stoul(o.name.substr(1)); s.out.push_back(o);
        }
    }
    if (s.draw) s.n[2] = s.samples;
    if (s.variants.empty()) die((name + ": no `run`").c_str(), 0);
    if (s.out.empty() && !s.only) die((name + ": no `out`").c_str(), 0);
    return s;
}

static void put(Blob &b, const void *p, size_t n) { b.insert(b.end(), (u8 *)p, (u8 *)p + n); }
template <class T> static void put(Blob &b, T v) { put(b, &v, sizeof v); }
static void put(Blob &b, const string &s) { put(b, (uint16_t)s.size()); put(b, s.data(), s.size()); }

int main(int argc, char **argv) {
    if (argc < 3) die("run.exe <shader folder> <windows.bin | -> [name] [folder for listings]", 0);
    const fs::path dir = argv[1]; const string filter = argc > 3 ? argv[3] : ""; const bool show = argc > 3; bool good = true;
    setvbuf(stdout, 0, _IONBF, 0); start();
    vector<Shader> all;
    for (auto &e : fs::recursive_directory_iterator(dir)) if (e.path().extension() == ".hlsl" || e.path().extension() == ".ll") {
        string n = fs::relative(e.path(), dir).replace_extension().generic_string(); if (n.find(filter) != string::npos) all.push_back(read(e.path(), n));
    }
    std::sort(all.begin(), all.end(), [](const Shader &a, const Shader &b) { return a.name < b.name; });
    Blob file, entries; u32 count = 0;
    for (auto &s : all) {
        vector<Out> first; u32 at = 0; bool same = true; // `at`: the first variant that ran
        for (u32 v = 0; v < s.variants.size(); v++) {
            vector<string> w = words(s.variants[v]); string model = w[0], complaint; w.erase(w.begin()); vector<Blob> blobs;
            printf("%-28s %-34s ", s.name.c_str(), s.variants[v].c_str()); // before the compiler, which can crash
            if (s.text) blobs = {assemble(s.source, s.keep, complaint)};
            else if (s.draw) { blobs.push_back(compile(s.source, "vs_" + model, "vs", w, complaint)); if (complaint.empty()) blobs.push_back(compile(s.source, "ps_" + model, "ps", w, complaint)); }
            else blobs = {compile(s.source, model, model.compare(0, 4, "lib_") ? "main" : "", w, complaint)};
            bool bad = false; u32 size = 0; for (auto &b : blobs) { bad |= b.empty(); size += b.size(); }
            for (auto &b : blobs) if (!b.empty() && !*std::max_element(&b[4], &b[20]) && !s.keep) { bad = true; complaint += "not signed"; }
            if (bad || (show && !complaint.empty())) printf("\n%s\n", complaint.c_str());
            if (bad) { good = false; continue; }
            if (argc > 4) for (u32 i = 0; i < blobs.size(); i++) { string n = s.name + "." + std::to_string(v) + (s.draw ? i ? ".ps" : ".vs" : "") + ".txt"; std::replace(n.begin(), n.end(), '/', '.'); std::ofstream(fs::path(argv[4]) / n, std::ios::binary) << listing(blobs[i]); }
            HRESULT h = 0; string note; bool ran = false, lost = false;
            if (!s.only) {
                P<ID3D12PipelineState> pso; h = pipeline(s, blobs, pso);
                if (h >= 0) try {
                    h_lost(); h = 0; run(s, pso); vector<Out> once = s.out; run(s, pso); ran = true;
                    for (u32 i = 0; i < once.size(); i++) if (once[i].data != s.out[i].data) { note += " UNSTEADY " + once[i].name; good = false; }
                    if (first.empty()) { first = s.out; at = v; } else for (u32 i = 0; i < first.size(); i++) if (first[i].data != s.out[i].data) { same = false; note += " differs in " + first[i].name; }
                } catch (Lost l) { h = l.why; ran = good = false; lost = true; note = " THE DEVICE IS LOST"; }
            }
            if (lost) device(false);
            printf("%08lx %6u%s\n", (long)h, size, note.c_str());
            if (show && ran) for (auto &o : s.out) {
                printf("%s", o.name.c_str());
                for (u32 i = 0; i + 4 <= o.data.size(); i += 4) { u32 x; memcpy(&x, &o.data[i], 4); if (i % 32 == 0) printf("\n%5u:", i); float f; memcpy(&f, &x, 4); if (getenv("FLOATS")) printf(" %-12g", f); else printf(" %08x", x); }
                printf("\n");
            }
            put(entries, s.name); put(entries, s.variants[v]); put(entries, (u8)(s.only ? 2 : s.draw)); put(entries, (u32)h); put(entries, s.about); for (u32 x : s.n) put(entries, x);
            put(entries, (u8)blobs.size()); for (auto &b : blobs) { put(entries, (u32)b.size()); put(entries, b.data(), b.size()); }
            put(entries, (u8)(ran ? s.out.size() : 0));
            if (ran) for (u32 i = 0; i < s.out.size(); i++) { put(entries, (u8)s.out[i].which); const Blob &d = s.out[i].data; if (v != at && first[i].data == d) put(entries, ~0u); else { put(entries, (u32)d.size()); put(entries, d.data(), d.size()); } }
            count++;
        }
        if (!same) printf("%-28s its variants differ\n", s.name.c_str());
    }
    if (!show) {
        put(file, "OPDX", 4); put(file, count); put(file, entries.data(), entries.size()); fs::path out = argv[2], t = out; t += ".new";
        { std::ofstream f(t, std::ios::binary); f.write((char *)file.data(), file.size()); } fs::rename(t, out);
        printf("%u entries of %u shaders, %u bytes%s\n", count, (u32)all.size(), (u32)file.size(), good ? "" : ": SOME ARE BAD");
    }
    return !good;
}
