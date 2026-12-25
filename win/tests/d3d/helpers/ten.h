// Direct3D 10 and 10.1 for the judge: a device, and pictures of its textures.
#pragma once
#include "judge.h"
#pragma comment(lib, "d3d10_1.lib")

namespace judge {

inline ID3D10Device1 *ten() {
    ID3D10Device1 *device = nullptr;
    need("D3D10CreateDevice1", D3D10CreateDevice1(nullptr, D3D10_DRIVER_TYPE_WARP, nullptr, 0, D3D10_FEATURE_LEVEL_10_1, D3D10_1_SDK_VERSION, &device));
    return device;
}

// Of a texture in R8G8B8A8, its first mip.
inline void picture(const char *name, ID3D10Device *device, ID3D10Texture2D *texture, int steps = 1) {
    D3D10_TEXTURE2D_DESC desc;
    ID3D10Texture2D *copy = nullptr;
    D3D10_MAPPED_TEXTURE2D mapped;
    texture->GetDesc(&desc);
    desc.Usage = D3D10_USAGE_STAGING, desc.BindFlags = 0, desc.CPUAccessFlags = D3D10_CPU_ACCESS_READ, desc.MiscFlags = 0;
    need("CreateTexture2D", device->CreateTexture2D(&desc, nullptr, &copy));
    device->CopyResource(copy, texture);
    need("Map", copy->Map(0, D3D10_MAP_READ, 0, &mapped));
    picture(name, desc.Width, desc.Height, mapped.pData, mapped.RowPitch, steps);
    copy->Unmap(0);
    copy->Release();
}

} // namespace judge
