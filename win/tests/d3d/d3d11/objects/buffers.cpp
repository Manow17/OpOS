// Direct3D 11: which descriptions of buffers are taken.
// waits: 114
#include "grid.h"

static ID3D11Device *device;

static HRESULT check(const D3D11_BUFFER_DESC &desc, const void *data = nullptr) {
    const D3D11_SUBRESOURCE_DATA first = {data};
    return device->CreateBuffer(&desc, data ? &first : nullptr, nullptr);
}

#define REFUSED(...) { D3D11_BUFFER_DESC d = {256, D3D11_USAGE_DEFAULT, D3D11_BIND_VERTEX_BUFFER}; __VA_ARGS__; result(#__VA_ARGS__, check(d)); }

int main() {
    ID3D11DeviceContext *context = nullptr;
    device = judge::eleven(&context);
    static const BYTE zeros[4096] = {};

    // The measurements' list.
    REFUSED(d.ByteWidth = 0)
    REFUSED(d.ByteWidth = 255)
    REFUSED(d.BindFlags = 0)
    REFUSED(d.BindFlags = D3D11_BIND_CONSTANT_BUFFER; d.ByteWidth = 100)
    REFUSED(d.BindFlags = D3D11_BIND_CONSTANT_BUFFER; d.ByteWidth = 65536)
    REFUSED(d.BindFlags = D3D11_BIND_CONSTANT_BUFFER; d.ByteWidth = 65552)
    REFUSED(d.BindFlags = D3D11_BIND_CONSTANT_BUFFER | D3D11_BIND_VERTEX_BUFFER)
    REFUSED(d.MiscFlags = D3D11_RESOURCE_MISC_BUFFER_STRUCTURED; d.StructureByteStride = 16; d.BindFlags = 8)
    REFUSED(d.MiscFlags = D3D11_RESOURCE_MISC_BUFFER_STRUCTURED; d.StructureByteStride = 12; d.BindFlags = 8)
    REFUSED(d.MiscFlags = D3D11_RESOURCE_MISC_BUFFER_STRUCTURED; d.StructureByteStride = 2; d.BindFlags = 8)
    REFUSED(d.MiscFlags = D3D11_RESOURCE_MISC_BUFFER_STRUCTURED; d.StructureByteStride = 2052; d.ByteWidth = 4104; d.BindFlags = 8)
    REFUSED(d.BindFlags = 0x1ff)

    // Every usage, processor access and set of bind flags; with contents and without.
    for (UINT usage = 0; usage < 5; usage++)
        for (UINT cpu : {0u, 0x10000u, 0x20000u, 0x30000u, 0x40000u})
            for (int with = 0; with < 2; with++)
                for (UINT high : {0u, 0x100u, 0x200u, 0x400u, 0x800u}) {
                    Line line("usage %u cpu %05x data %d bind %03x+: ", usage, cpu, with, high);
                    for (UINT bind = 0; bind < 256; bind++) line.add(check({256, (D3D11_USAGE)usage, high | bind, cpu}, with ? zeros : nullptr));
                }

    // Each other flag, alone and with another, for what a buffer may be bound as.
    // Not that of tiles, which we lack by design.
    for (UINT usage = 0; usage < 4; usage++)
        for (UINT bind : {0u, 1u, 4u, 8u, 0x10u, 0x20u, 0x80u, 0x88u}) {
            const UINT cpu = usage == 2 ? 0x10000 : usage == 3 ? 0x20000 : 0;
            for (int a = -1; a < 20; a++) {
                if (a == 18) continue;
                Line line("usage %u bind %02x misc %05x and each: ", usage, bind, a < 0 ? 0 : 1u << a);
                for (int b = a; b < 20; b++)
                    if (b != 18) line.add(check({256, (D3D11_USAGE)usage, usage == 3 ? 0 : bind, cpu, (a < 0 ? 0 : 1u << a) | (b < 0 ? 0 : 1u << b), 16}, usage == 1 ? zeros : nullptr));
            }
        }

    // A structure beside other uses, and what the processor may touch.
    for (UINT misc : {0x20u, 0x40u})
        for (UINT cpu : {0u, 0x10000u, 0x20000u}) {
            Line line("misc %02x default cpu %05x, each bind: ", misc, cpu);
            for (UINT bind = 0; bind < 256; bind++) line.add(check({256, D3D11_USAGE_DEFAULT, bind, cpu, misc, 16}));
        }
    for (UINT usage : {1u, 2u}) {
        Line line("structured usage %u, bind 0 to 15: ", usage);
        for (UINT bind = 0; bind < 16; bind++) line.add(check({256, (D3D11_USAGE)usage, bind, usage == 2 ? 0x10000u : 0, 0x40, 16}, usage == 1 ? zeros : nullptr));
    }

    // Sizes and strides.
    for (UINT misc : {0u, (UINT)D3D11_RESOURCE_MISC_BUFFER_STRUCTURED, (UINT)D3D11_RESOURCE_MISC_BUFFER_ALLOW_RAW_VIEWS, (UINT)D3D11_RESOURCE_MISC_DRAWINDIRECT_ARGS})
        for (UINT bind : {1u, 4u, 8u, 0x80u})
            for (UINT stride : {0u, 1u, 3u, 4u, 12u, 16u, 2044u, 2048u, 2052u, 0xfffffffcu}) {
                Line line("misc %02x bind %02x stride %u, sizes 1 to 64, then large: ", misc, bind, stride);
                for (UINT size = 1; size <= 64; size++) line.add(check({size, D3D11_USAGE_DEFAULT, bind, 0, misc, stride}));
                for (UINT size : {2044u, 2048u, 2052u, 4096u, 0xfffffff0u, 0xffffffffu}) line.add(check({size, D3D11_USAGE_DEFAULT, bind, 0, misc, stride}));
            }

    // What is made: its contents are read back in d3d11/draws.
    ID3D11Buffer *made = nullptr;
    D3D11_BUFFER_DESC desc = {48, D3D11_USAGE_IMMUTABLE, D3D11_BIND_SHADER_RESOURCE, 0, D3D11_RESOURCE_MISC_BUFFER_STRUCTURED, 12}, back;
    D3D11_SUBRESOURCE_DATA data = {zeros};
    result("a structured buffer", device->CreateBuffer(&desc, &data, &made));
    made->GetDesc(&back);
    say("reads back %d", !memcmp(&desc, &back, sizeof desc));
    D3D11_RESOURCE_DIMENSION kind;
    made->GetType(&kind);
    say("type %d priority %08x", kind, made->GetEvictionPriority());
    made->SetEvictionPriority(DXGI_RESOURCE_PRIORITY_LOW);
    say("then %08x", made->GetEvictionPriority());
    made->Release();
    // A stride without a structure.
    desc = {48, D3D11_USAGE_DEFAULT, D3D11_BIND_VERTEX_BUFFER, 0, 0, 12};
    result("a stride that says nothing", device->CreateBuffer(&desc, nullptr, &made));
    made->GetDesc(&back);
    say("stride reads back %u", back.StructureByteStride);
    made->Release();
    made = (ID3D11Buffer *)1;
    desc.ByteWidth = 0;
    result("a bad one", device->CreateBuffer(&desc, nullptr, &made));
    say("the place for it: %d", made == nullptr);
    result("without a description", device->CreateBuffer(nullptr, nullptr, &made));
    data.pSysMem = nullptr;
    desc.ByteWidth = 16;
    result("contents at NULL", device->CreateBuffer(&desc, &data, nullptr));
    context->Release(), device->Release();
}
