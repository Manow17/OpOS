// Direct3D 9 for the judge: a device, and pictures of its surfaces.
#pragma once
#include "judge.h"
#pragma comment(lib, "d3d9.lib")
#pragma comment(lib, "user32.lib")

namespace judge {

// The reference device with Microsoft's DLLs, the only one with ours.
inline D3DDEVTYPE nine_type() { return ours() ? D3DDEVTYPE_HAL : D3DDEVTYPE_REF; }

// A device on a window never shown, whose back buffer has this size.
inline IDirect3DDevice9 *nine(UINT width, UINT height) {
    IDirect3D9 *d3d = Direct3DCreate9(D3D_SDK_VERSION);
    need("Direct3DCreate9", d3d ? S_OK : D3DERR_NOTAVAILABLE);
    D3DPRESENT_PARAMETERS how = {};
    how.BackBufferWidth = width, how.BackBufferHeight = height, how.BackBufferFormat = D3DFMT_X8R8G8B8;
    how.SwapEffect = D3DSWAPEFFECT_DISCARD, how.Windowed = TRUE, how.hDeviceWindow = window(width, height);
    IDirect3DDevice9 *device = nullptr;
    need("CreateDevice", d3d->CreateDevice(D3DADAPTER_DEFAULT, nine_type(), how.hDeviceWindow, D3DCREATE_HARDWARE_VERTEXPROCESSING, &how, &device));
    d3d->Release();
    return device;
}

// Of a render target in A8R8G8B8 or X8R8G8B8 (whose alpha counts as 1).
inline void picture(const char *name, IDirect3DDevice9 *device, IDirect3DSurface9 *target, int steps = 1) {
    static UINT pixels[256 * 256];
    D3DSURFACE_DESC desc;
    IDirect3DSurface9 *copy = nullptr;
    D3DLOCKED_RECT locked;
    need("GetDesc", target->GetDesc(&desc));
    need("CreateOffscreenPlainSurface", device->CreateOffscreenPlainSurface(desc.Width, desc.Height, desc.Format, D3DPOOL_SYSTEMMEM, &copy, nullptr));
    need("GetRenderTargetData", device->GetRenderTargetData(target, copy));
    need("LockRect", copy->LockRect(&locked, nullptr, D3DLOCK_READONLY));
    if (desc.Width > 256 || desc.Height > 256) end(FAILED_CALL, "the picture %s is too large", name);
    for (UINT y = 0; y < desc.Height; y++)
        for (UINT x = 0; x < desc.Width; x++) {
            UINT c = ((const UINT *)((const char *)locked.pBits + (size_t)y * locked.Pitch))[x];
            if (desc.Format == D3DFMT_X8R8G8B8) c |= 0xff000000;
            pixels[y * desc.Width + x] = (c & 0xff00ff00) | (c >> 16 & 0xff) | (c & 0xff) << 16;
        }
    copy->UnlockRect();
    copy->Release();
    picture(name, desc.Width, desc.Height, pixels, (size_t)desc.Width * 4, steps);
}

} // namespace judge
