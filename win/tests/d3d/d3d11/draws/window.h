// A swap chain on a window that is never shown.
#pragma once
#include "scene.h"
#include <dxgi1_2.h>
#pragma comment(lib, "user32.lib")

inline IDXGISwapChain1 *hidden(DXGI_SWAP_EFFECT kind, UINT buffers, UINT samples = 1) {
    IDXGIDevice *dxgi = also<IDXGIDevice>(device);
    IDXGIAdapter *adapter = nullptr;
    IDXGIFactory2 *factory = nullptr;
    IDXGISwapChain1 *chain = nullptr;
    need("GetAdapter", dxgi->GetAdapter(&adapter));
    need("GetParent", adapter->GetParent(IID_PPV_ARGS(&factory)));
    HWND window = CreateWindowW(L"STATIC", L"", WS_POPUP, 0, 0, 64, 64, nullptr, nullptr, nullptr, nullptr);
    DXGI_SWAP_CHAIN_DESC1 d = {};
    d.Width = d.Height = 64, d.Format = DXGI_FORMAT_R8G8B8A8_UNORM, d.SampleDesc.Count = samples;
    d.BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT, d.BufferCount = buffers, d.SwapEffect = kind;
    need("CreateSwapChainForHwnd", factory->CreateSwapChainForHwnd(device, window, &d, nullptr, nullptr, &chain));
    factory->Release(), adapter->Release();
    return chain;
}
