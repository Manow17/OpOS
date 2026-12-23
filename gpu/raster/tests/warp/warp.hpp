// Direct3D 11 on WARP, off the screen: what the recordings of opos-raster are made with.
// It opens no window and never uses the PC's card.
#pragma once
#include <windows.h>
#include <d3d11_1.h>
#include <d3dcompiler.h>
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <string>
#include <vector>

#define OK(x) do { HRESULT h_ = (x); if (FAILED(h_)) { printf("failed %08lx: %s (%d)\n", (unsigned long)h_, #x, __LINE__); exit(1); } } while (0)

typedef unsigned u32;
struct F4 { float x, y, z, w; };
union Word { float f; u32 u; int i; };
struct Texel { Word c[4]; };

static ID3D11Device *dev;
static ID3D11Device1 *dev1;
static ID3D11DeviceContext *ctx;

static void open_warp() {
    D3D_FEATURE_LEVEL want[] = {D3D_FEATURE_LEVEL_11_1}, got;
    OK(D3D11CreateDevice(0, D3D_DRIVER_TYPE_WARP, 0, 0, want, 1, D3D11_SDK_VERSION, &dev, &got, &ctx));
    OK(dev->QueryInterface(__uuidof(ID3D11Device1), (void **)&dev1));
}
static ID3DBlob *compile(const std::string &s, const char *entry, const char *profile) {
    ID3DBlob *b = 0, *e = 0;
    if (FAILED(D3DCompile(s.c_str(), s.size(), 0, 0, 0, entry, profile, D3DCOMPILE_IEEE_STRICTNESS, 0, &b, &e))) {
        printf("%s\n%s\n", s.c_str(), e ? (char *)e->GetBufferPointer() : "?");
        exit(1);
    }
    return b;
}
static ID3D11Buffer *buffer(const void *data, size_t size, u32 bind, u32 misc = 0, u32 stride = 0) {
    D3D11_BUFFER_DESC d = {(UINT)size, D3D11_USAGE_DEFAULT, bind, 0, misc, stride};
    D3D11_SUBRESOURCE_DATA s = {data, 0, 0};
    ID3D11Buffer *b;
    OK(dev->CreateBuffer(&d, data ? &s : 0, &b));
    return b;
}

// A target of any format, read back sample by sample through a compute shader.
struct Target {
    ID3D11Texture2D *t; DXGI_FORMAT f; u32 w, h, n, layers;
    ID3D11RenderTargetView *rtv; ID3D11DepthStencilView *dsv; ID3D11ShaderResourceView *srv, *stencil;
};
static Target target(u32 w, u32 h, u32 n, DXGI_FORMAT f, u32 layers = 1) {
    Target r = {0, f, w, h, n, layers, 0, 0, 0, 0};
    DXGI_FORMAT tf = f, df = DXGI_FORMAT_UNKNOWN, sf = f, xf = DXGI_FORMAT_UNKNOWN;
    if (f == DXGI_FORMAT_D32_FLOAT) { tf = DXGI_FORMAT_R32_TYPELESS; df = f; sf = DXGI_FORMAT_R32_FLOAT; }
    if (f == DXGI_FORMAT_D16_UNORM) { tf = DXGI_FORMAT_R16_TYPELESS; df = f; sf = DXGI_FORMAT_R16_UNORM; }
    if (f == DXGI_FORMAT_D24_UNORM_S8_UINT) { tf = DXGI_FORMAT_R24G8_TYPELESS; df = f; sf = DXGI_FORMAT_R24_UNORM_X8_TYPELESS; xf = DXGI_FORMAT_X24_TYPELESS_G8_UINT; }
    if (f == DXGI_FORMAT_D32_FLOAT_S8X24_UINT) { tf = DXGI_FORMAT_R32G8X24_TYPELESS; df = f; sf = DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS; xf = DXGI_FORMAT_X32_TYPELESS_G8X24_UINT; }
    D3D11_TEXTURE2D_DESC d = {w, h, 1, layers, tf, {n, 0}, D3D11_USAGE_DEFAULT, (UINT)(D3D11_BIND_SHADER_RESOURCE | (df ? D3D11_BIND_DEPTH_STENCIL : D3D11_BIND_RENDER_TARGET)), 0, 0};
    OK(dev->CreateTexture2D(&d, 0, &r.t));
    if (df) {
        D3D11_DEPTH_STENCIL_VIEW_DESC v = {}; v.Format = df;
        v.ViewDimension = n > 1 ? D3D11_DSV_DIMENSION_TEXTURE2DMSARRAY : D3D11_DSV_DIMENSION_TEXTURE2DARRAY;
        if (n > 1) v.Texture2DMSArray.ArraySize = layers; else v.Texture2DArray.ArraySize = layers;
        OK(dev->CreateDepthStencilView(r.t, &v, &r.dsv));
    } else {
        D3D11_RENDER_TARGET_VIEW_DESC v = {}; v.Format = f;
        v.ViewDimension = n > 1 ? D3D11_RTV_DIMENSION_TEXTURE2DMSARRAY : D3D11_RTV_DIMENSION_TEXTURE2DARRAY;
        if (n > 1) v.Texture2DMSArray.ArraySize = layers; else v.Texture2DArray.ArraySize = layers;
        OK(dev->CreateRenderTargetView(r.t, &v, &r.rtv));
    }
    for (int k = 0; k < (xf ? 2 : 1); k++) {
        D3D11_SHADER_RESOURCE_VIEW_DESC v = {}; v.Format = k ? xf : sf;
        v.ViewDimension = n > 1 ? D3D11_SRV_DIMENSION_TEXTURE2DMSARRAY : D3D11_SRV_DIMENSION_TEXTURE2DARRAY;
        if (n > 1) v.Texture2DMSArray.ArraySize = layers; else { v.Texture2DArray.MipLevels = 1; v.Texture2DArray.ArraySize = layers; }
        OK(dev->CreateShaderResourceView(r.t, &v, k ? &r.stencil : &r.srv));
    }
    return r;
}
static void release(Target &t) {
    if (t.rtv) t.rtv->Release();
    if (t.dsv) t.dsv->Release();
    if (t.srv) t.srv->Release();
    if (t.stencil) t.stencil->Release();
    t.t->Release();
}
static void unbind() {
    ID3D11RenderTargetView *none[8] = {};
    ctx->OMSetRenderTargets(8, none, 0);
}
// kind: 'f', 'u' or 'i'. Order: layer, y, x, sample.
static std::vector<Texel> read_back(const Target &t, char kind = 'f', bool stencil = false) {
    static ID3D11ComputeShader *cs[2][3];
    const char *ty = kind == 'f' ? "float4" : kind == 'u' ? "uint4" : "int4";
    int k = kind == 'f' ? 0 : kind == 'u' ? 1 : 2, m = t.n > 1;
    if (!cs[m][k]) {
        std::string s = std::string(m ? "Texture2DMSArray<" : "Texture2DArray<") + ty + "> t; RWStructuredBuffer<uint4> o; cbuffer c{uint w,h,n,l;};\n"
            "[numthreads(8,8,1)] void main(uint3 i:SV_DispatchThreadID){ if(i.x>=w||i.y>=h) return; uint b=((i.z*h+i.y)*w+i.x)*n;"
            "for(uint s=0;s<n;s++) o[b+s]=" + (kind == 'f' ? "asuint" : "uint4") + "(" + (m ? "t.Load(i,s)" : "t.Load(uint4(i,0))") + ");}";
        ID3DBlob *b = compile(s, "main", "cs_5_0");
        OK(dev->CreateComputeShader(b->GetBufferPointer(), b->GetBufferSize(), 0, &cs[m][k]));
        b->Release();
    }
    unbind();
    u32 c[4] = {t.w, t.h, t.n, t.layers};
    size_t count = (size_t)t.w * t.h * t.n * t.layers;
    ID3D11Buffer *cb = buffer(c, 16, D3D11_BIND_CONSTANT_BUFFER);
    ID3D11Buffer *out = buffer(0, count * 16, D3D11_BIND_UNORDERED_ACCESS, D3D11_RESOURCE_MISC_BUFFER_STRUCTURED, 16);
    ID3D11UnorderedAccessView *u, *nu = 0;
    OK(dev->CreateUnorderedAccessView(out, 0, &u));
    ID3D11ShaderResourceView *ns = 0, *sv = stencil ? t.stencil : t.srv;
    ctx->CSSetShader(cs[m][k], 0, 0); ctx->CSSetConstantBuffers(0, 1, &cb); ctx->CSSetShaderResources(0, 1, &sv);
    ctx->CSSetUnorderedAccessViews(0, 1, &u, 0);
    ctx->Dispatch((t.w + 7) / 8, (t.h + 7) / 8, t.layers);
    ctx->CSSetUnorderedAccessViews(0, 1, &nu, 0); ctx->CSSetShaderResources(0, 1, &ns);
    D3D11_BUFFER_DESC d = {(UINT)(count * 16), D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ, 0, 0};
    ID3D11Buffer *st;
    OK(dev->CreateBuffer(&d, 0, &st));
    ctx->CopyResource(st, out);
    D3D11_MAPPED_SUBRESOURCE map;
    OK(ctx->Map(st, 0, D3D11_MAP_READ, 0, &map));
    std::vector<Texel> r(count);
    memcpy(r.data(), map.pData, count * 16);
    ctx->Unmap(st, 0);
    st->Release(); u->Release(); out->Release(); cb->Release();
    return r;
}

// Vertices: position, then four floats, then four more.
struct Vertex { F4 pos, a, b; };
struct Pipe { ID3D11VertexShader *vs; ID3D11PixelShader *ps; ID3D11InputLayout *il; };
static const char *STRUCTS =
    "struct I{float4 p:P;float4 a:A;float4 b:B;uint v:SV_VertexID;uint i:SV_InstanceID;};\n";
static Pipe pipe(const std::string &source, bool pixel = true) {
    std::string s = STRUCTS + source;
    Pipe r = {};
    ID3DBlob *v = compile(s, "vs", "vs_5_0");
    OK(dev->CreateVertexShader(v->GetBufferPointer(), v->GetBufferSize(), 0, &r.vs));
    D3D11_INPUT_ELEMENT_DESC e[3] = {{"P", 0, DXGI_FORMAT_R32G32B32A32_FLOAT, 0, 0, D3D11_INPUT_PER_VERTEX_DATA, 0},
                                     {"A", 0, DXGI_FORMAT_R32G32B32A32_FLOAT, 0, 16, D3D11_INPUT_PER_VERTEX_DATA, 0},
                                     {"B", 0, DXGI_FORMAT_R32G32B32A32_FLOAT, 0, 32, D3D11_INPUT_PER_VERTEX_DATA, 0}};
    OK(dev->CreateInputLayout(e, 3, v->GetBufferPointer(), v->GetBufferSize(), &r.il));
    if (pixel) {
        ID3DBlob *p = compile(s, "ps", "ps_5_0");
        OK(dev->CreatePixelShader(p->GetBufferPointer(), p->GetBufferSize(), 0, &r.ps));
        p->Release();
    }
    v->Release();
    return r;
}
static void use(const Pipe &p) {
    ctx->IASetInputLayout(p.il); ctx->VSSetShader(p.vs, 0, 0); ctx->PSSetShader(p.ps, 0, 0);
}
static ID3D11Buffer *vertices(const std::vector<Vertex> &v) {
    ID3D11Buffer *b = buffer(v.data(), v.size() * sizeof(Vertex), D3D11_BIND_VERTEX_BUFFER);
    UINT stride = sizeof(Vertex), zero = 0;
    ctx->IASetVertexBuffers(0, 1, &b, &stride, &zero);
    return b;
}
static D3D11_RASTERIZER_DESC raster_desc() {
    D3D11_RASTERIZER_DESC d = {};
    d.FillMode = D3D11_FILL_SOLID; d.CullMode = D3D11_CULL_NONE; d.DepthClipEnable = TRUE;
    return d;
}
static void raster(const D3D11_RASTERIZER_DESC &d) {
    ID3D11RasterizerState *s;
    OK(dev->CreateRasterizerState(&d, &s));
    ctx->RSSetState(s); s->Release();
}
static void viewport(float x, float y, float w, float h, float n = 0, float f = 1) {
    D3D11_VIEWPORT v = {x, y, w, h, n, f};
    ctx->RSSetViewports(1, &v);
}
static void clear(const Target &t, float r = 0, float g = 0, float b = 0, float a = 0) {
    float c[4] = {r, g, b, a};
    if (t.rtv) ctx->ClearRenderTargetView(t.rtv, c);
    if (t.dsv) ctx->ClearDepthStencilView(t.dsv, 3, r, (UINT8)g);
}
// A corner given in pixels of a w x h viewport at 0, 0.
static F4 at(float x, float y, float w, float h, float z = 0.5f, float rw = 1) {
    F4 p = {(x / w * 2 - 1) * rw, (1 - y / h * 2) * rw, z * rw, rw};
    return p;
}
