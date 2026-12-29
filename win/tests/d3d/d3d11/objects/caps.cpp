// Direct3D 11: CheckFeatureSupport, CheckFormatSupport and quality levels, at every feature level.
// waits: 114
#include "grid.h"

// What WARP has and we lack, for the reasons in ARCHITECTURE.md: tiles, min and
// max filters, conservative rasterization, ordered views; targets of three
// channels of 32 bits and of RGB9E5; 16-bit colours as vertices; video.
static bool lacks(UINT format) { return format == 68 || format == 69 || format == 89 || (format >= 100 && format <= 114); }
static UINT lacks_bits(UINT format) {
    const UINT target = D3D11_FORMAT_SUPPORT_RENDER_TARGET | D3D11_FORMAT_SUPPORT_MULTISAMPLE_RENDERTARGET | D3D11_FORMAT_SUPPORT_MULTISAMPLE_LOAD | D3D11_FORMAT_SUPPORT_BLENDABLE | D3D11_FORMAT_SUPPORT_MULTISAMPLE_RESOLVE | D3D11_FORMAT_SUPPORT_MIP_AUTOGEN;
    UINT bits = D3D11_FORMAT_SUPPORT_VIDEO_PROCESSOR_OUTPUT | D3D11_FORMAT_SUPPORT_VIDEO_PROCESSOR_INPUT | D3D11_FORMAT_SUPPORT_DECODER_OUTPUT | D3D11_FORMAT_SUPPORT_VIDEO_ENCODER;
    if (format >= 5 && format <= 8) bits |= target;
    if (format == 67) bits |= target | D3D11_FORMAT_SUPPORT_TYPED_UNORDERED_ACCESS_VIEW | D3D11_FORMAT_SUPPORT_DISPLAY;
    if (format == 85 || format == 86 || format == 115) bits |= D3D11_FORMAT_SUPPORT_IA_VERTEX_BUFFER;
    return bits;
}
static UINT lacks_2(UINT format) {
    if (format == 7 || format == 67) return ~0u; // no targets, so no logic and no storage
    return D3D11_FORMAT_SUPPORT2_TILED | D3D11_FORMAT_SUPPORT2_SHAREABLE | D3D11_FORMAT_SUPPORT2_MULTIPLANE_OVERLAY;
}

int main() {
    const D3D_FEATURE_LEVEL levels[] = {D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_9_3, D3D_FEATURE_LEVEL_9_2, D3D_FEATURE_LEVEL_9_1};
    for (D3D_FEATURE_LEVEL level : levels) {
        ID3D11Device *device = nullptr;
        need("D3D11CreateDevice", D3D11CreateDevice(nullptr, D3D_DRIVER_TYPE_WARP, nullptr, 0, &level, 1, D3D11_SDK_VERSION, &device, nullptr, nullptr));
        // Which sizes each question takes, and what is said.
        for (UINT feature = 0; feature < 26; feature++) {
            Line line("%x feature %2u:", level, feature);
            for (UINT size = 0; size <= 72; size++) {
                UINT words[20];
                memset(words, 0xcc, sizeof words);
                if (feature == 2 || feature == 3) words[0] = 28;
                const HRESULT code = device->CheckFeatureSupport((D3D11_FEATURE)feature, words, size);
                if (code == E_INVALIDARG) continue;
                char text[16];
                sprintf_s(text, " %u%c", size, grid::letter(code));
                for (char *t = text; *t; t++) line.add(*t);
                if (FAILED(code)) continue;
                for (UINT i = 0; i < size / 4; i++) {
                    // Tiles, min and max, ordered, conservative; shared with others.
                    const bool ours = !(feature == 10 && i < 2) && !(feature == 14 && (i == 2 || i == 3 || i == 4)) && !(feature == 3) && !(feature == 17) && !(feature == 5 && i == 13) && !(feature == 19) && !(feature == 20 && i == 1);
                    if (feature == 2 && i) words[i] &= ~lacks_bits(28);
                    sprintf_s(text, ours ? " %x" : " -", words[i]);
                    for (char *t = text; *t; t++) line.add(*t);
                }
            }
        }
        for (UINT f = 0; f < 134; f++) {
            if (lacks(f)) continue;
            UINT bits = 0xcccccccc;
            const HRESULT code = device->CheckFormatSupport((DXGI_FORMAT)f, &bits);
            D3D11_FEATURE_DATA_FORMAT_SUPPORT one = {(DXGI_FORMAT)f, 0xcccccccc};
            D3D11_FEATURE_DATA_FORMAT_SUPPORT2 two = {(DXGI_FORMAT)f, 0xcccccccc};
            const HRESULT code1 = device->CheckFeatureSupport(D3D11_FEATURE_FORMAT_SUPPORT, &one, sizeof one), code2 = device->CheckFeatureSupport(D3D11_FEATURE_FORMAT_SUPPORT2, &two, sizeof two);
            Line line("%x format %3u: %c %08x same %d, %c %c %05x levels ", level, f, grid::letter(code), bits & ~lacks_bits(f), one.OutFormatSupport == bits, grid::letter(code1), SUCCEEDED(code2) == !!two.OutFormatSupport2 && !(two.OutFormatSupport2 & ~lacks_2(f)) ? '.' : grid::letter(code2), two.OutFormatSupport2 & ~lacks_2(f));
            // 16 samples are WARP's alone.
            for (UINT n : {0u, 1u, 2u, 3u, 4u, 8u, 15u, 32u, 33u}) {
                UINT quality = 9;
                const HRESULT q = device->CheckMultisampleQualityLevels((DXGI_FORMAT)f, n, &quality);
                if ((lacks_bits(f) & D3D11_FORMAT_SUPPORT_RENDER_TARGET) && n > 1) continue;
                line.add(grid::letter(q)), line.add((char)('0' + quality));
            }
        }
        device->Release();
    }
    ID3D11Device *device = judge::eleven(nullptr);
    result("quality to nowhere", device->CheckMultisampleQualityLevels(DXGI_FORMAT_R8G8B8A8_UNORM, 4, nullptr));
    ID3D11Device2 *second = nullptr;
    need("ID3D11Device2", device->QueryInterface(&second));
    for (UINT flags = 0; flags < 4; flags++) {
        if (flags & D3D11_CHECK_MULTISAMPLE_QUALITY_LEVELS_TILED_RESOURCE) continue;
        UINT quality = 9;
        const HRESULT code = second->CheckMultisampleQualityLevels1(DXGI_FORMAT_R8G8B8A8_UNORM, 4, flags, &quality);
        say("levels1 with flags %u: %08lx %u", flags, code, quality);
    }
    second->Release(), device->Release();
}
