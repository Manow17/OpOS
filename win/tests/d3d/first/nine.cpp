// Direct3D 9: a device, a target cleared twice, and its picture.
// waits: 116
#include "../helpers/nine.h"

int main() {
    IDirect3DDevice9 *device = judge::nine(64, 64);
    IDirect3DSurface9 *target = nullptr;
    need("CreateRenderTarget", device->CreateRenderTarget(64, 48, D3DFMT_A8R8G8B8, D3DMULTISAMPLE_NONE, 0, FALSE, &target, nullptr));
    result("SetRenderTarget", device->SetRenderTarget(0, target));
    result("Clear", device->Clear(0, nullptr, D3DCLEAR_TARGET, D3DCOLOR_ARGB(128, 255, 64, 0), 1, 0));
    const D3DRECT part = {8, 8, 40, 24};
    result("Clear", device->Clear(1, &part, D3DCLEAR_TARGET, D3DCOLOR_ARGB(255, 0, 128, 255), 1, 0));
    judge::picture("cleared", device, target);
    result("SetRenderTarget", device->SetRenderTarget(1, nullptr));
    target->Release();
}
