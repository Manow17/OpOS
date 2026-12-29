// Direct3D 11: which pixels a draw covers: topologies, sides, wires, viewports
// and scissors, what is in front of the near plane, and indirect draws.
// waits: 114, 115
// shader: quad vs_5_0
// shader: fan vs_5_0
// shader: flat ps_5_0
// shader: sided ps_5_0
#include "drawing.h"

static Start start;

int main() {
    Canvas canvas;
    ID3D11PixelShader *plain = pixel(flat), *front = pixel(sided);
    ID3D11VertexShader *round = vertex(fan);
    const auto NONE = D3D11_CULL_NONE;
    context->PSSetShader(front, nullptr, 0), context->VSSetShader(round, nullptr, 0);
    const struct { const char *name; D3D11_PRIMITIVE_TOPOLOGY how; } topologies[] = {{"points", D3D11_PRIMITIVE_TOPOLOGY_POINTLIST}, {"lines", D3D11_PRIMITIVE_TOPOLOGY_LINELIST}, {"line_strip", D3D11_PRIMITIVE_TOPOLOGY_LINESTRIP}, {"triangles", D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST}, {"triangle_strip", D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP}};
    context->RSSetState(raster(NONE));
    for (auto &one : topologies) context->IASetPrimitiveTopology(one.how), canvas.begin(), context->Draw(23, 0), canvas.keep(one.name);

    context->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
    for (int i = 0; i < 6; i++) {
        D3D11_RASTERIZER_DESC desc = CD3D11_RASTERIZER_DESC(CD3D11_DEFAULT());
        desc.CullMode = (D3D11_CULL_MODE)(1 + i % 3), desc.FrontCounterClockwise = i / 3;
        ID3D11RasterizerState *state = nullptr;
        need("CreateRasterizerState", device->CreateRasterizerState(&desc, &state));
        char name[16];
        sprintf_s(name, "cull%d", i);
        context->RSSetState(state), canvas.begin(), context->Draw(24, 0), canvas.keep(name);
    }
    context->RSSetState(nullptr), canvas.begin(), context->Draw(24, 0), canvas.keep("default");
    context->RSSetState(raster(NONE, false, D3D11_FILL_WIREFRAME)), canvas.begin(), context->Draw(24, 0), canvas.keep("wires");

    // Scissors, viewports, and both.
    const D3D11_RECT box = {10, 20, 50, 45}, empty = {10, 10, 10, 30}, outside = {-5, -5, 20, 300};
    context->RSSetState(raster(NONE, true));
    canvas.begin(), context->RSSetScissorRects(1, &box), context->Draw(24, 0), canvas.keep("scissor");
    canvas.begin(), context->RSSetScissorRects(1, &empty), context->Draw(24, 0), canvas.keep("empty_scissor");
    canvas.begin(), context->RSSetScissorRects(1, &outside), context->Draw(24, 0), canvas.keep("outside_scissor");
    canvas.begin(), context->RSSetScissorRects(0, nullptr), context->Draw(24, 0), canvas.keep("no_scissor");
    context->RSSetState(raster(NONE));
    canvas.begin(), viewport(30.5f, 20.25f, 5.25f, 30.5f), context->Draw(24, 0), viewport(80, 80, 24, -20), context->Draw(6, 0), canvas.keep("viewports");
    canvas.begin(), context->RSSetViewports(0, nullptr), context->Draw(24, 0), canvas.keep("no_viewport");
    const D3D11_VIEWPORT flat_port = {0, 0, 0, 0, 0, 1};
    canvas.begin(), context->RSSetViewports(1, &flat_port), context->Draw(24, 0), canvas.keep("empty_viewport");

    // Perspective, and depth outside 0 to 1, clipped and not.
    quads(plain);
    canvas.begin(), draw({0.8f, 0.8f, 0, 0, 0.1f, 0.9f, 1, 4}), canvas.keep("perspective");
    canvas.begin(), draw({0.9f, 0.4f, 0, 0.5f, -0.5f, 1.5f}), context->RSSetState(raster(NONE, false, D3D11_FILL_SOLID, false)), draw({0.9f, 0.4f, 0, -0.5f, -0.5f, 1.5f}), canvas.keep("clip");
    canvas.begin(), draw({0.9f, 0.9f, 0, 0, 0.5f, 0.5f, -1, 2}), canvas.keep("behind_the_eye");
    canvas.begin(), draw({40, 30, 5, 5}), canvas.keep("huge");
    canvas.begin(), draw({0.0078125f, 0.9f, 0.0078125f, 0}), draw({0.9f, 0.001f, 0, 0}), draw({0.9f, 0.01f, 0, 0.5f}), canvas.keep("thin");

    // Arguments from a buffer, some of which name nothing.
    const UINT numbers[] = {9, 9, 6, 2, 3, 0, 12, 1, 6, 0, 0, 0, 3, 1};
    const USHORT order[] = {0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 18, 19, 20};
    ID3D11Buffer *args = buffer(numbers, 0, D3D11_USAGE_DEFAULT, D3D11_RESOURCE_MISC_DRAWINDIRECT_ARGS);
    context->VSSetShader(round, nullptr, 0), context->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
    context->IASetIndexBuffer(buffer(order, D3D11_BIND_INDEX_BUFFER), DXGI_FORMAT_R16_UINT, 0);
    canvas.begin(), context->DrawInstancedIndirect(args, 8), canvas.keep("indirect");
    canvas.begin(), context->DrawIndexedInstancedIndirect(args, 24), canvas.keep("indexed_indirect");
    canvas.begin(), context->DrawInstancedIndirect(args, 48), context->DrawInstancedIndirect(args, 6), context->DrawInstancedIndirect(nullptr, 0), canvas.keep("bad_indirect");
    canvas.begin(), context->Draw(0, 0), context->DrawInstanced(3, 0, 0, 0), context->DrawIndexed(0, 0, 0), canvas.keep("none");
    result("GetDeviceRemovedReason", device->GetDeviceRemovedReason());
}
