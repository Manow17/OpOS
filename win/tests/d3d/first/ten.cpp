// Direct3D 10.1: a device, a target cleared, a part copied, and its picture.
// waits: 120
#include "../helpers/ten.h"

int main() {
    ID3D10Device1 *device = judge::ten();
    say("feature level %x", device->GetFeatureLevel());
    D3D10_TEXTURE2D_DESC desc = {64, 48, 1, 1, DXGI_FORMAT_R8G8B8A8_UNORM, {1, 0}, D3D10_USAGE_DEFAULT, D3D10_BIND_RENDER_TARGET};
    ID3D10Texture2D *textures[2] = {};
    ID3D10RenderTargetView *views[2] = {};
    for (int i = 0; i < 2; i++) {
        need("CreateTexture2D", device->CreateTexture2D(&desc, nullptr, &textures[i]));
        need("CreateRenderTargetView", device->CreateRenderTargetView(textures[i], nullptr, &views[i]));
        const float colour[] = {i ? 0.0f : 1.0f, 0.25f, i * 1.0f, 0.5f};
        device->ClearRenderTargetView(views[i], colour);
    }
    const D3D10_BOX part = {0, 0, 0, 32, 16, 1};
    device->CopySubresourceRegion(textures[0], 0, 8, 8, 0, textures[1], 0, &part);
    judge::picture("cleared", device, textures[0]);
    result("GetDeviceRemovedReason", device->GetDeviceRemovedReason());
}
