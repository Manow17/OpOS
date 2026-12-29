// What the programs that look at the output of draws share: quads anywhere.
#pragma once
#include "scene.h"
#include <shaders.h>

inline ID3D11Buffer *object;

// Where a quad is, how deep it is on its left and right, and its colour.
struct Quad {
    float width = 1, height = 1, x = 0, y = 0;
    float left = 0.5f, right = 0.5f, w0 = 1, w1 = 1;
    float r = 1, g = 1, b = 1, a = 1;
};

inline void draw(const Quad &one) {
    context->UpdateSubresource(object, 0, nullptr, &one, 0, 0);
    context->Draw(4, 0);
}

inline void quads(ID3D11PixelShader *with) {
    if (!object) object = buffer(sizeof(Quad), D3D11_BIND_CONSTANT_BUFFER);
    context->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
    context->VSSetShader(vertex(quad), nullptr, 0), context->PSSetShader(with, nullptr, 0);
    context->VSSetConstantBuffers(0, 1, &object), context->PSSetConstantBuffers(0, 1, &object);
}

// Another texture's first mip through a shader, as a picture.
inline void reveal(const char *name, ID3D11ShaderResourceView *view, ID3D11PixelShader *with, UINT width = 64, UINT height = 64, float scale = 1, int steps = 1) {
    static ID3D11RasterizerState *all = raster(D3D11_CULL_NONE);
    Canvas canvas(width, height);
    canvas.begin();
    quads(with);
    ID3D11ShaderResourceView *none = nullptr;
    context->OMSetBlendState(nullptr, nullptr, ~0u), context->RSSetState(all);
    context->PSSetShaderResources(0, 1, &view);
    draw({1, 1, 0, 0, scale, scale});
    context->PSSetShaderResources(0, 1, &none);
    canvas.keep(name, steps);
}

inline ID3D11BlendState *blend(D3D11_RENDER_TARGET_BLEND_DESC one, bool covers = false) {
    D3D11_BLEND_DESC desc = {covers, FALSE, {one}};
    ID3D11BlendState *made = nullptr;
    need("CreateBlendState", device->CreateBlendState(&desc, &made));
    return made;
}

inline ID3D11DepthStencilState *depth_state(D3D11_COMPARISON_FUNC compare, bool writes = true, D3D11_DEPTH_STENCILOP_DESC front = {D3D11_STENCIL_OP_KEEP, D3D11_STENCIL_OP_KEEP, D3D11_STENCIL_OP_KEEP, D3D11_COMPARISON_ALWAYS}, bool stencil = false, BYTE read = 255, BYTE write = 255) {
    const D3D11_DEPTH_STENCIL_DESC desc = {TRUE, writes ? D3D11_DEPTH_WRITE_MASK_ALL : D3D11_DEPTH_WRITE_MASK_ZERO, compare, stencil, read, write, front, front};
    ID3D11DepthStencilState *made = nullptr;
    need("CreateDepthStencilState", device->CreateDepthStencilState(&desc, &made));
    return made;
}
