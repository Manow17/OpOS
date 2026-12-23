// Records what WARP makes of random blend states, depth and stencil states
// and perspective triangles:
//   g++ -O1 -static -o states states.cpp -ld3d11 -ld3dcompiler_47 -ldxguid
//   states states.bin
// `tests/states.rs` reads each state with its picture, draws the same and
// compares.
#include "warp.hpp"

static uint64_t seed = 0x2545f4914f6cdd1dull;
static uint32_t next() {
    seed ^= seed >> 12; seed ^= seed << 25; seed ^= seed >> 27;
    return (uint32_t)((seed * 2685821657736338717ull) >> 32);
}
static uint32_t below(uint32_t n) { return next() % n; }
static float unit() { return below(1025) / 1024.0f; }

static const int S = 8;
static FILE *out;
static void bytes(const std::vector<Texel> &p, int channels) { // as 8-bit colours
    for (auto &t : p) for (int c = 0; c < channels; c++) fputc((int)(t.c[c].f * 255 + 0.5f), out);
}
static void words(const std::vector<Texel> &p, int channels) {
    for (auto &t : p) fwrite(t.c, 4, channels, out);
}
static ID3D11Buffer *constants(const void *v, size_t n) {
    ID3D11Buffer *b = buffer(v, n, D3D11_BIND_CONSTANT_BUFFER);
    ctx->PSSetConstantBuffers(0, 1, &b);
    return b;
}
// A triangle over the whole target.
static std::vector<Vertex> cover(float z = 0.5f) {
    return {{{-1, 1, z, 1}, {}, {}}, {{3, 1, z, 1}, {}, {}}, {{-1, -3, z, 1}, {}, {}}};
}

int main(int argc, char **argv) {
    out = fopen(argc > 1 ? argv[1] : "states.bin", "wb");
    open_warp();
    raster(raster_desc());
    ctx->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
    viewport(0, 0, S, S);

    // Blending: every pixel and state has colours of its own, some outside 0..1.
    Pipe paint = pipe("cbuffer C{uint4 k;}; struct O{float4 a:SV_Target0;float4 b:SV_Target1;};"
        "float4 colour(uint2 p,uint n){uint4 v=(p.x*uint4(7,11,13,17)+p.y*uint4(19,23,29,31)+n*uint4(37,41,43,47)+n*n)%49;return (float4(v)-8)/32;}"
        "float4 vs(I i):SV_Position{return i.p;} O ps(float4 p:SV_Position){O o;o.a=colour(uint2(p.xy),k.x);o.b=colour(uint2(p.xy),k.x+100);return o;}");
    use(paint);
    ID3D11Buffer *whole = vertices(cover());
    DXGI_FORMAT formats[2] = {DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R32G32B32A32_FLOAT};
    static const D3D11_BLEND factors[17] = {D3D11_BLEND_ZERO, D3D11_BLEND_ONE, D3D11_BLEND_SRC_COLOR, D3D11_BLEND_INV_SRC_COLOR, D3D11_BLEND_SRC_ALPHA, D3D11_BLEND_INV_SRC_ALPHA,
        D3D11_BLEND_DEST_COLOR, D3D11_BLEND_INV_DEST_COLOR, D3D11_BLEND_DEST_ALPHA, D3D11_BLEND_INV_DEST_ALPHA, D3D11_BLEND_SRC_ALPHA_SAT, D3D11_BLEND_BLEND_FACTOR, D3D11_BLEND_INV_BLEND_FACTOR,
        D3D11_BLEND_SRC1_COLOR, D3D11_BLEND_INV_SRC1_COLOR, D3D11_BLEND_SRC1_ALPHA, D3D11_BLEND_INV_SRC1_ALPHA};
    static const D3D11_BLEND alphas[10] = {D3D11_BLEND_ZERO, D3D11_BLEND_ONE, D3D11_BLEND_SRC_ALPHA, D3D11_BLEND_INV_SRC_ALPHA, D3D11_BLEND_DEST_ALPHA, D3D11_BLEND_INV_DEST_ALPHA,
        D3D11_BLEND_SRC_ALPHA_SAT, D3D11_BLEND_BLEND_FACTOR, D3D11_BLEND_SRC1_ALPHA, D3D11_BLEND_INV_SRC1_ALPHA};
    for (int f = 0; f < 2; f++) for (u32 i = 0; i < (f ? 60u : 300u); i++) {
        D3D11_BLEND_DESC d = {};
        ID3D11BlendState *b = 0;
        float k[4]; for (float &v : k) v = unit() * 1.5f - 0.25f;
        unsigned char n[7];
        while (!b) { // Direct3D refuses some mixtures
            for (int j = 0; j < 7; j++) n[j] = (unsigned char)below(j == 6 ? 16 : j == 2 || j == 5 ? 5 : j < 2 ? 17 : 10);
            if (below(4)) n[6] = 15;
            auto &r = d.RenderTarget[0];
            r.BlendEnable = TRUE;
            r.SrcBlend = factors[n[0]]; r.DestBlend = factors[n[1]]; r.BlendOp = (D3D11_BLEND_OP)(1 + n[2]);
            r.SrcBlendAlpha = alphas[n[3]]; r.DestBlendAlpha = alphas[n[4]]; r.BlendOpAlpha = (D3D11_BLEND_OP)(1 + n[5]);
            r.RenderTargetWriteMask = n[6];
            if (FAILED(dev->CreateBlendState(&d, &b))) b = 0;
        }
        fwrite(n, 1, 7, out); fwrite(k, 4, 4, out);
        Target t = target(S, S, 1, formats[f]);
        ctx->OMSetRenderTargets(1, &t.rtv, 0);
        u32 c[4] = {i * 2}; ID3D11Buffer *cb = constants(c, 16);
        ctx->OMSetBlendState(0, k, ~0u); ctx->Draw(3, 0); cb->Release();
        c[0] = i * 2 + 1; cb = constants(c, 16);
        ctx->OMSetBlendState(b, k, ~0u); ctx->Draw(3, 0); cb->Release();
        if (f) words(read_back(t), 4); else bytes(read_back(t), 4);
        release(t); b->Release();
        ctx->OMSetBlendState(0, k, ~0u);
    }
    whole->Release();

    // Depth and stencil: four draws of tilted triangles, each with a state of its own.
    Pipe flat = pipe("float4 vs(I i):SV_Position{return i.p;} float4 ps():SV_Target{return 1;}", false);
    use(flat);
    DXGI_FORMAT depths[2] = {DXGI_FORMAT_D24_UNORM_S8_UINT, DXGI_FORMAT_D32_FLOAT_S8X24_UINT};
    for (int f = 0; f < 2; f++) for (int i = 0; i < 150; i++) {
        Target t = target(S, S, 1, depths[f]);
        u32 first = below(256);
        clear(t, 0.5f, (float)first); fputc((int)first, out);
        ctx->OMSetRenderTargets(0, 0, t.dsv);
        for (int turn = 0; turn < 4; turn++) {
            unsigned char n[15]; // enable, write, func, stencil, masks, front, back, reference, turned
            for (int j = 0; j < 15; j++) n[j] = (unsigned char)below(8);
            n[4] = below(3) ? 255 : (unsigned char)below(256); n[5] = below(3) ? 255 : (unsigned char)below(256); n[14] = (unsigned char)below(256);
            int turned = below(2);
            D3D11_DEPTH_STENCIL_DESC d = {};
            d.DepthEnable = n[0] != 0; d.DepthWriteMask = n[1] > 1 ? D3D11_DEPTH_WRITE_MASK_ALL : D3D11_DEPTH_WRITE_MASK_ZERO; d.DepthFunc = (D3D11_COMPARISON_FUNC)(1 + n[2]);
            d.StencilEnable = n[3] != 0; d.StencilReadMask = n[4]; d.StencilWriteMask = n[5];
            int j = 6;
            for (auto *s : {&d.FrontFace, &d.BackFace}) {
                s->StencilFailOp = (D3D11_STENCIL_OP)(1 + n[j++]); s->StencilDepthFailOp = (D3D11_STENCIL_OP)(1 + n[j++]); s->StencilPassOp = (D3D11_STENCIL_OP)(1 + n[j++]);
                s->StencilFunc = (D3D11_COMPARISON_FUNC)(1 + n[j++]);
            }
            ID3D11DepthStencilState *s; OK(dev->CreateDepthStencilState(&d, &s));
            ctx->OMSetDepthStencilState(s, n[14]); s->Release();
            std::vector<Vertex> v = cover();
            for (auto &q : v) q.pos.z = below(3) ? unit() : 0.5f;
            fwrite(n, 1, 15, out); fputc(turned, out);
            for (auto &q : v) fwrite(&q.pos.z, 4, 1, out);
            if (turned) std::swap(v[1], v[2]);
            ID3D11Buffer *b = vertices(v); ctx->Draw(3, 0); b->Release();
        }
        std::vector<Texel> z = read_back(t), s = read_back(t, 'u', true);
        ctx->OMSetDepthStencilState(0, 0);
        words(z, 1);
        for (auto &q : s) fputc((int)q.c[1].u, out);
        release(t);
    }

    // Perspective: triangles of many depths, a third of them through the near plane.
    Pipe persp = pipe("struct V{float4 p:SV_Position;float4 a:A;noperspective float4 b:B;}; V vs(I i){V o;o.p=i.p;o.a=i.a;o.b=i.b;return o;}"
        "struct O{float4 a:SV_Target0;float4 b:SV_Target1;}; O ps(V i){O o;o.a=float4(i.a.xyz,i.p.w);o.b=float4(i.b.xyz,i.p.z);return o;}");
    use(persp);
    for (int i = 0; i < 30; i++) {
        Target t = target(S * 2, S * 2, 1, DXGI_FORMAT_R32G32B32A32_FLOAT), q = target(S * 2, S * 2, 1, DXGI_FORMAT_R32G32B32A32_FLOAT);
        clear(t); clear(q);
        viewport(0, 0, S * 2, S * 2);
        ID3D11RenderTargetView *both[2] = {t.rtv, q.rtv};
        ctx->OMSetRenderTargets(2, both, 0);
        std::vector<Vertex> v;
        for (int k = 0; k < 3; k++) {
            Vertex c;
            float w = 0.5f + 8 * unit();
            c.pos = {(unit() * 2.5f - 1.25f) * w, (unit() * 2.5f - 1.25f) * w, unit() * w, w};
            if (i % 3 == 2 && k == 0) { c.pos.z = -unit(); c.pos.w = unit() - 0.5f; }
            c.a = {unit(), unit(), unit(), 0}; c.b = {unit(), unit(), unit(), 0};
            fwrite(&c, 4, 12, out);
            v.push_back(c);
        }
        ID3D11Buffer *b = vertices(v); ctx->Draw(3, 0); b->Release();
        words(read_back(t), 4); words(read_back(q), 4);
        release(t); release(q);
    }
    fclose(out);
}
