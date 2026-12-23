// Direct3D 11 on WARP, off the screen: what warp.cpp's recordings share.
#pragma once
#include <windows.h>
#include <d3d11_3.h>
#include <d3dcompiler.h>

#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <string>
#include <vector>

typedef std::vector<uint8_t> Bytes;

inline void need(HRESULT hr, const char *what) {
    if (FAILED(hr)) {
        fprintf(stderr, "%s: %08lx\n", what, hr);
        exit(1);
    }
}

// The same numbers as tests/record/mod.rs makes (splitmix64).
struct Random {
    uint64_t state;
    explicit Random(uint64_t seed) : state(seed) {}
    uint64_t next() {
        uint64_t z = state += 0x9e3779b97f4a7c15ull;
        z = (z ^ (z >> 30)) * 0xbf58476d1ce4e5b9ull;
        z = (z ^ (z >> 27)) * 0x94d049bb133111ebull;
        return z ^ (z >> 31);
    }
    uint32_t word() { return uint32_t(next() >> 32); }
    uint32_t below(uint32_t n) { return uint32_t((uint64_t(word()) * n) >> 32); }
    // From a to b in steps of 1/65536 of the way: exact in both languages.
    float between(float a, float b) { return a + (b - a) * (float(word() >> 16) / 65536.0f); }
};

inline uint64_t hash(const void *data, size_t size) { // FNV-1a over words
    const uint32_t *w = static_cast<const uint32_t *>(data);
    uint64_t h = 0xcbf29ce484222325ull;
    for (size_t i = 0; i < size / 4; i++) h = (h ^ w[i]) * 0x100000001b3ull;
    return h;
}

// To a half float, rounded towards zero.
inline uint16_t half(float f) {
    uint32_t b;
    memcpy(&b, &f, 4);
    uint32_t sign = b >> 16 & 0x8000, size = b & 0x7fffffff;
    int e = int(size >> 23) - 112;
    if (size > 0x7f800000) return uint16_t(sign | 0x7fff);
    if (size == 0x7f800000) return uint16_t(sign | 0x7c00);
    if (e >= 31) return uint16_t(sign | 0x7bff);
    if (e >= 1) return uint16_t(sign | uint32_t(e) << 10 | (size & 0x7fffff) >> 13);
    return uint16_t(sign | (14 - e < 25 ? ((size & 0x7fffff) | 0x800000) >> (14 - e) : 0));
}

struct Warp {
    ID3D11Device *device = nullptr;
    ID3D11Device3 *device3 = nullptr;
    ID3D11DeviceContext *context = nullptr;

    Warp() {
        D3D_FEATURE_LEVEL want = D3D_FEATURE_LEVEL_11_1, got;
        need(D3D11CreateDevice(nullptr, D3D_DRIVER_TYPE_WARP, nullptr, 0, &want, 1, D3D11_SDK_VERSION, &device, &got, &context), "device");
        device->QueryInterface(__uuidof(ID3D11Device3), reinterpret_cast<void **>(&device3));
    }
    ID3DBlob *compile(const std::string &text, const char *profile) {
        ID3DBlob *code = nullptr, *errors = nullptr;
        if (FAILED(D3DCompile(text.data(), text.size(), nullptr, nullptr, nullptr, "main", profile, D3DCOMPILE_IEEE_STRICTNESS, 0, &code, &errors))) {
            fprintf(stderr, "%s\n%s\n", text.c_str(), errors ? static_cast<char *>(errors->GetBufferPointer()) : "?");
            exit(1);
        }
        return code;
    }
    ID3D11ComputeShader *compute(const std::string &text) {
        ID3DBlob *code = compile(text, "cs_5_0");
        ID3D11ComputeShader *shader;
        need(device->CreateComputeShader(code->GetBufferPointer(), code->GetBufferSize(), nullptr, &shader), "compute shader");
        return shader;
    }
    // A structured buffer with its view for reading or for writing.
    ID3D11Buffer *buffer(const void *data, uint32_t count, uint32_t stride, UINT bind) {
        D3D11_BUFFER_DESC d = {count * stride, D3D11_USAGE_DEFAULT, bind, 0, D3D11_RESOURCE_MISC_BUFFER_STRUCTURED, stride};
        D3D11_SUBRESOURCE_DATA init = {data, 0, 0};
        ID3D11Buffer *b;
        need(device->CreateBuffer(&d, data ? &init : nullptr, &b), "buffer");
        return b;
    }
    ID3D11ShaderResourceView *input(const void *data, uint32_t count, uint32_t stride) {
        ID3D11Buffer *b = buffer(data, count, stride, D3D11_BIND_SHADER_RESOURCE);
        ID3D11ShaderResourceView *v;
        need(device->CreateShaderResourceView(b, nullptr, &v), "buffer view");
        b->Release();
        return v;
    }
    // Runs `shader` on groups x 1 x 1; it writes `count` items of `stride` bytes to u0.
    Bytes run(ID3D11ComputeShader *shader, uint32_t groups, uint32_t count, uint32_t stride, const std::vector<ID3D11ShaderResourceView *> &views, ID3D11SamplerState *sampler = nullptr) {
        ID3D11Buffer *b = buffer(nullptr, count, stride, D3D11_BIND_UNORDERED_ACCESS);
        ID3D11UnorderedAccessView *u, *none = nullptr;
        need(device->CreateUnorderedAccessView(b, nullptr, &u), "output view");
        context->CSSetShader(shader, nullptr, 0);
        context->CSSetShaderResources(0, UINT(views.size()), views.data());
        context->CSSetSamplers(0, 1, &sampler);
        context->CSSetUnorderedAccessViews(0, 1, &u, nullptr);
        context->Dispatch(groups, 1, 1);
        context->CSSetUnorderedAccessViews(0, 1, &none, nullptr);
        u->Release();
        D3D11_BUFFER_DESC d = {count * stride, D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ, 0, 0};
        ID3D11Buffer *s;
        need(device->CreateBuffer(&d, nullptr, &s), "staging buffer");
        context->CopyResource(s, b);
        D3D11_MAPPED_SUBRESOURCE m;
        need(context->Map(s, 0, D3D11_MAP_READ, 0, &m), "map");
        Bytes out(static_cast<uint8_t *>(m.pData), static_cast<uint8_t *>(m.pData) + count * stride);
        context->Unmap(s, 0);
        s->Release();
        b->Release();
        return out;
    }
    // The rows of a texture's first part, without the space between them.
    Bytes read(ID3D11Texture2D *from, uint32_t row, uint32_t rows) {
        D3D11_TEXTURE2D_DESC d;
        from->GetDesc(&d);
        d.Usage = D3D11_USAGE_STAGING;
        d.BindFlags = d.MiscFlags = 0;
        d.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
        ID3D11Texture2D *s;
        need(device->CreateTexture2D(&d, nullptr, &s), "staging texture");
        context->CopyResource(s, from);
        D3D11_MAPPED_SUBRESOURCE m;
        need(context->Map(s, 0, D3D11_MAP_READ, 0, &m), "map");
        Bytes out;
        for (uint32_t y = 0; y < rows; y++) {
            const uint8_t *p = static_cast<uint8_t *>(m.pData) + y * m.RowPitch;
            out.insert(out.end(), p, p + row);
        }
        context->Unmap(s, 0);
        s->Release();
        return out;
    }
    UINT support(DXGI_FORMAT f) {
        UINT s = 0;
        device->CheckFormatSupport(f, &s);
        return s;
    }
    UINT support2(DXGI_FORMAT f) {
        D3D11_FEATURE_DATA_FORMAT_SUPPORT2 d = {f, 0};
        device->CheckFeatureSupport(D3D11_FEATURE_FORMAT_SUPPORT2, &d, sizeof d);
        return d.OutFormatSupport2;
    }
};

// Named pieces of data one after another: name's length, name, data's length, data.
struct Record {
    FILE *file;
    explicit Record(const std::string &path) : file(fopen(path.c_str(), "wb")) {
        if (!file) {
            perror(path.c_str());
            exit(1);
        }
    }
    ~Record() { fclose(file); }
    void put(const std::string &name, const void *data, size_t size) {
        uint32_t n = uint32_t(name.size()), s = uint32_t(size);
        fwrite(&n, 4, 1, file);
        fwrite(name.data(), 1, n, file);
        fwrite(&s, 4, 1, file);
        fwrite(data, 1, s, file);
    }
};
