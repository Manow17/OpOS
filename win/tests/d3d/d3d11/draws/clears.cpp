// Direct3D 11: clears of every kind of view, of rectangles, of mips and
// layers, and mips that are made.
// waits: 114, 115
// shader: quad vs_5_0
// shader: show ps_5_0
#include "drawing.h"

static Start start;

static ID3D11ShaderResourceView *part(ID3D11Texture2D *of, UINT mip, UINT layer) {
    D3D11_TEXTURE2D_DESC desc;
    of->GetDesc(&desc);
    const auto d = CD3D11_SHADER_RESOURCE_VIEW_DESC(D3D11_SRV_DIMENSION_TEXTURE2DARRAY, desc.Format, mip, 1, layer, 1);
    return shown(of, &d);
}

int main() {
    Canvas canvas;
    // Colours that do not fit the format.
    const struct { const char *name; DXGI_FORMAT format; UINT texel; } kinds[] = {{"rgba8", DXGI_FORMAT_R8G8B8A8_UNORM, 4}, {"srgb", DXGI_FORMAT_R8G8B8A8_UNORM_SRGB, 4}, {"bgra8", DXGI_FORMAT_B8G8R8A8_UNORM, 4}, {"rgba8s", DXGI_FORMAT_R8G8B8A8_SNORM, 4}, {"rgba8u", DXGI_FORMAT_R8G8B8A8_UINT, 4}, {"rgba8i", DXGI_FORMAT_R8G8B8A8_SINT, 4}, {"rgb10a2", DXGI_FORMAT_R10G10B10A2_UNORM, 4}, {"rgb10a2u", DXGI_FORMAT_R10G10B10A2_UINT, 4},
        {"r11g11b10", DXGI_FORMAT_R11G11B10_FLOAT, 4}, {"rgba16f", DXGI_FORMAT_R16G16B16A16_FLOAT, 8}, {"rgba16", DXGI_FORMAT_R16G16B16A16_UNORM, 8}, {"rgba16i", DXGI_FORMAT_R16G16B16A16_SINT, 8}, {"rgba32f", DXGI_FORMAT_R32G32B32A32_FLOAT, 16}, {"rgba32u", DXGI_FORMAT_R32G32B32A32_UINT, 16}, {"rgba32i", DXGI_FORMAT_R32G32B32A32_SINT, 16}, {"r8", DXGI_FORMAT_R8_UNORM, 1}, {"a8", DXGI_FORMAT_A8_UNORM, 1}, {"r16", DXGI_FORMAT_R16_UNORM, 2}, {"r16f", DXGI_FORMAT_R16_FLOAT, 2}, {"r32f", DXGI_FORMAT_R32_FLOAT, 4}, {"b5g6r5", DXGI_FORMAT_B5G6R5_UNORM, 2}};
    const float colours[][4] = {{0.25f, 0.5f, 0.75f, 1}, {-3, 2.5f, 300, 70000}, {0.1f, 0.3f, 0.6f, 0.9f}, {1.5f, -1.5f, 5e9f, -5e9f}};
    for (auto &kind : kinds) {
        ID3D11Texture2D *t = texture(8, 8, {kind.format, D3D11_BIND_RENDER_TARGET});
        ID3D11RenderTargetView *view = target(t);
        for (auto &c : colours) context->ClearRenderTargetView(view, c), bytes(kind.name, t, kind.texel);
    }

    // Storage: as whole numbers and as real ones.
    const struct { const char *name; DXGI_FORMAT format; UINT texel; bool real; } stores[] = {{"u rgba8", DXGI_FORMAT_R8G8B8A8_UNORM, 4, true}, {"u rgba8u", DXGI_FORMAT_R8G8B8A8_UINT, 4}, {"u r32u", DXGI_FORMAT_R32_UINT, 4}, {"u r32f", DXGI_FORMAT_R32_FLOAT, 4, true}, {"u rgba16f", DXGI_FORMAT_R16G16B16A16_FLOAT, 8, true}, {"u rgba32i", DXGI_FORMAT_R32G32B32A32_SINT, 16}, {"u r11g11b10", DXGI_FORMAT_R11G11B10_FLOAT, 4, true}, {"u rgb10a2", DXGI_FORMAT_R10G10B10A2_UNORM, 4, true}, {"u r16s", DXGI_FORMAT_R16_SNORM, 2, true}};
    const UINT numbers[][4] = {{1, 2, 3, 4}, {0x12345678, 0x9abcdef0, 0xffffffff, 0x80000001}};
    for (auto &kind : stores) {
        ID3D11Texture2D *t = texture(8, 8, {kind.format, D3D11_BIND_UNORDERED_ACCESS});
        ID3D11UnorderedAccessView *view = storage(t);
        for (auto &n : numbers) context->ClearUnorderedAccessViewUint(view, n), bytes(kind.name, t, kind.texel);
        if (kind.real) for (auto &c : colours) context->ClearUnorderedAccessViewFloat(view, c), bytes(kind.name, t, kind.texel);
    }
    ID3D11Buffer *b = buffer(256, D3D11_BIND_UNORDERED_ACCESS, nullptr, D3D11_USAGE_DEFAULT, D3D11_RESOURCE_MISC_BUFFER_ALLOW_RAW_VIEWS), *s = buffer(256, D3D11_BIND_UNORDERED_ACCESS, nullptr, D3D11_USAGE_DEFAULT, D3D11_RESOURCE_MISC_BUFFER_STRUCTURED, 8);
    const auto typed = CD3D11_UNORDERED_ACCESS_VIEW_DESC(b, DXGI_FORMAT_R16G16_UINT, 4, 20), raw = CD3D11_UNORDERED_ACCESS_VIEW_DESC(b, DXGI_FORMAT_R32_TYPELESS, 8, 30, D3D11_BUFFER_UAV_FLAG_RAW), real = CD3D11_UNORDERED_ACCESS_VIEW_DESC(b, DXGI_FORMAT_R8G8B8A8_UNORM, 40, 10), items = CD3D11_UNORDERED_ACCESS_VIEW_DESC(s, DXGI_FORMAT_UNKNOWN, 3, 12);
    context->ClearUnorderedAccessViewUint(storage(b, &raw), numbers[1]), context->ClearUnorderedAccessViewUint(storage(b, &typed), numbers[1]), context->ClearUnorderedAccessViewFloat(storage(b, &real), colours[0]);
    words("cleared words", b, 64);
    context->ClearUnorderedAccessViewUint(storage(s, &items), numbers[0]);
    words("cleared items", s, 64);

    // Rectangles of targets, of one mip and layer, of depth.
    ID3D11DeviceContext1 *one = also<ID3D11DeviceContext1>(context);
    const D3D11_RECT rects[] = {{5, 5, 30, 20}, {20, 15, 60, 70}, {-10, 40, 10, 50}, {30, 2, 30, 9}, {50, 8, 45, 12}};
    canvas.begin(), one->ClearView(canvas.view, colours[0], rects, 5), canvas.keep("rectangles");
    canvas.begin(), one->ClearView(canvas.view, colours[2], nullptr, 0), canvas.keep("no_rectangle");
    ID3D11Texture2D *deep = texture(64, 64, {DXGI_FORMAT_R16_TYPELESS, D3D11_BIND_DEPTH_STENCIL | D3D11_BIND_SHADER_RESOURCE});
    const auto d = CD3D11_DEPTH_STENCIL_VIEW_DESC(D3D11_DSV_DIMENSION_TEXTURE2D, DXGI_FORMAT_D16_UNORM);
    const auto r = CD3D11_SHADER_RESOURCE_VIEW_DESC(D3D11_SRV_DIMENSION_TEXTURE2D, DXGI_FORMAT_R16_UNORM);
    ID3D11DepthStencilView *view = depth(deep, &d);
    context->ClearDepthStencilView(view, D3D11_CLEAR_DEPTH, 0.75f, 0), one->ClearView(view, colours[0], rects, 2);
    ID3D11PixelShader *seen = pixel(show);
    reveal("depth_rectangles", shown(deep, &r), seen);
    ID3D11Texture2D *stored = texture(64, 64, {DXGI_FORMAT_R8G8B8A8_UNORM, D3D11_BIND_UNORDERED_ACCESS | D3D11_BIND_SHADER_RESOURCE});
    ID3D11UnorderedAccessView *access = storage(stored);
    context->ClearUnorderedAccessViewFloat(access, colours[2]), one->ClearView(access, colours[0], rects, 2);
    reveal("storage_rectangles", shown(stored), seen);

    // Mips and layers by views, and mips that are made from the first.
    ID3D11Texture2D *many = texture(64, 48, {DXGI_FORMAT_R8G8B8A8_UNORM, D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE, 7, 3, 1, D3D11_USAGE_DEFAULT, D3D11_RESOURCE_MISC_GENERATE_MIPS});
    for (UINT mip = 0; mip < 7; mip++) {
        const auto t = CD3D11_RENDER_TARGET_VIEW_DESC(D3D11_RTV_DIMENSION_TEXTURE2DARRAY, DXGI_FORMAT_R8G8B8A8_UNORM, mip, mip % 2, 2);
        clear(target(many, &t), mip / 7.0f, 0.5f, 1 - mip / 7.0f);
    }
    bytes("mips and layers", many, 4);
    static UINT first[64 * 48];
    for (UINT i = 0; i < 64 * 48; i++) first[i] = 0xff000000u | (i % 64 / 8 + i / 512) % 2 * 0xc08040u | i % 64;
    for (UINT i = 0; i < 2; i++) context->UpdateSubresource(many, i * 7, nullptr, first + i * 128, 256, 0);
    // Of all mips and from the first layer on: WARP counts others wrongly.
    const auto layers = CD3D11_SHADER_RESOURCE_VIEW_DESC(D3D11_SRV_DIMENSION_TEXTURE2DARRAY, DXGI_FORMAT_R8G8B8A8_UNORM, 0, 7, 0, 2);
    context->GenerateMips(shown(many, &layers));
    for (UINT mip = 1; mip < 7; mip++) {
        char name[16];
        sprintf_s(name, "made%u", mip);
        reveal(name, part(many, mip, 1), seen, 64 >> mip, max(48u >> mip, 1u));
    }
    reveal("other_layer", part(many, 1, 2), seen, 32, 24);
    result("GetDeviceRemovedReason", device->GetDeviceRemovedReason());
}
