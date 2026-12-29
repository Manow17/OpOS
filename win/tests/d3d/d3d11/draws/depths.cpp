// Direct3D 11: depth and stencil: comparing, writing, clearing, bias, and
// views that only read.
// waits: 114, 115
// shader: quad vs_5_0
// shader: flat ps_5_0
// shader: deep ps_5_0
// shader: holes ps_5_0
// shader: show ps_5_0
// shader: count ps_5_0
#include "drawing.h"

static Start start;

const Quad SLOPE = {0.9f, 0.6f, 0, 0.2f, 0.1f, 0.9f, 1, 1, 1, 0.5f, 0.25f}, OTHER = {0.7f, 0.8f, 0, 0, 0.8f, 0.3f, 1, 1, 0.25f, 1, 0.5f}, LEVEL = {0.5f, 0.9f, 0.2f, 0, 0.5f, 0.5f, 1, 1, 0.25f, 0.5f, 1};

int main() {
    Canvas canvas;
    ID3D11PixelShader *plain = pixel(flat), *seen = pixel(show), *seen_whole = pixel(count);
    ID3D11RasterizerState *all = raster(D3D11_CULL_NONE);
    context->RSSetState(all);
    const DXGI_FORMAT kinds[][4] = {{DXGI_FORMAT_D32_FLOAT, DXGI_FORMAT_R32_TYPELESS, DXGI_FORMAT_R32_FLOAT},
                                    {DXGI_FORMAT_D16_UNORM, DXGI_FORMAT_R16_TYPELESS, DXGI_FORMAT_R16_UNORM},
                                    {DXGI_FORMAT_D24_UNORM_S8_UINT, DXGI_FORMAT_R24G8_TYPELESS, DXGI_FORMAT_R24_UNORM_X8_TYPELESS, DXGI_FORMAT_X24_TYPELESS_G8_UINT},
                                    {DXGI_FORMAT_D32_FLOAT_S8X24_UINT, DXGI_FORMAT_R32G8X24_TYPELESS, DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS, DXGI_FORMAT_X32_TYPELESS_G8X24_UINT}};
    ID3D11DepthStencilView *views[4], *reading = nullptr;
    ID3D11ShaderResourceView *depth_seen[4], *stencil_seen[4] = {};
    for (int i = 0; i < 4; i++) {
        ID3D11Texture2D *deep = texture(64, 64, {kinds[i][1], D3D11_BIND_DEPTH_STENCIL | D3D11_BIND_SHADER_RESOURCE});
        const auto d = CD3D11_DEPTH_STENCIL_VIEW_DESC(D3D11_DSV_DIMENSION_TEXTURE2D, kinds[i][0]), r = CD3D11_DEPTH_STENCIL_VIEW_DESC(D3D11_DSV_DIMENSION_TEXTURE2D, kinds[i][0], 0, 0, 0, D3D11_DSV_READ_ONLY_DEPTH | D3D11_DSV_READ_ONLY_STENCIL);
        const auto s = CD3D11_SHADER_RESOURCE_VIEW_DESC(D3D11_SRV_DIMENSION_TEXTURE2D, kinds[i][2]), t = CD3D11_SHADER_RESOURCE_VIEW_DESC(D3D11_SRV_DIMENSION_TEXTURE2D, kinds[i][3]);
        views[i] = depth(deep, &d), depth_seen[i] = shown(deep, &s);
        if (kinds[i][3]) stencil_seen[i] = shown(deep, &t);
        if (i == 2) reading = depth(deep, &r);
        context->ClearDepthStencilView(views[i], D3D11_CLEAR_DEPTH | D3D11_CLEAR_STENCIL, 0.75f, 0x35);
        canvas.begin(views[i]), quads(plain);
        context->OMSetDepthStencilState(nullptr, 0);
        draw(SLOPE), draw(OTHER), draw(LEVEL);
        char name[16];
        sprintf_s(name, "format%d", i), canvas.keep(name);
        sprintf_s(name, "depth%d", i), reveal(name, depth_seen[i], seen);
        if (stencil_seen[i]) sprintf_s(name, "stencil%d", i), reveal(name, stencil_seen[i], seen_whole);
    }

    for (UINT compare = 1; compare <= 8; compare++) {
        context->ClearDepthStencilView(views[0], D3D11_CLEAR_DEPTH, 0.5f, 0);
        canvas.begin(views[0]), quads(plain), context->OMSetDepthStencilState(depth_state((D3D11_COMPARISON_FUNC)compare), 0);
        draw(SLOPE), draw(LEVEL), draw(OTHER);
        char name[16];
        sprintf_s(name, "compare%u", compare), canvas.keep(name);
    }

    // Stencil: every operation in a quad of its own, over 0, 1, 254 and 255.
    context->ClearDepthStencilView(views[2], D3D11_CLEAR_DEPTH | D3D11_CLEAR_STENCIL, 0.5f, 0);
    canvas.begin(views[2]), quads(plain);
    const BYTE first[] = {0, 1, 254, 255};
    ID3D11DepthStencilState *set = depth_state(D3D11_COMPARISON_ALWAYS, false, {D3D11_STENCIL_OP_REPLACE, D3D11_STENCIL_OP_REPLACE, D3D11_STENCIL_OP_REPLACE, D3D11_COMPARISON_ALWAYS}, true);
    for (int i = 0; i < 4; i++) context->OMSetDepthStencilState(set, first[i]), draw({0.25f, 1, i * 0.5f - 0.75f, 0});
    for (int op = 1; op <= 8; op++) {
        const auto o = (D3D11_STENCIL_OP)op;
        context->OMSetDepthStencilState(depth_state(D3D11_COMPARISON_LESS, false, {D3D11_STENCIL_OP_KEEP, D3D11_STENCIL_OP_INVERT, o, D3D11_COMPARISON_ALWAYS}, true, 255, op == 8 ? 0x3f : 255), 0x5a);
        draw({1, 0.125f, 0, op * 0.25f - 1.125f, 0.3f, 0.6f});
    }
    canvas.keep("operations"), reveal("operations_stencil", stencil_seen[2], seen_whole);
    // Tests with masks: only where the low two bits are 2.
    canvas.begin(views[2]), quads(plain);
    context->OMSetDepthStencilState(depth_state(D3D11_COMPARISON_ALWAYS, true, {D3D11_STENCIL_OP_ZERO, D3D11_STENCIL_OP_KEEP, D3D11_STENCIL_OP_INCR, D3D11_COMPARISON_EQUAL}, true, 3), 0xfe);
    draw(SLOPE), canvas.keep("masked"), reveal("masked_stencil", stencil_seen[2], seen_whole);
    // Only one half is cleared.
    context->ClearDepthStencilView(views[2], D3D11_CLEAR_STENCIL, 0, 0x81);
    reveal("cleared_depth", depth_seen[2], seen), reveal("cleared_stencil", stencil_seen[2], seen_whole);

    // Depth that is read while it is tested.
    canvas.begin(reading), quads(seen);
    context->PSSetShaderResources(0, 1, depth_seen + 2), context->OMSetDepthStencilState(depth_state(D3D11_COMPARISON_LESS), 0);
    draw({0.9f, 0.9f, 0, 0, 0.8f, 0.2f}), canvas.keep("read_only");
    ID3D11ShaderResourceView *none = nullptr;
    context->PSSetShaderResources(0, 1, &none);

    // Shaders that say how deep a pixel is, or that it is not there.
    ID3D11PixelShader *others[] = {pixel(deep), pixel(holes)};
    for (int i = 0; i < 2; i++) {
        context->ClearDepthStencilView(views[0], D3D11_CLEAR_DEPTH, 1, 0);
        canvas.begin(views[0]), quads(others[i]), context->OMSetDepthStencilState(nullptr, 0);
        draw(SLOPE), context->PSSetShader(plain, nullptr, 0), draw(OTHER);
        canvas.keep(i ? "holes" : "shader_depth"), reveal(i ? "holes_depth" : "shader_depth_depth", depth_seen[0], seen);
    }

    // Bias: constant, by slope, clamped.
    const struct { const char *name; INT bias; float clamp, slope; } biases[] = {{"bias", 2000000, 0, 0}, {"slope", 0, 0, 4}, {"clamped", 4000000, 0.05f, 8}, {"negative", -3000000, -0.1f, -2}};
    for (auto &one : biases) {
        D3D11_RASTERIZER_DESC desc = CD3D11_RASTERIZER_DESC(CD3D11_DEFAULT());
        desc.CullMode = D3D11_CULL_NONE, desc.DepthBias = one.bias, desc.DepthBiasClamp = one.clamp, desc.SlopeScaledDepthBias = one.slope;
        ID3D11RasterizerState *biased = nullptr;
        need("CreateRasterizerState", device->CreateRasterizerState(&desc, &biased));
        context->ClearDepthStencilView(views[3], D3D11_CLEAR_DEPTH, 1, 0);
        canvas.begin(views[3]), quads(plain), context->OMSetDepthStencilState(nullptr, 0);
        draw(SLOPE), draw(LEVEL), context->RSSetState(biased), draw(OTHER), draw(LEVEL);
        reveal(one.name, depth_seen[3], seen);
    }
    result("GetDeviceRemovedReason", device->GetDeviceRemovedReason());
}
