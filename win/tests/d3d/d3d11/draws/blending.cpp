// Direct3D 11: what becomes of a pixel shader's colours: blending, masks,
// logic, several targets, and targets of other formats.
// waits: 114, 115
// shader: quad vs_5_0
// shader: flat ps_5_0
// shader: eight ps_5_0
// shader: two ps_5_0
// shader: whole ps_5_0
// shader: show ps_5_0
// shader: count ps_5_0
#include "drawing.h"

static Start start;

typedef D3D11_RENDER_TARGET_BLEND_DESC Blend;
const float factor[] = {0.25f, 0.5f, 0.75f, 0.5f};

// Three overlapping quads.
static void three() {
    draw({0.6f, 0.6f, -0.3f, 0.3f, 0.5f, 0.5f, 1, 1, 1, 0.5f, 0.75f, 0.75f});
    draw({0.6f, 0.5f, 0.3f, 0, 0.5f, 0.5f, 1, 1, 0.5f, 1, 0.5f, 0.5f});
    draw({0.5f, 0.6f, 0, -0.3f, 0.5f, 0.5f, 1, 1, 0.75f, 0.75f, 1, 0.25f});
}

int main() {
    Canvas canvas;
    context->RSSetState(raster(D3D11_CULL_NONE));
    ID3D11PixelShader *plain = pixel(flat);
    quads(plain);
    const D3D11_BLEND ONE = D3D11_BLEND_ONE, ZERO = D3D11_BLEND_ZERO, A = D3D11_BLEND_SRC_ALPHA, NA = D3D11_BLEND_INV_SRC_ALPHA;
    const D3D11_BLEND_OP ADD = D3D11_BLEND_OP_ADD;
    const struct { const char *name; Blend how; } all[] = {
        {"alpha", {TRUE, A, NA, ADD, ONE, NA, ADD, 15}},
        {"add", {TRUE, ONE, ONE, ADD, ONE, ONE, ADD, 15}},
        {"subtract", {TRUE, ONE, ONE, D3D11_BLEND_OP_SUBTRACT, ONE, ZERO, D3D11_BLEND_OP_SUBTRACT, 15}},
        {"reverse", {TRUE, ONE, ONE, D3D11_BLEND_OP_REV_SUBTRACT, ONE, ONE, D3D11_BLEND_OP_REV_SUBTRACT, 15}},
        {"least", {TRUE, ZERO, ZERO, D3D11_BLEND_OP_MIN, ZERO, ZERO, D3D11_BLEND_OP_MAX, 15}},
        {"most", {TRUE, ZERO, ZERO, D3D11_BLEND_OP_MAX, ZERO, ZERO, D3D11_BLEND_OP_MIN, 15}},
        {"multiply", {TRUE, D3D11_BLEND_DEST_COLOR, ZERO, ADD, D3D11_BLEND_DEST_ALPHA, ZERO, ADD, 15}},
        {"screen", {TRUE, D3D11_BLEND_INV_DEST_COLOR, ONE, ADD, D3D11_BLEND_INV_DEST_ALPHA, ONE, ADD, 15}},
        {"factor", {TRUE, D3D11_BLEND_BLEND_FACTOR, D3D11_BLEND_INV_BLEND_FACTOR, ADD, D3D11_BLEND_BLEND_FACTOR, ONE, ADD, 15}},
        {"saturated", {TRUE, D3D11_BLEND_SRC_ALPHA_SAT, D3D11_BLEND_SRC_COLOR, ADD, ONE, D3D11_BLEND_SRC_ALPHA, ADD, 15}},
        {"inverse", {TRUE, D3D11_BLEND_INV_SRC_COLOR, D3D11_BLEND_DEST_ALPHA, ADD, D3D11_BLEND_INV_DEST_ALPHA, D3D11_BLEND_DEST_ALPHA, ADD, 15}},
        {"red_alpha", {FALSE, ONE, ZERO, ADD, ONE, ZERO, ADD, 9}},
        {"nothing", {TRUE, A, NA, ADD, ONE, NA, ADD, 0}}};
    for (auto &one : all) {
        canvas.begin();
        context->OMSetBlendState(blend(one.how), factor, ~0u);
        three();
        canvas.keep(one.name);
    }
    // No factor is all ones.
    canvas.begin(), context->OMSetBlendState(blend(all[8].how), nullptr, ~0u), three(), canvas.keep("no_factor");
    context->PSSetShader(pixel(two), nullptr, 0);
    canvas.begin(), context->OMSetBlendState(blend({TRUE, D3D11_BLEND_SRC1_COLOR, D3D11_BLEND_INV_SRC1_COLOR, ADD, D3D11_BLEND_SRC1_ALPHA, D3D11_BLEND_INV_SRC1_ALPHA, ADD, 15}), nullptr, ~0u), three(), canvas.keep("two_sources", 2); // three roundings on top of each other
    context->PSSetShader(plain, nullptr, 0);

    ID3D11Device1 *device1 = also<ID3D11Device1>(device);
    ID3D11PixelShader *counted = pixel(count), *shown_as = pixel(show), *numbers = pixel(whole);
    for (UINT op = 0; op < 16; op++) {
        D3D11_BLEND_DESC1 desc = {FALSE, FALSE, {{FALSE, TRUE, ONE, ZERO, ADD, ONE, ZERO, ADD, (D3D11_LOGIC_OP)op, 15}}};
        ID3D11BlendState1 *logic = nullptr;
        need("CreateBlendState1", device1->CreateBlendState1(&desc, &logic));
        static ID3D11Texture2D *words = texture(64, 64, {DXGI_FORMAT_R8G8B8A8_UINT});
        static ID3D11RenderTargetView *view = target(words);
        if (op % 5) continue;
        clear(view, 17, 85, 204, 240);
        context->OMSetRenderTargets(1, &view, nullptr);
        quads(numbers), context->OMSetBlendState(logic, nullptr, ~0u);
        three();
        char name[16];
        sprintf_s(name, "logic%u", op);
        reveal(name, shown(words), counted);
    }

    // Eight targets, each with its own mask and blending.
    const DXGI_FORMAT formats[] = {DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R10G10B10A2_UNORM, DXGI_FORMAT_R11G11B10_FLOAT, DXGI_FORMAT_R32G32B32A32_FLOAT, DXGI_FORMAT_R16G16_SNORM};
    ID3D11Texture2D *textures[8];
    ID3D11RenderTargetView *views[8];
    D3D11_BLEND_DESC desc = {FALSE, TRUE};
    for (UINT i = 0; i < 8; i++) {
        textures[i] = texture(64, 64, {formats[i]}), views[i] = target(textures[i]);
        desc.RenderTarget[i] = {i % 2 == 1, A, NA, ADD, ONE, NA, ADD, (UINT8)(i == 6 ? 7 : 15)};
        clear(views[i], 0.25f, 0.5f, 0.125f, 0.5f);
    }
    ID3D11BlendState *each = nullptr;
    need("CreateBlendState", device->CreateBlendState(&desc, &each));
    views[4] = nullptr; // a hole
    context->OMSetRenderTargets(8, views, nullptr);
    quads(pixel(eight)), context->OMSetBlendState(each, nullptr, ~0u);
    viewport(64, 64);
    draw({0.75f, 0.5f, 0.1f, 0.2f}), draw({0.4f, 0.75f, -0.3f, -0.1f});
    for (UINT i = 0; i < 8; i++) {
        char name[16];
        sprintf_s(name, "target%u", i);
        reveal(name, shown(textures[i]), shown_as);
    }

    // One target that is seen in two ways.
    ID3D11Texture2D *open = texture(64, 64, {DXGI_FORMAT_R8G8B8A8_TYPELESS});
    const auto srgb = CD3D11_RENDER_TARGET_VIEW_DESC(D3D11_RTV_DIMENSION_TEXTURE2D, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB);
    const auto linear = CD3D11_SHADER_RESOURCE_VIEW_DESC(D3D11_SRV_DIMENSION_TEXTURE2D, DXGI_FORMAT_R8G8B8A8_UNORM);
    ID3D11RenderTargetView *bent = target(open, &srgb);
    clear(bent, 0.25f, 0.5f, 0.75f, 0.5f);
    context->OMSetRenderTargets(1, &bent, nullptr), quads(plain), context->OMSetBlendState(blend(all[0].how), nullptr, ~0u);
    three();
    reveal("srgb", shown(open, &linear), shown_as);
    // No target, and no pixel shader.
    context->OMSetRenderTargets(0, nullptr, nullptr), quads(plain), three();
    canvas.begin(), quads(nullptr), three(), canvas.keep("no_pixel_shader");
    result("GetDeviceRemovedReason", device->GetDeviceRemovedReason());
}
