// Direct3D 11: drawing into swap chains of every kind: what a frame shows, what
// stays bound after Present, and what the next frame finds.
// The window is never shown.
// waits: 113, 114, 115
// shader: quad vs_5_0
// shader: flat ps_5_0
#include "drawing.h"
#include "window.h"

static Start start;

static void frames(const char *name, DXGI_SWAP_EFFECT kind, UINT count, UINT samples) {
    IDXGISwapChain1 *chain = hidden(kind, count, samples);
    ID3D11Texture2D *back = nullptr, *one = texture(64, 64);
    need("GetBuffer", chain->GetBuffer(0, IID_PPV_ARGS(&back)));
    ID3D11RenderTargetView *view = target(back), *still = nullptr;
    const bool flips = kind >= DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL;
    quads(pixel(flat)), context->RSSetState(raster(D3D11_CULL_NONE)), viewport(64, 64);
    for (int i = 0; i < 5; i++) {
        context->OMSetRenderTargets(1, &view, nullptr);
        // What a sequential chain of one picture showed is drawn over.
        if (i == 0 || flips || kind == DXGI_SWAP_EFFECT_DISCARD) clear(view, 0, 0, i / 5.0f);
        draw({0.3f, 0.6f, i * 0.3f - 0.6f, 0});
        char picture[48];
        sprintf_s(picture, "%s%d", name, i);
        if (samples > 1) context->ResolveSubresource(one, 0, back, 0, DXGI_FORMAT_R8G8B8A8_UNORM);
        judge::picture(picture, context, samples > 1 ? one : back);
        context->OMSetRenderTargets(1, &view, nullptr);
        result("Present", chain->Present(0, 0));
        context->OMGetRenderTargets(1, &still, nullptr), say("%s: still bound %d", picture, still == view);
        if (still) still->Release();
    }
    // Everything of the chain's has to go before it may change.
    if (samples == 1) {
        context->OMSetRenderTargets(1, &view, nullptr);
        result("held", chain->ResizeBuffers(0, 32, 32, DXGI_FORMAT_UNKNOWN, 0));
        view->Release(), back->Release(), context->ClearState(), context->Flush();
        result("free", chain->ResizeBuffers(0, 32, 32, DXGI_FORMAT_UNKNOWN, 0));
    }
}

int main() {
    frames("discard", DXGI_SWAP_EFFECT_DISCARD, 1, 1);
    frames("many", DXGI_SWAP_EFFECT_DISCARD, 1, 4);
    frames("sequential", DXGI_SWAP_EFFECT_SEQUENTIAL, 1, 1);
    frames("flip_sequential", DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, 3, 1);
    frames("flip_discard", DXGI_SWAP_EFFECT_FLIP_DISCARD, 2, 1);
    result("GetDeviceRemovedReason", device->GetDeviceRemovedReason());
}
