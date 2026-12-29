// Direct3D 11: several samples a pixel: edges, resolving, masks, coverage,
// alpha to coverage, a shader for every sample.
// waits: 114, 115
// shader: quad vs_5_0
// shader: fan vs_5_0
// shader: flat ps_5_0
// shader: samples ps_5_0
// shader: centred ps_5_0
// shader: masked ps_5_0
// shader: show ps_5_0
#include "drawing.h"

static Start start;

static void resolved(const char *name, Canvas &from) {
    static Canvas to;
    context->ResolveSubresource(to.texture, 0, from.texture, 0, DXGI_FORMAT_R8G8B8A8_UNORM);
    to.keep(name);
}

int main() {
    Canvas canvas(64, 64, DXGI_FORMAT_R8G8B8A8_UNORM, 4);
    ID3D11PixelShader *plain = pixel(flat), *each = pixel(samples);
    ID3D11VertexShader *round = vertex(fan);
    ID3D11ShaderResourceView *seen = shown(canvas.texture);
    const auto NONE = D3D11_CULL_NONE;
    context->RSSetState(raster(NONE)), context->PSSetShader(plain, nullptr, 0), context->VSSetShader(round, nullptr, 0);
    context->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
    canvas.begin(), context->Draw(24, 0), resolved("edges", canvas), reveal("edges_samples", seen, each, 128, 128);

    const Quad one = {0.8f, 0.7f, 0.03f, 0.01f, 0.5f, 0.5f, 1, 1, 1, 1, 1, 1};
    context->RSSetState(raster(NONE)), quads(plain);
    canvas.begin(), context->OMSetBlendState(nullptr, nullptr, 0x5), draw(one), resolved("mask", canvas), reveal("mask_samples", seen, each, 128, 128);
    canvas.begin(), quads(pixel(centred)), draw(one), resolved("per_sample", canvas), reveal("per_sample_samples", seen, each, 128, 128);
    canvas.begin(), quads(pixel(masked)), draw(one), resolved("coverage", canvas), reveal("coverage_samples", seen, each, 128, 128);

    // Alpha to coverage: which samples is Microsoft's own choice, how many not.
    canvas.begin(), quads(plain), context->OMSetBlendState(blend({FALSE, D3D11_BLEND_ONE, D3D11_BLEND_ZERO, D3D11_BLEND_OP_ADD, D3D11_BLEND_ONE, D3D11_BLEND_ZERO, D3D11_BLEND_OP_ADD, 15}, true), nullptr, ~0u);
    for (int i = 0; i < 8; i++) draw({0.125f, 0.9f, i * 0.25f - 0.875f, 0, 0.5f, 0.5f, 1, 1, 1, 1, 1, i % 5 / 4.0f});
    resolved("alpha_to_coverage", canvas);

    // Depth with samples, tested and seen.
    ID3D11Texture2D *deep = texture(64, 64, {DXGI_FORMAT_R32_TYPELESS, D3D11_BIND_DEPTH_STENCIL | D3D11_BIND_SHADER_RESOURCE, 1, 1, 4});
    const auto d = CD3D11_DEPTH_STENCIL_VIEW_DESC(D3D11_DSV_DIMENSION_TEXTURE2DMS, DXGI_FORMAT_D32_FLOAT);
    const auto s = CD3D11_SHADER_RESOURCE_VIEW_DESC(D3D11_SRV_DIMENSION_TEXTURE2DMS, DXGI_FORMAT_R32_FLOAT);
    ID3D11DepthStencilView *view = depth(deep, &d);
    context->ClearDepthStencilView(view, D3D11_CLEAR_DEPTH, 0.6f, 0);
    canvas.begin(view), quads(plain), context->OMSetBlendState(nullptr, nullptr, ~0u);
    draw({0.9f, 0.6f, 0.01f, 0.2f, 0.1f, 0.9f}), draw({0.7f, 0.8f, 0, 0.02f, 0.8f, 0.3f, 1, 1, 0.25f});
    resolved("depth", canvas), reveal("depth_samples", shown(deep, &s), each, 128, 128);

    // One sample drawn as if there were more, and more as if there was one.
    Canvas single;
    D3D11_RASTERIZER_DESC off = CD3D11_RASTERIZER_DESC(CD3D11_DEFAULT());
    off.CullMode = NONE, off.MultisampleEnable = TRUE;
    ID3D11RasterizerState *state = nullptr;
    need("CreateRasterizerState", device->CreateRasterizerState(&off, &state));
    single.begin(), quads(plain), context->RSSetState(state), context->OMSetBlendState(nullptr, nullptr, 1), draw(one), single.keep("one_sample");
    single.begin(), context->OMSetBlendState(nullptr, nullptr, 2), draw(one), single.keep("masked_away");

    // Copies of all samples; resolves that do nothing.
    Canvas again(64, 64, DXGI_FORMAT_R8G8B8A8_UNORM, 4);
    canvas.begin(), context->OMSetBlendState(nullptr, nullptr, ~0u), context->VSSetShader(round, nullptr, 0), context->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST), context->Draw(24, 0);
    context->CopyResource(again.texture, canvas.texture), resolved("copied", again);
    context->ResolveSubresource(single.texture, 0, canvas.texture, 0, DXGI_FORMAT_R8G8B8A8_UINT), context->CopyResource(single.texture, canvas.texture);
    single.keep("not_resolved");
    result("GetDeviceRemovedReason", device->GetDeviceRemovedReason());
}
