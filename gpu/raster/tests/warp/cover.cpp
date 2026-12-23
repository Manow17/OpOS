// Records which samples WARP covers for random triangles, lines and points:
//   g++ -O1 -static -o cover cover.cpp -ld3d11 -ld3dcompiler_47 -ldxguid
//   cover coverage.txt [masks.bin]
// Each shape has a tile of 32x32 pixels to itself. `tests/coverage.rs` draws
// the same shapes from the same seeds; the text holds a hash of every eight
// tiles, the second file every mask.
#include "warp.hpp"

static uint64_t seed;
static uint32_t next() { // xorshift64*
    seed ^= seed >> 12; seed ^= seed << 25; seed ^= seed >> 27;
    return (uint32_t)((seed * 2685821657736338717ull) >> 32);
}
static int between(int a, int b) { return a + (int)(next() % (uint32_t)(b - a + 1)); }
static const int SIDE = 32, TILES = 16, FULL = SIDE * 256;

// The corners of a shape in 1/256 pixel of its tile.
static void shape(int set, int c[3][2]) {
    for (int i = 0; i < 3; i++) for (int k = 0; k < 2; k++) c[i][k] = between(0, FULL);
    if (set == 1) { // small
        for (int k = 0; k < 2; k++) { int m = between(1024, FULL - 1024); for (int i = 0; i < 3; i++) c[i][k] = m + between(-600, 600); }
    }
    if (set == 2) // corners on halves and quarters, where sides meet samples
        for (int i = 0; i < 3; i++) for (int k = 0; k < 2; k++) c[i][k] = c[i][k] / 64 * 64;
    if (set == 3) // across the border
        for (int i = 0; i < 3; i++) for (int k = 0; k < 2; k++) c[i][k] = between(-FULL, 2 * FULL);
    if (set == 8) // short lines, ends on 1/16
        for (int k = 0; k < 2; k++) { int m = between(1024, FULL - 1024); for (int i = 0; i < 3; i++) c[i][k] = (m + between(-600, 600)) / 16 * 16; }
    if (set == 5) // lines with ends on halves and quarters
        for (int i = 0; i < 3; i++) for (int k = 0; k < 2; k++) c[i][k] = c[i][k] / 64 * 64;
}

int main(int argc, char **argv) {
    FILE *text = fopen(argc > 1 ? argv[1] : "coverage.txt", "wb"), *bin = argc > 2 ? fopen(argv[2], "wb") : 0;
    open_warp();
    use(pipe("float4 vs(I i):SV_Position{return i.p;} float4 ps():SV_Target{return 1;}"));
    // 0-3 triangles, 4-5 lines, 6 points, 7 triangles as wires, 8 lines
    for (int set = 0; set < 9; set++) for (u32 n = 1; n <= 8; n *= 2) {
        D3D11_RASTERIZER_DESC d = raster_desc();
        d.MultisampleEnable = n > 1; d.ScissorEnable = TRUE;
        if (set == 7) d.FillMode = D3D11_FILL_WIREFRAME;
        raster(d);
        seed = 0x9e3779b97f4a7c15ull + set * 8 + n;
        Target t = target(SIDE * TILES, SIDE * TILES, n, DXGI_FORMAT_R8G8B8A8_UNORM);
        clear(t);
        std::vector<Vertex> v;
        for (int i = 0; i < TILES * TILES; i++) {
            int c[3][2];
            shape(set, c);
            for (int k = 0; k < 3; k++) { Vertex q = {at(c[k][0] / 256.0f, c[k][1] / 256.0f, SIDE, SIDE), {}, {}}; v.push_back(q); }
        }
        ID3D11Buffer *b = vertices(v);
        ctx->OMSetRenderTargets(1, &t.rtv, 0);
        ctx->IASetPrimitiveTopology(set == 6 ? D3D11_PRIMITIVE_TOPOLOGY_POINTLIST : set == 4 || set == 5 || set == 8 ? D3D11_PRIMITIVE_TOPOLOGY_LINELIST : D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        for (int i = 0; i < TILES * TILES; i++) {
            int x = i % TILES * SIDE, y = i / TILES * SIDE;
            viewport((float)x, (float)y, SIDE, SIDE);
            D3D11_RECT r = {x, y, x + SIDE, y + SIDE};
            ctx->RSSetScissorRects(1, &r);
            ctx->Draw(set == 6 ? 1 : set == 4 || set == 5 || set == 8 ? 2 : 3, i * 3);
        }
        std::vector<Texel> p = read_back(t);
        uint32_t hash = 2166136261u;
        fprintf(text, "%d %u", set, n);
        for (int i = 0; i < TILES * TILES; i++) {
            for (int y = 0; y < SIDE; y++) for (int x = 0; x < SIDE; x++) {
                unsigned char m = 0;
                for (u32 s = 0; s < n; s++) if (p[(size_t)((i / TILES * SIDE + y) * SIDE * TILES + i % TILES * SIDE + x) * n + s].c[3].u) m |= 1 << s;
                hash = (hash ^ m) * 16777619u;
                if (bin) fputc(m, bin);
            }
            if (i % 8 == 7) { fprintf(text, " %08x", hash); hash = 2166136261u; }
        }
        fprintf(text, "\n");
        b->Release(); release(t);
    }
    fclose(text);
    if (bin) fclose(bin);
}
