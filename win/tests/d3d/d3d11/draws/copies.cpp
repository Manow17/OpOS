// Direct3D 11: copies: regions of buffers and textures, updates, every kind of
// texture, and calls that Windows ignores.
// waits: 114, 115
#include "scene.h"

static Start start;

static UINT size_of(DXGI_FORMAT f) {
    switch (f) {
    case DXGI_FORMAT_BC1_UNORM: case DXGI_FORMAT_R16G16B16A16_FLOAT: case DXGI_FORMAT_R32G32_UINT: return 8;
    case DXGI_FORMAT_BC3_UNORM: case DXGI_FORMAT_BC7_UNORM: case DXGI_FORMAT_R32G32B32A32_UINT: return 16;
    case DXGI_FORMAT_R8_UNORM: return 1;
    case DXGI_FORMAT_R16_TYPELESS: return 2;
    default: return 4;
    }
}

static UINT block_of(DXGI_FORMAT f) { return f == DXGI_FORMAT_BC1_UNORM || f == DXGI_FORMAT_BC3_UNORM || f == DXGI_FORMAT_BC7_UNORM ? 4 : 1; }

// A texture with noise in every subresource.
static ID3D11Texture2D *noisy(UINT width, UINT height, DXGI_FORMAT format, UINT mips, UINT layers, UINT seed, UINT bind = D3D11_BIND_SHADER_RESOURCE) {
    static UINT noise[65536];
    Random random = {seed};
    for (UINT &n : noise) n = random.next(1u << 31) * 2 + random.next(2);
    D3D11_SUBRESOURCE_DATA data[64];
    for (UINT i = 0; i < mips * layers; i++) data[i] = {noise + i * 97, (max(width >> i % mips, 1u) + block_of(format) - 1) / block_of(format) * size_of(format)};
    return texture(width, height, {format, bind, mips, layers}, data);
}

static void show(const char *name, ID3D11Texture2D *of) {
    D3D11_TEXTURE2D_DESC desc;
    of->GetDesc(&desc);
    bytes(name, of, size_of(desc.Format), block_of(desc.Format));
}

static void buffers() {
    UINT data[64], other[64];
    for (UINT i = 0; i < 64; i++) data[i] = 0x100 + i, other[i] = ~i;
    ID3D11Buffer *a = buffer(data, D3D11_BIND_VERTEX_BUFFER), *b = buffer(other, D3D11_BIND_VERTEX_BUFFER);
    const auto box = [](UINT from, UINT to, UINT bottom = 1, UINT back = 1) { return D3D11_BOX{from, 0, 0, to, bottom, back}; };
    D3D11_BOX some = box(8, 24);
    context->CopySubresourceRegion(b, 0, 40, 0, 0, a, 0, &some);
    words("region", b, 64);
    some = box(16, 80), context->CopySubresourceRegion(a, 0, 32, 0, 0, a, 0, &some);
    words("overlap up", a, 64);
    some = box(64, 128), context->CopySubresourceRegion(a, 0, 48, 0, 0, a, 0, &some);
    words("overlap down", a, 64);
    // Odd bytes, and nothing. (What is too far or the wrong way round makes
    // Windows give up the device.)
    some = box(3, 10), context->CopySubresourceRegion(b, 0, 101, 0, 0, a, 0, &some);
    some = box(20, 20), context->CopySubresourceRegion(b, 0, 8, 0, 0, a, 0, &some);
    some = box(0, 4, 0), context->CopySubresourceRegion(b, 0, 8, 0, 0, a, 0, &some);
    context->CopySubresourceRegion(b, 1, 0, 0, 0, a, 0, nullptr);
    words("odd", b, 64);
    some = box(12, 28), context->UpdateSubresource(b, 0, &some, data, 0, 0);
    some = box(33, 35), context->UpdateSubresource(b, 0, &some, data, 0, 0);
    words("update", b, 64);
    context->UpdateSubresource(b, 0, nullptr, data, 0, 0);
    words("update all", b, 64);
    // Resources of two sizes and of two kinds.
    ID3D11Buffer *shorter = buffer(128, D3D11_BIND_VERTEX_BUFFER, other);
    context->CopyResource(shorter, a), context->CopyResource(a, shorter);
    words("two sizes", shorter, 32), words("two sizes", a, 64);
    ID3D11Buffer *constants = buffer(64, D3D11_BIND_CONSTANT_BUFFER, data);
    some = box(16, 32), context->UpdateSubresource(constants, 0, &some, other, 0, 0);
    words("part of constants", constants, 16);
    also<ID3D11DeviceContext1>(context)->UpdateSubresource1(constants, 0, &some, other + 20, 0, 0, D3D11_COPY_DISCARD);
    some = box(16, 32), also<ID3D11DeviceContext1>(context)->CopySubresourceRegion1(constants, 0, 32, 0, 0, a, 0, &some, D3D11_COPY_NO_OVERWRITE);
    words("part of constants, later", constants, 16);
}

static void textures() {
    ID3D11Texture2D *a = noisy(32, 24, DXGI_FORMAT_R8G8B8A8_UNORM, 6, 3, 1), *b = noisy(32, 24, DXGI_FORMAT_R8G8B8A8_UNORM, 6, 3, 2);
    D3D11_BOX box = {3, 5, 0, 20, 17, 1};
    context->CopySubresourceRegion(b, 6, 7, 2, 0, a, 0, &box);
    context->CopySubresourceRegion(b, 1, 0, 0, 0, a, 13, nullptr);
    context->CopySubresourceRegion(b, 2, 1, 1, 0, a, 4, nullptr);
    show("regions", b);
    // No such subresource, of itself to itself.
    context->CopySubresourceRegion(b, 18, 0, 0, 0, a, 0, nullptr);
    box = {0, 0, 0, 8, 8, 1}, context->CopySubresourceRegion(b, 0, 16, 8, 0, b, 0, &box), context->CopySubresourceRegion(b, 0, 0, 0, 0, b, 1, &box);
    show("odd regions", b);
    static UINT data[4096];
    for (UINT i = 0; i < 4096; i++) data[i] = i * 0x01020408;
    box = {5, 6, 0, 13, 20, 1}, context->UpdateSubresource(b, 0, &box, data, 40, 0);
    context->UpdateSubresource(b, 7, nullptr, data + 100, 64, 0);
    box = {5, 6, 0, 5, 20, 1}, context->UpdateSubresource(b, 12, &box, data, 200, 0);
    show("updates", b);
    context->CopyResource(b, a);
    show("all", b);

    // Compressed ones by blocks, down to mips smaller than a block.
    for (DXGI_FORMAT f : {DXGI_FORMAT_BC1_UNORM, DXGI_FORMAT_BC3_UNORM, DXGI_FORMAT_BC7_UNORM}) {
        ID3D11Texture2D *c = noisy(32, 16, f, 6, 1, 3), *d = noisy(32, 16, f, 6, 1, 4);
        box = {4, 8, 0, 20, 16, 1}, context->CopySubresourceRegion(d, 0, 12, 0, 0, c, 0, &box);
        box = {3, 8, 0, 20, 16, 1}, context->CopySubresourceRegion(d, 0, 12, 0, 0, c, 0, &box);
        context->CopySubresourceRegion(d, 4, 0, 0, 0, c, 4, nullptr);
        box = {8, 4, 0, 16, 12, 1}, context->UpdateSubresource(d, 0, &box, data, 48, 0);
        context->UpdateSubresource(d, 5, nullptr, data + 9, 16, 0);
        show("blocks", d);
        // Blocks are whole numbers of their size, and back.
        const DXGI_FORMAT same = size_of(f) == 8 ? DXGI_FORMAT_R32G32_UINT : DXGI_FORMAT_R32G32B32A32_UINT;
        ID3D11Texture2D *e = noisy(8, 4, same, 1, 1, 5);
        context->CopySubresourceRegion(e, 0, 0, 0, 0, c, 0, nullptr);
        show("as numbers", e);
        box = {1, 1, 0, 3, 3, 1}, context->CopySubresourceRegion(d, 0, 16, 4, 0, e, 0, &box);
        show("back", d);
    }
    // One family or not.
    ID3D11Texture2D *family = noisy(32, 24, DXGI_FORMAT_R8G8B8A8_UINT, 1, 1, 6), *stranger = noisy(32, 24, DXGI_FORMAT_R32_UINT, 1, 1, 7), *open = noisy(32, 24, DXGI_FORMAT_R8G8B8A8_TYPELESS, 1, 1, 8);
    context->CopySubresourceRegion(family, 0, 0, 0, 0, a, 0, nullptr), context->CopySubresourceRegion(stranger, 0, 0, 0, 0, a, 0, nullptr);
    context->CopyResource(open, family);
    show("family", family), show("stranger", stranger), show("open", open);
    ID3D11Texture2D *odd = noisy(17, 5, DXGI_FORMAT_R8_UNORM, 5, 2, 9), *odd2 = noisy(17, 5, DXGI_FORMAT_R8_UNORM, 5, 2, 10);
    box = {3, 1, 0, 16, 4, 1}, context->CopySubresourceRegion(odd2, 5, 1, 2, 0, odd, 0, &box);
    show("bytes", odd2);
}

static void lines_and_volumes() {
    static UINT noise[8192], other[8192];
    Random random = {11};
    for (UINT i = 0; i < 8192; i++) noise[i] = random.next(1u << 31), other[i] = random.next(1u << 31);
    const D3D11_TEXTURE3D_DESC volume = {16, 8, 6, 3, DXGI_FORMAT_R8G8B8A8_UNORM, D3D11_USAGE_DEFAULT, D3D11_BIND_SHADER_RESOURCE};
    const D3D11_TEXTURE1D_DESC line = {40, 2, 2, DXGI_FORMAT_R8G8B8A8_UNORM, D3D11_USAGE_DEFAULT, D3D11_BIND_SHADER_RESOURCE};
    D3D11_SUBRESOURCE_DATA first[4], second[4];
    for (UINT i = 0; i < 4; i++) first[i] = {noise + i * 1000, 64u >> i, 512u >> 2 * i}, second[i] = {other + i * 1000, 64u >> i, 512u >> 2 * i};
    ID3D11Texture3D *a = nullptr, *b = nullptr, *read = nullptr;
    ID3D11Texture1D *c = nullptr, *d = nullptr, *read1 = nullptr;
    need("CreateTexture3D", device->CreateTexture3D(&volume, first, &a)), need("CreateTexture3D", device->CreateTexture3D(&volume, second, &b));
    need("CreateTexture1D", device->CreateTexture1D(&line, first, &c)), need("CreateTexture1D", device->CreateTexture1D(&line, second, &d));
    D3D11_BOX box = {2, 1, 1, 13, 7, 4};
    context->CopySubresourceRegion(b, 0, 3, 0, 2, a, 0, &box);
    box = {0, 0, 0, 16, 8, 2}, context->CopySubresourceRegion(b, 0, 0, 0, 4, a, 0, &box);
    box = {1, 1, 1, 5, 3, 3}, context->UpdateSubresource(b, 1, &box, noise + 5000, 40, 200);
    // A slice into a layer, and back.
    ID3D11Texture2D *flat = noisy(16, 8, DXGI_FORMAT_R8G8B8A8_UNORM, 1, 2, 12);
    box = {0, 0, 2, 16, 8, 3}, context->CopySubresourceRegion(flat, 1, 0, 0, 0, a, 0, &box);
    show("slice", flat);
    context->CopySubresourceRegion(b, 0, 0, 0, 5, flat, 0, nullptr);
    // A line into a picture's rows, and back.
    box = {4, 0, 0, 12, 1, 1}, context->CopySubresourceRegion(flat, 0, 2, 3, 0, c, 2, &box);
    show("line in a picture", flat);
    box = {1, 5, 0, 15, 6, 1}, context->CopySubresourceRegion(d, 0, 20, 0, 0, flat, 1, &box);
    D3D11_TEXTURE3D_DESC staging = volume;
    staging.Usage = D3D11_USAGE_STAGING, staging.BindFlags = 0, staging.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
    need("CreateTexture3D", device->CreateTexture3D(&staging, nullptr, &read));
    context->CopyResource(read, b);
    for (UINT mip = 0; mip < 3; mip++) {
        D3D11_MAPPED_SUBRESOURCE m;
        need("Map", context->Map(read, mip, D3D11_MAP_READ, 0, &m));
        UINT hash = 2166136261u;
        for (UINT z = 0; z < max(6u >> mip, 1u); z++)
            for (UINT y = 0; y < 8u >> mip; y++)
                for (UINT x = 0; x < 64u >> mip; x++) hash = (hash ^ ((BYTE *)m.pData)[z * m.DepthPitch + y * m.RowPitch + x]) * 16777619u;
        say("volume %u: %08x", mip, hash);
        context->Unmap(read, mip);
    }
    box = {5, 0, 0, 22, 1, 1}, context->CopySubresourceRegion(d, 2, 11, 0, 0, c, 0, &box);
    box = {3, 0, 0, 9, 1, 1}, context->UpdateSubresource(d, 1, &box, noise + 6000, 0, 0);
    D3D11_TEXTURE1D_DESC staging1 = line;
    staging1.Usage = D3D11_USAGE_STAGING, staging1.BindFlags = 0, staging1.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
    need("CreateTexture1D", device->CreateTexture1D(&staging1, nullptr, &read1));
    context->CopyResource(read1, d);
    for (UINT i = 0; i < 4; i++) {
        D3D11_MAPPED_SUBRESOURCE m;
        need("Map", context->Map(read1, i, D3D11_MAP_READ, 0, &m));
        UINT hash = 2166136261u;
        for (UINT x = 0; x < 160u >> i % 2; x++) hash = (hash ^ ((BYTE *)m.pData)[x]) * 16777619u;
        say("line %u: %08x", i, hash);
        context->Unmap(read1, i);
    }
}

// Depth goes as a whole or not at all.
static void depths() {
    const Kind kind = {DXGI_FORMAT_D24_UNORM_S8_UINT, D3D11_BIND_DEPTH_STENCIL};
    ID3D11Texture2D *a = texture(32, 32, kind), *b = texture(32, 32, kind), *read = texture(32, 32, {DXGI_FORMAT_D24_UNORM_S8_UINT, 0, 1, 1, 1, D3D11_USAGE_STAGING});
    context->ClearDepthStencilView(depth(a), D3D11_CLEAR_DEPTH | D3D11_CLEAR_STENCIL, 0.25f, 77), context->ClearDepthStencilView(depth(b), D3D11_CLEAR_DEPTH | D3D11_CLEAR_STENCIL, 1, 1);
    const D3D11_BOX box = {0, 0, 0, 8, 8, 1};
    context->CopySubresourceRegion(b, 0, 0, 0, 0, a, 0, &box);
    context->CopyResource(read, b);
    D3D11_MAPPED_SUBRESOURCE m;
    need("Map", context->Map(read, 0, D3D11_MAP_READ, 0, &m));
    say("a part of depth: %08x %u", *(UINT *)m.pData, m.RowPitch);
    context->Unmap(read, 0);
    context->CopyResource(b, a), context->CopyResource(read, b);
    need("Map", context->Map(read, 0, D3D11_MAP_READ, 0, &m));
    say("all of depth: %08x", *(UINT *)m.pData);
    context->Unmap(read, 0);
}

int main() {
    buffers();
    textures();
    lines_and_volumes();
    depths();
    result("GetDeviceRemovedReason", device->GetDeviceRemovedReason());
}
