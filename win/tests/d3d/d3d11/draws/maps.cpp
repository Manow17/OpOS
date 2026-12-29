// Direct3D 11: Map: what each way of asking answers, where the bytes are, and
// that every use sees the bytes of its own time.
// waits: 114, 115
// shader: sum cs_5_0
// shader: texel cs_5_0
#include "scene.h"
#include <shaders.h>

static Start start;
static ID3D11Buffer *where, *sums;

static HRESULT ask(const char *name, ID3D11Resource *of, UINT sub, D3D11_MAP how, UINT flags = 0, ID3D11DeviceContext *with = context) {
    D3D11_MAPPED_SUBRESOURCE m = {(void *)1, 2, 3};
    const HRESULT code = with->Map(of, sub, how, flags, &m);
    // How far a picture's slices are apart is each driver's own choice.
    ID3D11Buffer *bytes = nullptr;
    of->QueryInterface(&bytes);
    say("%s: %08lx, %s, %u %u", name, code, !m.pData ? "null" : m.pData == (void *)1 ? "as it was" : "somewhere", m.RowPitch, bytes || FAILED(code) ? m.DepthPitch : 0);
    if (SUCCEEDED(code)) with->Unmap(of, sub);
    return code;
}

static void codes() {
    ID3D11Buffer *dynamic = buffer(100, D3D11_BIND_VERTEX_BUFFER, nullptr, D3D11_USAGE_DYNAMIC), *normal = buffer(100, D3D11_BIND_VERTEX_BUFFER), *staging = buffer(100, 0, nullptr, D3D11_USAGE_STAGING);
    ID3D11Texture2D *picture = texture(17, 9, {DXGI_FORMAT_R8G8B8A8_UNORM, D3D11_BIND_SHADER_RESOURCE, 1, 1, 1, D3D11_USAGE_DYNAMIC}), *read = texture(17, 9, {DXGI_FORMAT_R8G8B8A8_UNORM, 0, 3, 2, 1, D3D11_USAGE_STAGING});
    const struct { const char *name; ID3D11Resource *of; } all[] = {{"dynamic buffer", dynamic}, {"normal buffer", normal}, {"staging buffer", staging}, {"dynamic picture", picture}, {"staging picture", read}};
    for (auto &one : all)
        for (int how = 0; how <= 6; how++)
            for (UINT flags : {0u, (UINT)D3D11_MAP_FLAG_DO_NOT_WAIT, 1u}) {
                char name[64];
                sprintf_s(name, "%s, map %d, flags %x", one.name, how, flags);
                ask(name, one.of, 0, (D3D11_MAP)how, flags);
            }
    ask("last subresource", read, 5, D3D11_MAP_READ), ask("one more", read, 6, D3D11_MAP_READ), ask("mip 2", read, 2, D3D11_MAP_READ_WRITE);
    D3D11_MAPPED_SUBRESOURCE a, b;
    result("Map", context->Map(dynamic, 0, D3D11_MAP_WRITE_DISCARD, 0, &a)), result("mapped again", context->Map(dynamic, 0, D3D11_MAP_WRITE_NO_OVERWRITE, 0, &b));
    say("the same: %d", a.pData == b.pData);
    context->Unmap(dynamic, 0), context->Unmap(dynamic, 0);
    // A copy that may be over or not: asking often enough is as good as waiting.
    HRESULT busy;
    context->CopyResource(staging, normal);
    while ((busy = context->Map(staging, 0, D3D11_MAP_READ, D3D11_MAP_FLAG_DO_NOT_WAIT, &a)) == DXGI_ERROR_WAS_STILL_DRAWING) Sleep(0);
    result("staging, asked for", busy);
    context->Unmap(staging, 0);
    result("staging, waited for", context->Map(staging, 0, D3D11_MAP_READ, 0, &a));
    context->Unmap(staging, 0);
    result("nowhere to write it", context->Map(staging, 0, D3D11_MAP_READ, 0, nullptr));
    context->Unmap(staging, 0);
    // Default buffers and textures that a program may map.
    D3D11_FEATURE_DATA_D3D11_OPTIONS2 options = {};
    D3D11_FEATURE_DATA_D3D11_OPTIONS1 options1 = {};
    device->CheckFeatureSupport(D3D11_FEATURE_D3D11_OPTIONS1, &options1, sizeof options1), device->CheckFeatureSupport(D3D11_FEATURE_D3D11_OPTIONS2, &options, sizeof options);
    if (options1.MapOnDefaultBuffers) {
        const D3D11_BUFFER_DESC desc = {256, D3D11_USAGE_DEFAULT, D3D11_BIND_SHADER_RESOURCE, D3D11_CPU_ACCESS_READ | D3D11_CPU_ACCESS_WRITE};
        ID3D11Buffer *open = nullptr;
        need("CreateBuffer", device->CreateBuffer(&desc, nullptr, &open));
        for (int how = 1; how <= 5; how++) ask("default buffer that may be mapped", open, 0, (D3D11_MAP)how);
        need("Map", context->Map(open, 0, D3D11_MAP_WRITE, 0, &a));
        for (UINT i = 0; i < 64; i++) ((UINT *)a.pData)[i] = i * i;
        context->Unmap(open, 0);
        words("written in place", open, 64);
        UINT more[] = {7, 8, 9, 10};
        const D3D11_BOX box = {32, 0, 0, 48, 1, 1};
        context->UpdateSubresource(open, 0, &box, more, 0, 0);
        need("Map", context->Map(open, 0, D3D11_MAP_READ, 0, &a));
        say("read in place: %u %u %u", ((UINT *)a.pData)[7], ((UINT *)a.pData)[8], ((UINT *)a.pData)[12]);
        context->Unmap(open, 0);
    }
    // Of a texture without a layout of its own there is no pointer.
    if (options.MapOnDefaultTextures) {
        const D3D11_TEXTURE2D_DESC desc = {9, 5, 2, 1, DXGI_FORMAT_R8G8B8A8_UNORM, {1, 0}, D3D11_USAGE_DEFAULT, D3D11_BIND_SHADER_RESOURCE, D3D11_CPU_ACCESS_READ | D3D11_CPU_ACCESS_WRITE};
        ID3D11Texture2D *open = nullptr;
        need("CreateTexture2D", device->CreateTexture2D(&desc, nullptr, &open));
        for (int how = 1; how <= 5; how++) result("default picture that may be mapped", context->Map(open, 0, (D3D11_MAP)how, 0, nullptr)), context->Unmap(open, 0);
        for (int how = 1; how <= 5; how++) ask("default picture that may be mapped", open, 1, (D3D11_MAP)how);
    }
}

static void dispatch(UINT first, UINT count, UINT to, UINT add) {
    const UINT all[] = {first, count, to, add};
    D3D11_MAPPED_SUBRESOURCE m;
    need("Map", context->Map(where, 0, D3D11_MAP_WRITE_DISCARD, 0, &m));
    memcpy(m.pData, all, sizeof all);
    context->Unmap(where, 0);
    context->Dispatch(1, 1, 1);
}

int main() {
    codes();
    where = buffer(16, D3D11_BIND_CONSTANT_BUFFER, nullptr, D3D11_USAGE_DYNAMIC), sums = buffer(1024, D3D11_BIND_UNORDERED_ACCESS);
    const auto u = CD3D11_UNORDERED_ACCESS_VIEW_DESC(D3D11_UAV_DIMENSION_BUFFER, DXGI_FORMAT_R32_UINT, 0, 256);
    const auto s = CD3D11_SHADER_RESOURCE_VIEW_DESC(D3D11_SRV_DIMENSION_BUFFER, DXGI_FORMAT_R32_UINT, 0, 1024);
    ID3D11UnorderedAccessView *out = storage(sums, &u);
    ID3D11Buffer *ring = buffer(4096, D3D11_BIND_SHADER_RESOURCE, nullptr, D3D11_USAGE_DYNAMIC);
    ID3D11ShaderResourceView *seen = shown(ring, &s);
    const UINT zero[4] = {};
    context->ClearUnorderedAccessViewUint(out, zero);
    context->CSSetUnorderedAccessViews(0, 1, &out, nullptr), context->CSSetShaderResources(0, 1, &seen), context->CSSetConstantBuffers(0, 1, &where), context->CSSetShader(compute(sum), nullptr, 0);
    // A thousand pieces behind each other, thrown away when it is full; each
    // use sees its own.
    Random random = {3};
    UINT at = 1024, expected[256] = {};
    for (UINT i = 0; i < 1000; i++) {
        const UINT count = 1 + random.next(200), to = random.next(256);
        const bool fresh = at + count > 1024;
        if (fresh) at = 0;
        D3D11_MAPPED_SUBRESOURCE m;
        need("Map", context->Map(ring, 0, fresh ? D3D11_MAP_WRITE_DISCARD : D3D11_MAP_WRITE_NO_OVERWRITE, 0, &m));
        UINT all = i;
        for (UINT k = 0; k < count; k++) ((UINT *)m.pData)[at + k] = random.next(1000), all += ((UINT *)m.pData)[at + k] * (k + 1);
        context->Unmap(ring, 0);
        dispatch(at, count, to, i);
        expected[to] = all, at += count;
    }
    ID3D11Buffer *read = buffer(1024, 0, nullptr, D3D11_USAGE_STAGING);
    context->CopyResource(read, sums);
    D3D11_MAPPED_SUBRESOURCE m;
    need("Map", context->Map(read, 0, D3D11_MAP_READ, 0, &m));
    say("all sums are right: %d", !memcmp(m.pData, expected, sizeof expected));
    context->Unmap(read, 0);

    // A dynamic picture anew for every use, copies of it too.
    context->CSSetShader(compute(texel), nullptr, 0);
    ID3D11Texture2D *picture = texture(8, 8, {DXGI_FORMAT_R8G8B8A8_UNORM, D3D11_BIND_SHADER_RESOURCE, 1, 1, 1, D3D11_USAGE_DYNAMIC}), *kept = texture(8, 8, {DXGI_FORMAT_R8G8B8A8_UNORM, D3D11_BIND_SHADER_RESOURCE, 1, 16});
    ID3D11ShaderResourceView *view = shown(picture);
    context->CSSetShaderResources(1, 1, &view);
    for (UINT i = 0; i < 16; i++) {
        need("Map", context->Map(picture, 0, D3D11_MAP_WRITE_DISCARD, 0, &m));
        for (UINT y = 0; y < 8; y++)
            for (UINT x = 0; x < 8; x++) ((UINT *)((BYTE *)m.pData + y * m.RowPitch))[x] = i * 16 + x + y * 3;
        context->Unmap(picture, 0);
        dispatch(i % 8, i / 2, 200 + i, 0);
        context->CopySubresourceRegion(kept, i, 0, 0, 0, picture, 0, nullptr);
    }
    words("texels", sums, 216), bytes("kept", kept, 4);

    // Staging both ways, written over while an older copy is still to run.
    ID3D11Buffer *both = buffer(64, 0, nullptr, D3D11_USAGE_STAGING), *target = buffer(256, D3D11_BIND_VERTEX_BUFFER);
    for (UINT i = 0; i < 4; i++) {
        need("Map", context->Map(both, 0, D3D11_MAP_READ_WRITE, 0, &m));
        for (UINT k = 0; k < 16; k++) ((UINT *)m.pData)[k] = i ? ((UINT *)m.pData)[k] * 3 + 1 : k;
        context->Unmap(both, 0);
        context->CopySubresourceRegion(target, 0, i * 64, 0, 0, both, 0, nullptr);
    }
    words("staging", target, 64);
    result("GetDeviceRemovedReason", device->GetDeviceRemovedReason());
}
