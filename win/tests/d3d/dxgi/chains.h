// For the programs that try swap chains: a device that clears, reads and
// binds back buffers, and short ways to say what a chain should be.
//
// With Microsoft's DLLs it is Direct3D 11's (or a queue of 12's) on WARP. Ours
// beside the program is a debugging build with a device of its own for this
// (win/d3d/dxgi/src/testing.rs); in OpOS it is Direct3D 11's again.
#pragma once
#include "../helpers/judge.h"
#include <initguid.h>
#include <iterator>
#pragma comment(lib, "dxgi.lib")
#pragma comment(lib, "d3d11.lib")
#pragma comment(lib, "d3d12.lib")
#pragma comment(lib, "user32.lib")

struct __declspec(uuid("6f704f53-0d13-4d5e-9c1a-5d4758490004")) ITestDevice : IUnknown {
    virtual HRESULT __stdcall Clear(IUnknown *buffer, const float *color) = 0;
    virtual HRESULT __stdcall Read(IUnknown *buffer, UINT *texel) = 0;
    virtual HRESULT __stdcall View(IUnknown *buffer, IUnknown **view) = 0;
    virtual void __stdcall Bind(IUnknown *buffer) = 0;
    virtual BOOL __stdcall IsBound() = 0;
};

inline ULONG refs(IUnknown *object) {
    object->AddRef();
    return object->Release();
}

template <class T> void drop(T *&object) {
    if (object) object->Release();
    object = nullptr;
}

// Direct3D 11's in the test device's clothes; `device` is what a chain takes.
class Device {
    ITestDevice *test = nullptr;
    ID3D11DeviceContext *context = nullptr;

    ID3D11RenderTargetView *target(IUnknown *buffer) {
        ID3D11Texture2D *texture = nullptr;
        ID3D11Device *eleven = nullptr;
        ID3D11RenderTargetView *made = nullptr;
        need("a texture", buffer->QueryInterface(&texture));
        need("a device", device->QueryInterface(&eleven));
        need("CreateRenderTargetView", eleven->CreateRenderTargetView(texture, nullptr, &made));
        drop(texture), drop(eleven);
        return made;
    }

  public:
    IUnknown *device = nullptr;

    // Whose: Direct3D 11's, 12's (whose buffers are only looked at), or 11's
    // and never the one for tests.
    enum Kind { ELEVEN, QUEUE, REAL };

    explicit Device(Kind kind = ELEVEN) {
        const bool queue = kind == QUEUE;
        typedef HRESULT(__stdcall * Make)(BOOL, void **);
        if (auto make = (Make)(judge::ours() && kind != REAL ? GetProcAddress(GetModuleHandleW(L"opd3d.dll"), "OposTestDevice") : nullptr)) {
            need("OposTestDevice", make(queue, (void **)&test));
            need("QueryInterface", test->QueryInterface(&device));
        } else if (queue) {
            IDXGIFactory4 *factory = nullptr;
            IDXGIAdapter *warp = nullptr;
            ID3D12Device *twelve = nullptr;
            ID3D12CommandQueue *made = nullptr;
            const D3D12_COMMAND_QUEUE_DESC desc = {};
            need("CreateDXGIFactory1", CreateDXGIFactory1(IID_PPV_ARGS(&factory)));
            need("EnumWarpAdapter", factory->EnumWarpAdapter(IID_PPV_ARGS(&warp)));
            need("D3D12CreateDevice", D3D12CreateDevice(warp, D3D_FEATURE_LEVEL_11_0, IID_PPV_ARGS(&twelve)));
            need("CreateCommandQueue", twelve->CreateCommandQueue(&desc, IID_PPV_ARGS(&made)));
            device = made;
            drop(twelve), drop(warp), drop(factory);
        } else {
            ID3D11Device *eleven = nullptr;
            const D3D_FEATURE_LEVEL levels[] = {D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0};
            need("D3D11CreateDevice", D3D11CreateDevice(nullptr, D3D_DRIVER_TYPE_WARP, nullptr, 0, levels, 2, D3D11_SDK_VERSION, &eleven, nullptr, &context));
            device = eleven;
        }
    }
    ~Device() {
        settle();
        drop(context), drop(test), drop(device);
    }
    Device(const Device &) = delete;

    // Direct3D 11 lets go of what was released only now.
    void settle() {
        if (test) test->Bind(nullptr);
        if (context) context->ClearState(), context->Flush();
    }

    // Every channel is `level` of 255.
    void clear(IUnknown *buffer, UINT level) {
        const float n = level / 255.0f, color[4] = {n, n, n, n};
        if (test) return need("Clear", test->Clear(buffer, color));
        ID3D11RenderTargetView *view = target(buffer);
        context->ClearRenderTargetView(view, color);
        drop(view);
    }

    // The first texel's first byte.
    UINT read(IUnknown *buffer) {
        UINT texel = 0;
        if (test) {
            need("Read", test->Read(buffer, &texel));
            return texel & 255;
        }
        ID3D11Texture2D *texture = nullptr, *copy = nullptr;
        ID3D11Device *eleven = nullptr;
        D3D11_TEXTURE2D_DESC desc;
        D3D11_MAPPED_SUBRESOURCE mapped;
        need("a texture", buffer->QueryInterface(&texture));
        need("a device", device->QueryInterface(&eleven));
        texture->GetDesc(&desc);
        desc.Usage = D3D11_USAGE_STAGING, desc.BindFlags = 0, desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ, desc.MiscFlags = 0;
        need("CreateTexture2D", eleven->CreateTexture2D(&desc, nullptr, &copy));
        context->CopyResource(copy, texture);
        need("Map", context->Map(copy, 0, D3D11_MAP_READ, 0, &mapped));
        texel = *(const UINT *)mapped.pData;
        context->Unmap(copy, 0);
        drop(copy), drop(texture), drop(eleven);
        return texel & 255;
    }

    // Something that shows the buffer.
    IUnknown *view(IUnknown *buffer) {
        IUnknown *made = nullptr;
        if (!test) return target(buffer);
        need("View", test->View(buffer, &made));
        return made;
    }

    void bind(IUnknown *buffer) {
        if (test) return test->Bind(buffer);
        ID3D11RenderTargetView *view = target(buffer);
        context->OMSetRenderTargets(1, &view, nullptr);
        drop(view);
    }

    bool bound() {
        if (test) return test->IsBound();
        ID3D11RenderTargetView *view = nullptr;
        context->OMGetRenderTargets(1, &view, nullptr);
        const bool is = view != nullptr;
        drop(view);
        return is;
    }
};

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

inline HRESULT make(Device &device, HWND window, const DXGI_SWAP_CHAIN_DESC1 &d, IDXGISwapChain4 **out) {
    IDXGISwapChain1 *chain = nullptr;
    HRESULT code = factory()->CreateSwapChainForHwnd(device.device, window, &d, nullptr, nullptr, &chain);
    *out = nullptr;
    if (chain) chain->QueryInterface(out), chain->Release();
    return code;
}

inline IDXGISwapChain4 *chain(Device &device, HWND window, const DXGI_SWAP_CHAIN_DESC1 &d) {
    IDXGISwapChain4 *made;
    need("CreateSwapChainForHwnd", make(device, window, d, &made));
    return made;
}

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
