// Direct3D 11: a device, a triangle over a cleared target, and its picture.
// waits: 114, 115
// shader: corners vs_5_0
// shader: colours ps_5_0
#include "../helpers/eleven.h"
#include <shaders.h>

int main() {
    ID3D11DeviceContext *context = nullptr;
    ID3D11Device *device = judge::eleven(&context);
    say("feature level %x", device->GetFeatureLevel());
    ID3D11VertexShader *corners_shader = nullptr;
    ID3D11PixelShader *colours_shader = nullptr;
    need("CreateVertexShader", device->CreateVertexShader(corners, sizeof corners, nullptr, &corners_shader));
    need("CreatePixelShader", device->CreatePixelShader(colours, sizeof colours, nullptr, &colours_shader));

    const D3D11_TEXTURE2D_DESC desc = {64, 48, 1, 1, DXGI_FORMAT_R8G8B8A8_UNORM, {1, 0}, D3D11_USAGE_DEFAULT, D3D11_BIND_RENDER_TARGET};
    ID3D11Texture2D *target = nullptr;
    ID3D11RenderTargetView *view = nullptr;
    need("CreateTexture2D", device->CreateTexture2D(&desc, nullptr, &target));
    need("CreateRenderTargetView", device->CreateRenderTargetView(target, nullptr, &view));
    const float blue[] = {0, 0.25f, 1, 0.5f};
    const D3D11_VIEWPORT all = {0, 0, 64, 48, 0, 1};
    context->ClearRenderTargetView(view, blue);
    context->OMSetRenderTargets(1, &view, nullptr);
    context->RSSetViewports(1, &all);
    context->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
    context->VSSetShader(corners_shader, nullptr, 0);
    context->PSSetShader(colours_shader, nullptr, 0);
    context->Draw(3, 0);
    judge::picture("triangle", context, target);
    result("GetDeviceRemovedReason", device->GetDeviceRemovedReason());
}
