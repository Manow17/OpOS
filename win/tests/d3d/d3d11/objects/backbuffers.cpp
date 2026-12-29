// Direct3D 11: views of a swap chain's buffer, which may be drawn to in other
// formats than its own. The window is never shown.
// waits: 113, 114, 115
#include "../../dxgi/chains.h"

static ID3D11Device *eleven;

static void views(ID3D11Texture2D *back) {
    ID3D11RenderTargetView *target = nullptr;
    ID3D11ShaderResourceView *seen = nullptr;
    result("a target", eleven->CreateRenderTargetView(back, nullptr, &target));
    if (target) {
        D3D11_RENDER_TARGET_VIEW_DESC r;
        target->GetDesc(&r);
        say("  of %u", r.Format);
    }
    result("a shader's view", eleven->CreateShaderResourceView(back, nullptr, &seen));
    drop(target), drop(seen);
    for (UINT f = 1; f < 116; f++) {
        const D3D11_RENDER_TARGET_VIEW_DESC r = {(DXGI_FORMAT)f, D3D11_RTV_DIMENSION_TEXTURE2D};
        D3D11_SHADER_RESOURCE_VIEW_DESC s = {(DXGI_FORMAT)f, D3D11_SRV_DIMENSION_TEXTURE2D};
        s.Texture2D.MipLevels = 1;
        const D3D11_UNORDERED_ACCESS_VIEW_DESC u = {(DXGI_FORMAT)f, D3D11_UAV_DIMENSION_TEXTURE2D};
        const bool a = eleven->CreateRenderTargetView(back, &r, nullptr) == S_FALSE, b = eleven->CreateShaderResourceView(back, &s, nullptr) == S_FALSE, c = eleven->CreateUnorderedAccessView(back, &u, nullptr) == S_FALSE;
        UINT is = 0;
        eleven->CheckFormatSupport((DXGI_FORMAT)f, &is);
        if (a || b || c) say("  as %u: target %d, shader %d, access %d, can be cast %d", f, a, b, c, !!(is & D3D11_FORMAT_SUPPORT_BACK_BUFFER_CAST));
    }
}

// Clears through a view of another format, and gives the first texel.
static UINT cleared(ID3D11Texture2D *back, DXGI_FORMAT as, const float (&color)[4]) {
    const D3D11_RENDER_TARGET_VIEW_DESC r = {as, D3D11_RTV_DIMENSION_TEXTURE2D};
    ID3D11RenderTargetView *target = nullptr;
    ID3D11DeviceContext *context = nullptr;
    ID3D11Texture2D *copy = nullptr;
    D3D11_TEXTURE2D_DESC d;
    back->GetDesc(&d);
    d.Usage = D3D11_USAGE_STAGING, d.BindFlags = 0, d.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
    need("CreateRenderTargetView", eleven->CreateRenderTargetView(back, &r, &target));
    need("CreateTexture2D", eleven->CreateTexture2D(&d, nullptr, &copy));
    eleven->GetImmediateContext(&context);
    context->ClearRenderTargetView(target, color);
    context->CopyResource(copy, back);
    D3D11_MAPPED_SUBRESOURCE at = {};
    need("Map", context->Map(copy, 0, D3D11_MAP_READ, 0, &at));
    const UINT texel = *(const UINT *)at.pData;
    context->Unmap(copy, 0);
    drop(copy), drop(context), drop(target);
    return texel;
}

int main() {
    HWND window = judge::window(40, 20);
    Device device(Device::REAL);
    need("a device", device.device->QueryInterface(&eleven));
    for (UINT format : {28, 29, 87, 91, 10, 24, 89}) {
        for (auto kind : {DXGI_SWAP_EFFECT_DISCARD, DXGI_SWAP_EFFECT_FLIP_DISCARD}) {
            if (kind == DXGI_SWAP_EFFECT_FLIP_DISCARD && (format == 29 || format == 91 || format == 89)) continue; // no flips of these
            auto d = desc(kind, 2, 0, (DXGI_FORMAT)format);
            d.BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT | DXGI_USAGE_SHADER_INPUT;
            if (format == 28 || format == 10 || format == 24) d.BufferUsage |= DXGI_USAGE_UNORDERED_ACCESS;
            auto S = chain(device, window, d);
            ID3D11Texture2D *back = nullptr;
            need("GetBuffer", S->GetBuffer(0, IID_PPV_ARGS(&back)));
            D3D11_TEXTURE2D_DESC t;
            back->GetDesc(&t);
            say("-- %u, %s: format %u bind %x misc %x usage %u access %x", format, name(kind), t.Format, t.BindFlags, t.MiscFlags, t.Usage, t.CPUAccessFlags);
            views(back);
            if (format == 28 || format == 87) say("half a red as sRGB: %08x", cleared(back, format == 28 ? DXGI_FORMAT_R8G8B8A8_UNORM_SRGB : DXGI_FORMAT_B8G8R8A8_UNORM_SRGB, {0.5f, 0, 0, 1}));
            if (format == 28) say("whole numbers: %08x", cleared(back, DXGI_FORMAT_R8G8B8A8_UINT, {1, 2, 3, 4}));
            drop(back), device.settle(), drop(S), device.settle();
        }
    }
    drop(eleven);
}
