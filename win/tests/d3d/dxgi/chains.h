// For the programs that try swap chains: a Direct3D 11 device that clears,
// reads and binds back buffers, a queue of Direct3D 12's, and short ways to
// say what a chain should be.
#pragma once
#include "../helpers/judge.h"
#include <initguid.h>
#include <iterator>
#pragma comment(lib, "dxgi.lib")
#pragma comment(lib, "d3d11.lib")
#pragma comment(lib, "d3d12.lib")
#pragma comment(lib, "user32.lib")

inline ULONG refs(IUnknown *object) {
    object->AddRef();
    return object->Release();
}

template <class T> void drop(T *&object) {
    if (object) object->Release();
    object = nullptr;
}

// Direct3D 11's on WARP; `device` is what a chain takes.
class Device {
    ID3D11Device *eleven = nullptr;
    ID3D11DeviceContext *context = nullptr;

  public:
    IUnknown *device = nullptr;

    // (d3d11/objects/backbuffers.cpp says it is a real one, as all are.)
    enum Kind { REAL };

    explicit Device(Kind = REAL) {
        const D3D_FEATURE_LEVEL levels[] = {D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0};
        need("D3D11CreateDevice", D3D11CreateDevice(nullptr, D3D_DRIVER_TYPE_WARP, nullptr, 0, levels, 2, D3D11_SDK_VERSION, &eleven, nullptr, &context));
        device = eleven;
    }
    ~Device() {
        settle();
        drop(context), drop(eleven);
    }
    Device(const Device &) = delete;

    // Direct3D 11 lets go of what was released only now.
    void settle() { context->ClearState(), context->Flush(); }

    // Something that shows the buffer, and can be drawn into.
    ID3D11RenderTargetView *view(ID3D11Texture2D *buffer) {
        ID3D11RenderTargetView *made = nullptr;
        need("CreateRenderTargetView", eleven->CreateRenderTargetView(buffer, nullptr, &made));
        return made;
    }

    // Every channel is `level` of 255.
    void clear(ID3D11Texture2D *buffer, UINT level) {
        const float n = level / 255.0f, color[4] = {n, n, n, n};
        ID3D11RenderTargetView *target = view(buffer);
        context->ClearRenderTargetView(target, color);
        drop(target);
    }

    // The first texel's first byte.
    UINT read(ID3D11Texture2D *buffer) {
        ID3D11Texture2D *copy = nullptr;
        D3D11_TEXTURE2D_DESC desc;
        D3D11_MAPPED_SUBRESOURCE mapped;
        buffer->GetDesc(&desc);
        desc.Usage = D3D11_USAGE_STAGING, desc.BindFlags = 0, desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ, desc.MiscFlags = 0;
        need("CreateTexture2D", eleven->CreateTexture2D(&desc, nullptr, &copy));
        context->CopyResource(copy, buffer);
        need("Map", context->Map(copy, 0, D3D11_MAP_READ, 0, &mapped));
        const UINT texel = *(const UINT *)mapped.pData;
        context->Unmap(copy, 0);
        drop(copy);
        return texel & 255;
    }

    void bind(ID3D11Texture2D *buffer) {
        ID3D11RenderTargetView *target = view(buffer);
        context->OMSetRenderTargets(1, &target, nullptr);
        drop(target);
    }

    bool bound() {
        ID3D11RenderTargetView *target = nullptr;
        context->OMGetRenderTargets(1, &target, nullptr);
        const bool is = target != nullptr;
        drop(target);
        return is;
    }
};

// A queue of Direct3D 12's on WARP, whose buffers are only looked at. Ours
// beside the program are a debugging build with a queue of its own for this
// (win/d3d/dxgi/src/testing.rs); in OpOS it is Direct3D 12's again.
inline IUnknown *make_queue() {
    IUnknown *made = nullptr;
    typedef HRESULT(__stdcall * Make)(IUnknown **);
    if (auto make = (Make)(judge::ours() ? GetProcAddress(GetModuleHandleW(L"opd3d.dll"), "OposTestQueue") : nullptr)) {
        need("OposTestQueue", make(&made));
        return made;
    }
    IDXGIFactory4 *factory = nullptr;
    IDXGIAdapter *warp = nullptr;
    ID3D12Device *twelve = nullptr;
    const D3D12_COMMAND_QUEUE_DESC desc = {};
    need("CreateDXGIFactory1", CreateDXGIFactory1(IID_PPV_ARGS(&factory)));
    need("EnumWarpAdapter", factory->EnumWarpAdapter(IID_PPV_ARGS(&warp)));
    need("D3D12CreateDevice", D3D12CreateDevice(warp, D3D_FEATURE_LEVEL_11_0, IID_PPV_ARGS(&twelve)));
    need("CreateCommandQueue", twelve->CreateCommandQueue(&desc, IID_PPV_ARGS(&made)));
    drop(twelve), drop(warp), drop(factory);
    return made;
}

const DXGI_SWAP_EFFECT KINDS[] = {DXGI_SWAP_EFFECT_DISCARD, DXGI_SWAP_EFFECT_SEQUENTIAL, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_SWAP_EFFECT_FLIP_DISCARD};

inline const char *name(DXGI_SWAP_EFFECT kind) {
    return kind == DXGI_SWAP_EFFECT_DISCARD ? "discard" : kind == DXGI_SWAP_EFFECT_SEQUENTIAL ? "sequential" : kind == DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL ? "flip sequential" : kind == DXGI_SWAP_EFFECT_FLIP_DISCARD ? "flip discard" : "no kind";
}
inline bool flips(DXGI_SWAP_EFFECT kind) { return kind >= DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL; }

// 32x16, R8G8B8A8, to draw into.
inline DXGI_SWAP_CHAIN_DESC1 desc(DXGI_SWAP_EFFECT kind, UINT buffers, UINT flags = 0, DXGI_FORMAT format = DXGI_FORMAT_R8G8B8A8_UNORM) {
    DXGI_SWAP_CHAIN_DESC1 d = {};
    d.Width = 32, d.Height = 16, d.Format = format, d.SampleDesc.Count = 1;
    d.BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT, d.BufferCount = buffers, d.SwapEffect = kind, d.Flags = flags;
    return d;
}

inline IDXGIFactory7 *factory() {
    static IDXGIFactory7 *made = nullptr;
    if (!made) need("CreateDXGIFactory2", CreateDXGIFactory2(0, IID_PPV_ARGS(&made)));
    return made;
}

inline HRESULT make(IUnknown *device, HWND window, const DXGI_SWAP_CHAIN_DESC1 &d, IDXGISwapChain4 **out) {
    IDXGISwapChain1 *chain = nullptr;
    HRESULT code = factory()->CreateSwapChainForHwnd(device, window, &d, nullptr, nullptr, &chain);
    *out = nullptr;
    if (chain) chain->QueryInterface(out), chain->Release();
    return code;
}

inline HRESULT make(Device &device, HWND window, const DXGI_SWAP_CHAIN_DESC1 &d, IDXGISwapChain4 **out) { return make(device.device, window, d, out); }

inline IDXGISwapChain4 *chain(IUnknown *device, HWND window, const DXGI_SWAP_CHAIN_DESC1 &d) {
    IDXGISwapChain4 *made;
    need("CreateSwapChainForHwnd", make(device, window, d, &made));
    return made;
}
inline IDXGISwapChain4 *chain(Device &device, HWND window, const DXGI_SWAP_CHAIN_DESC1 &d) { return chain(device.device, window, d); }

inline ID3D11Texture2D *buffer(IDXGISwapChain *chain, UINT at = 0) {
    ID3D11Texture2D *texture = nullptr;
    need("GetBuffer", chain->GetBuffer(at, IID_PPV_ARGS(&texture)));
    return texture;
}

inline UINT count(IDXGISwapChain *chain) {
    UINT n = 0;
    chain->GetLastPresentCount(&n);
    return n;
}

inline void say_size(IDXGISwapChain4 *chain) {
    DXGI_SWAP_CHAIN_DESC1 d = {};
    UINT width = 0, height = 0;
    chain->GetDesc1(&d);
    if (flips(d.SwapEffect)) chain->GetSourceSize(&width, &height);
    say("  %ux%u format %u buffers %u flags %x, source %ux%u, counted %u", d.Width, d.Height, d.Format, d.BufferCount, d.Flags, width, height, count(chain));
}
