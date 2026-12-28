// Direct3D 11: which descriptions of textures are taken, and what is made of them.
// waits: 114
#include "grid.h"

static ID3D11Device *device;
static const BYTE zeros[1 << 20] = {};

static D3D11_SUBRESOURCE_DATA first[4096];

static HRESULT one(const D3D11_TEXTURE1D_DESC &d, bool with = false) { return device->CreateTexture1D(&d, with ? first : nullptr, nullptr); }
static HRESULT two(const D3D11_TEXTURE2D_DESC &d, bool with = false) { return device->CreateTexture2D(&d, with ? first : nullptr, nullptr); }
static HRESULT three(const D3D11_TEXTURE3D_DESC &d, bool with = false) { return device->CreateTexture3D(&d, with ? first : nullptr, nullptr); }

#define TAKEN(...) { D3D11_TEXTURE2D_DESC d = {64, 64, 1, 1, DXGI_FORMAT_R8G8B8A8_UNORM, {1, 0}, D3D11_USAGE_DEFAULT, D3D11_BIND_SHADER_RESOURCE}; __VA_ARGS__; result(#__VA_ARGS__, two(d)); }

// Not here, since we lack them by design: 16 samples, wider than 16384, tiles,
// formats of video (`lacks`), three channels of 32 bits and RGB9E5 as targets.
static bool lacks(UINT format) { return format == 68 || format == 69 || format == 89 || (format >= 100 && format <= 109) || format == 113 || format == 114; }
static bool lacks_target(UINT format) { return (format >= 5 && format <= 8) || format == 67; }

int main() {
    ID3D11DeviceContext *context = nullptr;
    device = judge::eleven(&context);
    for (auto &f : first) f = {zeros, 1024, 1024};
    const DXGI_FORMAT RGBA8 = DXGI_FORMAT_R8G8B8A8_UNORM;

    // The measurements' list.
    TAKEN(d.Width = 0)
    TAKEN(d.Width = 16384)
    TAKEN(d.MipLevels = 0)
    TAKEN(d.MipLevels = 7)
    TAKEN(d.MipLevels = 8)
    TAKEN(d.ArraySize = 0)
    TAKEN(d.ArraySize = 2048)
    TAKEN(d.ArraySize = 2049)
    TAKEN(d.Format = DXGI_FORMAT_UNKNOWN)
    TAKEN(d.Format = DXGI_FORMAT_D32_FLOAT)
    TAKEN(d.Format = DXGI_FORMAT_D32_FLOAT; d.BindFlags = D3D11_BIND_DEPTH_STENCIL)
    TAKEN(d.Format = DXGI_FORMAT_R32_TYPELESS; d.BindFlags = D3D11_BIND_DEPTH_STENCIL | D3D11_BIND_SHADER_RESOURCE)
    TAKEN(d.Format = DXGI_FORMAT_R32_FLOAT; d.BindFlags = D3D11_BIND_DEPTH_STENCIL)
    TAKEN(d.Format = DXGI_FORMAT_BC1_UNORM)
    TAKEN(d.Format = DXGI_FORMAT_BC1_UNORM; d.Width = 62)
    TAKEN(d.Format = DXGI_FORMAT_BC1_UNORM; d.BindFlags = D3D11_BIND_RENDER_TARGET)
    TAKEN(d.SampleDesc.Count = 4)
    TAKEN(d.SampleDesc.Count = 4; d.BindFlags = D3D11_BIND_RENDER_TARGET)
    TAKEN(d.SampleDesc.Count = 4; d.SampleDesc.Quality = 1; d.BindFlags = D3D11_BIND_RENDER_TARGET)
    TAKEN(d.SampleDesc.Count = 4; d.SampleDesc.Quality = (UINT)D3D11_STANDARD_MULTISAMPLE_PATTERN; d.BindFlags = D3D11_BIND_RENDER_TARGET)
    TAKEN(d.SampleDesc.Count = 4; d.SampleDesc.Quality = (UINT)D3D11_CENTER_MULTISAMPLE_PATTERN; d.BindFlags = D3D11_BIND_RENDER_TARGET)
    TAKEN(d.SampleDesc.Count = 3; d.BindFlags = D3D11_BIND_RENDER_TARGET)
    TAKEN(d.SampleDesc.Count = 4; d.MipLevels = 2; d.BindFlags = D3D11_BIND_RENDER_TARGET)
    TAKEN(d.SampleDesc.Count = 4; d.BindFlags = D3D11_BIND_RENDER_TARGET | D3D11_BIND_UNORDERED_ACCESS)
    TAKEN(d.BindFlags = D3D11_BIND_RENDER_TARGET | D3D11_BIND_DEPTH_STENCIL)
    TAKEN(d.MiscFlags = D3D11_RESOURCE_MISC_TEXTURECUBE)
    TAKEN(d.MiscFlags = D3D11_RESOURCE_MISC_TEXTURECUBE; d.ArraySize = 6)
    TAKEN(d.MiscFlags = D3D11_RESOURCE_MISC_TEXTURECUBE; d.ArraySize = 6; d.Height = 32)
    TAKEN(d.MiscFlags = D3D11_RESOURCE_MISC_GENERATE_MIPS)
    TAKEN(d.MiscFlags = D3D11_RESOURCE_MISC_GENERATE_MIPS; d.BindFlags |= D3D11_BIND_RENDER_TARGET; d.MipLevels = 0)
    TAKEN(d.MiscFlags = D3D11_RESOURCE_MISC_SHARED)
    TAKEN(d.MiscFlags = D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX)
    TAKEN(d.MiscFlags = D3D11_RESOURCE_MISC_GDI_COMPATIBLE)
    TAKEN(d.MiscFlags = D3D11_RESOURCE_MISC_GDI_COMPATIBLE; d.BindFlags |= D3D11_BIND_RENDER_TARGET; d.Format = DXGI_FORMAT_B8G8R8A8_UNORM)
    TAKEN(d.MiscFlags = D3D11_RESOURCE_MISC_RESOURCE_CLAMP)
    TAKEN(d.Format = DXGI_FORMAT_R8G8B8A8_UNORM_SRGB; d.BindFlags |= D3D11_BIND_UNORDERED_ACCESS)
    TAKEN(d.Format = DXGI_FORMAT_R8G8B8A8_TYPELESS; d.BindFlags |= D3D11_BIND_UNORDERED_ACCESS | D3D11_BIND_RENDER_TARGET)
    TAKEN(d.Usage = D3D11_USAGE_STAGING; d.BindFlags = 0; d.CPUAccessFlags = D3D11_CPU_ACCESS_READ; d.SampleDesc.Count = 4)

    // Every usage, processor access and set of bind flags.
    for (UINT usage = 0; usage < 5; usage++)
        for (UINT cpu : {0u, 0x10000u, 0x20000u, 0x30000u, 0x40000u})
            for (int kind = 1; kind < 4; kind++)
                for (UINT high : {0u, 0x100u, 0x800u}) {
                    Line line("%dD usage %u cpu %05x bind %03x+: ", kind, usage, cpu, high);
                    for (UINT bind = 0; bind < 256; bind++) {
                        const D3D11_USAGE u = (D3D11_USAGE)usage;
                        const UINT b = high | bind;
                        const bool with = usage == 1;
                        line.add(kind == 1 ? one({16, 1, 1, RGBA8, u, b, cpu}, with) : kind == 2 ? two({16, 16, 1, 1, RGBA8, {1, 0}, u, b, cpu}, with) : three({16, 16, 4, 1, RGBA8, u, b, cpu}, with));
                    }
                }

    // Every format and one bind flag after the other: none, view, target, depth,
    // storage, depth with view, and to generate mips; then to read back, dynamic.
    for (UINT f = 0; f < 134; f++) {
        if (lacks(f)) continue;
        const DXGI_FORMAT format = (DXGI_FORMAT)f;
        const bool target = !lacks_target(f);
        Line line("format %3u:", f);
        for (int kind = 1; kind < 4; kind++) {
            line.add(' ');
            for (UINT bind : {0u, 8u, 0x20u, 0x40u, 0x80u, 0x48u, 0xa8u})
                if (target || !(bind & 0xa0)) line.add(kind == 1 ? one({16, 1, 1, format, D3D11_USAGE_DEFAULT, bind}) : kind == 2 ? two({16, 16, 1, 1, format, {1, 0}, D3D11_USAGE_DEFAULT, bind}) : three({16, 16, 4, 1, format, D3D11_USAGE_DEFAULT, bind}));
            if (target) line.add(kind == 1 ? one({16, 2, 1, format, D3D11_USAGE_DEFAULT, 0x28, 0, 1}) : kind == 2 ? two({16, 16, 2, 1, format, {1, 0}, D3D11_USAGE_DEFAULT, 0x28, 0, 1}) : three({16, 16, 4, 2, format, D3D11_USAGE_DEFAULT, 0x28, 0, 1}));
            line.add(kind == 1 ? one({16, 1, 1, format, D3D11_USAGE_STAGING, 0, 0x20000}) : kind == 2 ? two({16, 16, 1, 1, format, {1, 0}, D3D11_USAGE_STAGING, 0, 0x20000}) : three({16, 16, 4, 1, format, D3D11_USAGE_STAGING, 0, 0x20000}));
            line.add(kind == 1 ? one({16, 1, 1, format, D3D11_USAGE_DYNAMIC, 8, 0x10000}) : kind == 2 ? two({16, 16, 1, 1, format, {1, 0}, D3D11_USAGE_DYNAMIC, 8, 0x10000}) : three({16, 16, 4, 1, format, D3D11_USAGE_DYNAMIC, 8, 0x10000}));
        }
        line.add(' ');
        // A cube, and 2, 4, 8 samples as target, depth and view.
        line.add(two({16, 16, 1, 6, format, {1, 0}, D3D11_USAGE_DEFAULT, 8, 0, D3D11_RESOURCE_MISC_TEXTURECUBE}));
        for (UINT bind : {0x20u, 0x40u, 8u})
            if (target) for (UINT samples : {2u, 4u, 8u}) line.add(two({16, 16, 1, 1, format, {samples, 0}, D3D11_USAGE_DEFAULT, bind}));
        // Sizes that are no whole blocks, and small ones.
        line.add(' ');
        for (UINT w : {1u, 2u, 3u, 4u, 6u, 15u}) line.add(two({w, 16, 1, 1, format, {1, 0}, D3D11_USAGE_DEFAULT, 8}));
        for (UINT h : {1u, 2u, 3u, 4u, 6u, 15u}) line.add(two({16, h, 1, 1, format, {1, 0}, D3D11_USAGE_DEFAULT, 8}));
    }

    // Every set of view, target, depth and storage, for families with something special.
    for (UINT f : {19u, 20u, 21u, 28u, 29u, 39u, 40u, 41u, 44u, 45u, 53u, 55u, 70u, 87u, 90u, 91u, 93u}) {
        Line line("format %2u, sets of 08 20 40 80, 1D 2D 3D: ", f);
        for (int kind = 1; kind < 4; kind++) {
            for (UINT set = 0; set < 16; set++) {
                const UINT bind = (set & 1) << 3 | (set >> 1) << 5;
                line.add(kind == 1 ? one({16, 1, 1, (DXGI_FORMAT)f, D3D11_USAGE_DEFAULT, bind}) : kind == 2 ? two({16, 16, 1, 1, (DXGI_FORMAT)f, {1, 0}, D3D11_USAGE_DEFAULT, bind}) : three({16, 16, 4, 1, (DXGI_FORMAT)f, D3D11_USAGE_DEFAULT, bind}));
            }
            line.add(' ');
        }
    }

    // Processor access to a texture of the default usage: which there are.
    for (UINT f : {28u, 29u, 27u, 40u, 39u, 44u, 71u, 98u, 6u, 41u, 65u}) {
        Line line("format %2u, default with processor access: ", f);
        for (UINT cpu : {0x10000u, 0x20000u}) {
            for (UINT bind : {0u, 8u, 0x40u}) line.add(two({16, 16, 1, 1, (DXGI_FORMAT)f, {1, 0}, D3D11_USAGE_DEFAULT, bind, cpu}));
            line.add(two({16, 16, 3, 1, (DXGI_FORMAT)f, {1, 0}, D3D11_USAGE_DEFAULT, 8, cpu}));
            line.add(two({16, 16, 1, 3, (DXGI_FORMAT)f, {1, 0}, D3D11_USAGE_DEFAULT, 8, cpu}));
            line.add(two({16, 16, 1, 6, (DXGI_FORMAT)f, {1, 0}, D3D11_USAGE_DEFAULT, 8, cpu, D3D11_RESOURCE_MISC_TEXTURECUBE}));
            line.add(two({16, 16, 1, 1, (DXGI_FORMAT)f, {1, 0}, D3D11_USAGE_DEFAULT, 8, cpu, D3D11_RESOURCE_MISC_SHARED}));
            line.add(' ');
        }
        if (!lacks_target(f)) line.add(two({16, 16, 1, 1, (DXGI_FORMAT)f, {4, 0}, D3D11_USAGE_DEFAULT, f == 40 ? 0x40u : 0x28u, 0x10000}));
    }

    // Mips of blocks: the first one is whole blocks, the others need not be.
    for (UINT f : {71u, 98u}) {
        Line line("format %2u, mips 0 to 6 of 4x4, 12x4, 20x8: ", f);
        for (UINT mips = 0; mips < 7; mips++) line.add(two({4, 4, mips, 1, (DXGI_FORMAT)f, {1, 0}, D3D11_USAGE_DEFAULT, 8})), line.add(two({12, 4, mips, 1, (DXGI_FORMAT)f, {1, 0}, D3D11_USAGE_DEFAULT, 8})), line.add(two({20, 8, mips, 1, (DXGI_FORMAT)f, {1, 0}, D3D11_USAGE_DEFAULT, 8}));
    }

    // Misc flags, alone and in pairs, for what they ask to be there.
    for (UINT bind : {0u, 8u, 0x20u, 0x28u, 0x40u, 0x80u, 0xa8u})
        for (int a = -1; a < 20; a++) {
            if (a == 18) continue;
            Line line("bind %02x misc %05x and each: ", bind, a < 0 ? 0 : 1u << a);
            for (int b = a; b < 20; b++)
                if (b != 18) line.add(two({16, 16, 1, 6, bind == 0x40 ? DXGI_FORMAT_D32_FLOAT : DXGI_FORMAT_B8G8R8A8_UNORM, {1, 0}, D3D11_USAGE_DEFAULT, bind, 0, (a < 0 ? 0 : 1u << a) | (b < 0 ? 0 : 1u << b)}));
        }
    for (UINT usage : {1u, 3u})
        for (int a = -1; a < 20; a++) {
            if (a == 18) continue;
            Line line("usage %u, six layers, misc %05x and each: ", usage, a < 0 ? 0 : 1u << a);
            for (int b = a; b < 20; b++)
                if (b != 18) line.add(two({16, 16, 1, 6, RGBA8, {1, 0}, (D3D11_USAGE)usage, usage == 3 ? 0u : 8u, usage == 3 ? 0x20000u : 0, (a < 0 ? 0 : 1u << a) | (b < 0 ? 0 : 1u << b)}, usage == 1));
        }
    for (UINT usage = 0; usage < 4; usage++) {
        Line line("usage %u and each misc flag, 1D 2D 3D: ", usage);
        const D3D11_USAGE u = (D3D11_USAGE)usage;
        const UINT cpu = usage == 2 ? 0x10000 : usage == 3 ? 0x20000 : 0, bind = usage == 0 ? 0x28 : usage == 3 ? 0 : 8;
        for (int a = 0; a < 20; a++)
            if (a != 18) line.add(one({16, 1, 1, RGBA8, u, bind, cpu, 1u << a}, true));
        line.add(' ');
        for (int a = 0; a < 20; a++)
            if (a != 18) line.add(two({16, 16, 1, 1, RGBA8, {1, 0}, u, bind, cpu, 1u << a}, true));
        line.add(' ');
        for (int a = 0; a < 20; a++)
            if (a != 18) line.add(three({16, 16, 4, 1, RGBA8, u, bind, cpu, 1u << a}, true));
    }

    // Sizes, mips, layers.
    for (UINT size : {0u, 1u, 2u, 3u, 5u, 64u, 2048u, 2049u, 16384u}) {
        Line line("size %5u, mips 0 to 17: ", size);
        for (UINT mips = 0; mips < 18; mips++) line.add(one({size, mips, 1, RGBA8, D3D11_USAGE_DEFAULT, 8}));
        line.add(' ');
        for (UINT mips = 0; mips < 18; mips++) line.add(two({3, size, mips, 1, RGBA8, {1, 0}, D3D11_USAGE_DEFAULT, 8}));
        line.add(' ');
        for (UINT mips = 0; mips < 18; mips++) line.add(three({4, 2, size, mips, RGBA8, D3D11_USAGE_DEFAULT, 8}));
        line.add(' ');
        // Not a whole square: which side counts, and layers.
        line.add(two({size, 1, 1, 1, RGBA8, {1, 0}, D3D11_USAGE_DEFAULT, 8}));
        line.add(three({size, 1, 1, 1, RGBA8, D3D11_USAGE_DEFAULT, 8}));
        line.add(three({1, size, 1, 1, RGBA8, D3D11_USAGE_DEFAULT, 8}));
        line.add(size <= 2049 ? one({4, 1, size, RGBA8, D3D11_USAGE_DEFAULT, 8}) : S_OK);
    }
    {
        Line line("layers of a cube, 0 to 13, 2046 to 2052: ");
        for (UINT n = 0; n < 14; n++) line.add(two({4, 4, 1, n, RGBA8, {1, 0}, D3D11_USAGE_DEFAULT, 8, 0, D3D11_RESOURCE_MISC_TEXTURECUBE}));
        for (UINT n = 2046; n < 2053; n++) line.add(two({4, 4, 1, n, RGBA8, {1, 0}, D3D11_USAGE_DEFAULT, 8, 0, D3D11_RESOURCE_MISC_TEXTURECUBE}));
    }

    // Samples and quality: 0 to 9 samples, with what else a texture can be.
    for (UINT quality : {0u, 1u, 2u, 0xffffffffu, 0xfffffffeu, 0xfffffffdu}) {
        Line line("quality %08x, 0 to 9 samples: ", quality);
        for (UINT bind : {0u, 8u, 0x20u, 0x28u, 0x80u}) {
            for (UINT n = 0; n < 10; n++) line.add(two({16, 16, 1, 1, RGBA8, {n, quality}, D3D11_USAGE_DEFAULT, bind}));
            line.add(' ');
        }
        for (UINT n = 0; n < 10; n++) line.add(two({16, 16, 1, 1, RGBA8, {n, quality}, D3D11_USAGE_STAGING, 0, 0x20000}));
    }
    {
        Line line("4 samples: array, cube, mips, dynamic, immutable, generate, shared: ");
        line.add(two({16, 16, 1, 5, RGBA8, {4, 0}, D3D11_USAGE_DEFAULT, 0x28}));
        line.add(two({16, 16, 1, 6, RGBA8, {4, 0}, D3D11_USAGE_DEFAULT, 0x28, 0, D3D11_RESOURCE_MISC_TEXTURECUBE}));
        line.add(two({16, 16, 0, 1, RGBA8, {4, 0}, D3D11_USAGE_DEFAULT, 0x28}));
        line.add(two({16, 16, 1, 1, RGBA8, {4, 0}, D3D11_USAGE_DYNAMIC, 8, 0x10000}));
        line.add(two({16, 16, 1, 1, RGBA8, {4, 0}, D3D11_USAGE_IMMUTABLE, 8}, true));
        line.add(two({16, 16, 1, 1, RGBA8, {4, 0}, D3D11_USAGE_DEFAULT, 0x28, 0, D3D11_RESOURCE_MISC_GENERATE_MIPS}));
        line.add(two({16, 16, 1, 1, RGBA8, {4, 0}, D3D11_USAGE_DEFAULT, 0x28, 0, D3D11_RESOURCE_MISC_SHARED}));
        line.add(two({16, 16, 1, 1, RGBA8, {4, 0}, D3D11_USAGE_DEFAULT, 0x28}, true));
    }
    {
        Line line("dynamic with mips, layers: ");
        for (int kind = 1; kind < 4; kind++)
            for (UINT mips : {0u, 1u, 2u}) line.add(kind == 1 ? one({4, mips, 1, RGBA8, D3D11_USAGE_DYNAMIC, 8, 0x10000}) : kind == 2 ? two({4, 4, mips, 1, RGBA8, {1, 0}, D3D11_USAGE_DYNAMIC, 8, 0x10000}) : three({4, 4, 4, mips, RGBA8, D3D11_USAGE_DYNAMIC, 8, 0x10000}));
        line.add(one({4, 1, 2, RGBA8, D3D11_USAGE_DYNAMIC, 8, 0x10000}));
        // A single texel has no more mips.
        line.add(two({1, 1, 0, 1, RGBA8, {1, 0}, D3D11_USAGE_DYNAMIC, 8, 0x10000}));
    }

    // First contents that are not there, or have no pitch.
    {
        Line line("contents: at NULL, pitch 0, too small, slices 0: ");
        for (D3D11_SUBRESOURCE_DATA f : {D3D11_SUBRESOURCE_DATA{nullptr, 64, 0}, {zeros, 0, 0}, {zeros, 63, 0}, {zeros, 64, 0}}) {
            first[0] = f;
            line.add(two({16, 16, 1, 1, RGBA8, {1, 0}, D3D11_USAGE_DEFAULT, 8}, true));
            line.add(three({16, 16, 4, 1, RGBA8, D3D11_USAGE_DEFAULT, 8}, true));
        }
        // Where there is one row, or one slice.
        first[0] = {zeros, 0, 0};
        line.add(two({16, 1, 1, 1, RGBA8, {1, 0}, D3D11_USAGE_DEFAULT, 8}, true));
        line.add(one({16, 1, 1, RGBA8, D3D11_USAGE_DEFAULT, 8}, true));
        line.add(three({16, 1, 1, 1, RGBA8, D3D11_USAGE_DEFAULT, 8}, true));
        first[0] = {zeros, 64, 0};
        line.add(three({16, 16, 1, 1, RGBA8, D3D11_USAGE_DEFAULT, 8}, true));
        first[0] = {zeros, 0, 1024};
        line.add(three({16, 1, 4, 1, RGBA8, D3D11_USAGE_DEFAULT, 8}, true));
        first[0] = {zeros, 1024, 1024};
        first[1].pSysMem = nullptr;
        line.add(two({16, 16, 2, 1, RGBA8, {1, 0}, D3D11_USAGE_DEFAULT, 8}, true));
        first[1].pSysMem = zeros;
    }

    // What reads back.
    ID3D11Texture2D *made = nullptr;
    D3D11_TEXTURE2D_DESC desc = {33, 7, 0, 3, RGBA8, {1, 0}, D3D11_USAGE_DEFAULT, 0x28, 0, 1}, back;
    result("33x7 with all mips", device->CreateTexture2D(&desc, nullptr, &made));
    made->GetDesc(&back);
    say("mips %u layers %u format %d samples %u quality %u bind %x misc %x", back.MipLevels, back.ArraySize, back.Format, back.SampleDesc.Count, back.SampleDesc.Quality, back.BindFlags, back.MiscFlags);
    D3D11_RESOURCE_DIMENSION kind;
    made->GetType(&kind);
    say("type %d priority %08x", kind, made->GetEvictionPriority());
    made->Release();
    desc = {16, 16, 1, 1, RGBA8, {4, (UINT)D3D11_STANDARD_MULTISAMPLE_PATTERN}, D3D11_USAGE_DEFAULT, 0x20};
    result("4 samples at their standard places", device->CreateTexture2D(&desc, nullptr, &made));
    made->GetDesc(&back);
    say("quality %08x", back.SampleDesc.Quality);
    made->Release();
    made = (ID3D11Texture2D *)1, desc.Width = 0;
    result("no width", device->CreateTexture2D(&desc, nullptr, &made));
    say("the place for it %d", !!made);
    ID3D11Texture1D *line1 = nullptr;
    D3D11_TEXTURE1D_DESC desc1 = {33, 0, 3, RGBA8, D3D11_USAGE_DEFAULT, 8}, back1;
    result("a line", device->CreateTexture1D(&desc1, nullptr, &line1));
    line1->GetDesc(&back1), line1->GetType(&kind);
    say("type %d width %u mips %u layers %u", kind, back1.Width, back1.MipLevels, back1.ArraySize);
    line1->Release();
    ID3D11Texture3D *volume = nullptr;
    D3D11_TEXTURE3D_DESC desc3 = {5, 9, 17, 0, RGBA8, D3D11_USAGE_DEFAULT, 8}, back3;
    result("a volume", device->CreateTexture3D(&desc3, nullptr, &volume));
    volume->GetDesc(&back3), volume->GetType(&kind);
    say("type %d %ux%ux%u mips %u", kind, back3.Width, back3.Height, back3.Depth, back3.MipLevels);
    volume->Release();

    // The newer descriptions say one thing more.
    ID3D11Device3 *third = nullptr;
    need("ID3D11Device3", device->QueryInterface(&third));
    {
        Line line("layouts 0 to 3, default and to read back: ");
        for (UINT layout = 0; layout < 4; layout++) {
            D3D11_TEXTURE2D_DESC1 d = {16, 16, 1, 1, RGBA8, {1, 0}, D3D11_USAGE_DEFAULT, 8, 0, 0, (D3D11_TEXTURE_LAYOUT)layout};
            line.add(third->CreateTexture2D1(&d, nullptr, nullptr));
            d.Usage = D3D11_USAGE_STAGING, d.BindFlags = 0, d.CPUAccessFlags = 0x20000;
            line.add(third->CreateTexture2D1(&d, nullptr, nullptr));
        }
    }
    third->Release(), context->Release(), device->Release();
}
