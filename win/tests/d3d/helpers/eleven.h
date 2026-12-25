// Direct3D 11 for the judge: a device, and pictures of its textures.
#pragma once
#include "judge.h"
#pragma comment(lib, "d3d11.lib")

namespace judge {

// WARP with Microsoft's DLLs, the software adapter with ours.
inline ID3D11Device *eleven(ID3D11DeviceContext **context, UINT flags = 0) {
    const D3D_FEATURE_LEVEL levels[] = {D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0};
    ID3D11Device *device = nullptr;
    need("D3D11CreateDevice", D3D11CreateDevice(nullptr, D3D_DRIVER_TYPE_WARP, nullptr, flags, levels, 2, D3D11_SDK_VERSION, &device, nullptr, context));
    return device;
}

// Of a texture in R8G8B8A8, its first mip.
inline void picture(const char *name, ID3D11DeviceContext *context, ID3D11Texture2D *texture, int steps = 1) {
    D3D11_TEXTURE2D_DESC desc;
    ID3D11Device *device = nullptr;
    ID3D11Texture2D *copy = nullptr;
    D3D11_MAPPED_SUBRESOURCE mapped;
    texture->GetDesc(&desc);
    texture->GetDevice(&device);
    desc.Usage = D3D11_USAGE_STAGING, desc.BindFlags = 0, desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ, desc.MiscFlags = 0;
    need("CreateTexture2D", device->CreateTexture2D(&desc, nullptr, &copy));
    context->CopyResource(copy, texture);
    need("Map", context->Map(copy, 0, D3D11_MAP_READ, 0, &mapped));
    picture(name, desc.Width, desc.Height, mapped.pData, mapped.RowPitch, steps);
    context->Unmap(copy, 0);
    copy->Release(), device->Release();
}

} // namespace judge
