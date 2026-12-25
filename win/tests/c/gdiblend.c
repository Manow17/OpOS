/* AlphaBlend, TransparentBlt and GradientFill between memory DCs: every
   kind of alpha (constant, the source's own, both), sources and
   destinations of other depths, stretching, clipping, mirrored and turned
   destinations, gradients across, down and over triangles, and which calls
   are refused with which error. */
// libs: gdi32 msimg32
#include <windows.h>
#include <stdio.h>
#include <string.h>

#define W 40
#define H 12

typedef struct {
    HDC dc;
    HBITMAP bitmap, old;
    void *bits;
} Canvas;

static Canvas canvas(int w, int h, int bpp)
{
    struct {
        BITMAPINFOHEADER h;
        DWORD colors[256];
    } info;
    Canvas c;
    memset(&info, 0, sizeof info);
    info.h.biSize = sizeof info.h;
    info.h.biWidth = w;
    info.h.biHeight = -h;
    info.h.biPlanes = 1;
    info.h.biBitCount = (WORD)bpp;
    if (bpp <= 8)
        for (int i = 0; i < 256; i++)
            info.colors[i] = (DWORD)i * 0x010101;
    c.dc = CreateCompatibleDC(NULL);
    c.bitmap = CreateDIBSection(c.dc, (BITMAPINFO *)&info, DIB_RGB_COLORS, &c.bits, NULL, 0);
    c.old = (HBITMAP)SelectObject(c.dc, c.bitmap);
    return c;
}

static void release(Canvas *c)
{
    SelectObject(c->dc, c->old);
    DeleteObject(c->bitmap);
    DeleteDC(c->dc);
}

/* A number that depends on every pixel. */
static DWORD sum(const DWORD *p, int n)
{
    DWORD h = 2166136261u;
    GdiFlush();
    for (int i = 0; i < n; i++)
        h = (h ^ p[i]) * 16777619u;
    return h;
}

static void row(const char *what, int ok, DWORD error, const DWORD *p, int n)
{
    GdiFlush();
    printf("%s: %d error %lu ", what, ok, error);
    for (int i = 0; i < n; i++)
        printf(" %lx", p[i]);
    printf("\n");
}

static void fill(Canvas *c, DWORD v)
{
    for (int i = 0; i < W * H; i++)
        ((DWORD *)c->bits)[i] = v;
}

static BLENDFUNCTION with(int constant, int format)
{
    BLENDFUNCTION f;
    f.BlendOp = AC_SRC_OVER;
    f.BlendFlags = 0;
    f.SourceConstantAlpha = (BYTE)constant;
    f.AlphaFormat = (BYTE)format;
    return f;
}

/* Every source value over every destination value, for some alphas. */
static void blend_values(void)
{
    Canvas s = canvas(256, 256, 32), d = canvas(256, 256, 32);
    DWORD *sp = (DWORD *)s.bits, *dp = (DWORD *)d.bits;
    static const int constants[] = {0, 1, 77, 128, 200, 254, 255};
    for (int k = 0; k < 7; k++)
        for (int format = 0; format <= 1; format++) {
            for (int y = 0; y < 256; y++)
                for (int x = 0; x < 256; x++) {
                    /* Colours above their alpha too. */
                    sp[y * 256 + x] = (DWORD)y << 24 | (DWORD)x << 16 | (DWORD)(x * y / 255) << 8 | (DWORD)(255 - x);
                    dp[y * 256 + x] = (DWORD)(255 - y) << 24 | (DWORD)y << 16 | (DWORD)x << 8 | (DWORD)(x ^ y);
                }
            int ok = AlphaBlend(d.dc, 0, 0, 256, 256, s.dc, 0, 0, 256, 256, with(constants[k], format));
            printf("constant %d format %d: %d %08lx  %08lx %08lx %08lx\n", constants[k], format, ok, sum(dp, 65536), dp[100 * 256 + 50], dp[200 * 256 + 250], dp[255 * 256 + 9]);
        }
    release(&s);
    release(&d);
}

static void blend_shapes(void)
{
    Canvas s = canvas(W, H, 32), d = canvas(W, H, 32);
    DWORD *sp = (DWORD *)s.bits, *dp = (DWORD *)d.bits;
    BOOL ok;
    DWORD e;
    for (int i = 0; i < W * H; i++)
        sp[i] = 0xFF000000u | (DWORD)(i % W * 6) << 16 | (DWORD)(i / W * 20);
#define CASE(what, call, at)                      \
    fill(&d, 0x00808080);                         \
    SetLastError(0);                              \
    ok = call;                                    \
    e = GetLastError();                           \
    row(what, ok, e, dp + (at), 12);              \
    printf("  %08lx\n", sum(dp, W * H))
    CASE("half", AlphaBlend(d.dc, 2, 1, 8, 4, s.dc, 1, 1, 8, 4, with(128, 0)), W);
    CASE("wider", AlphaBlend(d.dc, 2, 1, 9, 3, s.dc, 1, 1, 4, 5, with(255, 1)), W);
    CASE("narrower", AlphaBlend(d.dc, 2, 1, 5, 3, s.dc, 1, 1, 14, 5, with(255, 1)), W);
    CASE("left of the bitmap", AlphaBlend(d.dc, -3, -1, 8, 4, s.dc, 1, 1, 8, 4, with(255, 1)), 0);
    CASE("no size", AlphaBlend(d.dc, 2, 1, 0, 4, s.dc, 1, 1, 8, 4, with(255, 1)), W);
    CASE("negative", AlphaBlend(d.dc, 2, 1, -8, 4, s.dc, 1, 1, 8, 4, with(255, 1)), W);
    CASE("source outside", AlphaBlend(d.dc, 2, 1, 8, 4, s.dc, W - 4, 1, 8, 4, with(255, 1)), W);
    CASE("overlap", AlphaBlend(d.dc, 2, 1, 8, 4, d.dc, 5, 3, 8, 4, with(128, 0)), W);
    CASE("same bitmap", AlphaBlend(d.dc, 2, 1, 4, 4, d.dc, 20, 3, 4, 4, with(128, 0)), W);
    CASE("format 2", AlphaBlend(d.dc, 2, 1, 8, 4, s.dc, 1, 1, 8, 4, with(128, 2)), W);
    CASE("no destination", AlphaBlend(NULL, 2, 1, 8, 4, s.dc, 1, 1, 8, 4, with(128, 0)), W);
    CASE("no source", AlphaBlend(d.dc, 2, 1, 8, 4, NULL, 1, 1, 8, 4, with(128, 0)), W);
    CASE("transparent", TransparentBlt(d.dc, 2, 1, 8, 4, s.dc, 1, 1, 8, 4, RGB(18, 0, 20)), W);
    CASE("transparent wider", TransparentBlt(d.dc, 2, 1, 11, 4, s.dc, 1, 1, 4, 4, RGB(18, 0, 20)), W);
    CASE("transparent top byte", TransparentBlt(d.dc, 2, 1, 8, 4, s.dc, 1, 1, 8, 4, 0xFF000000u | RGB(18, 0, 20)), W);
    CASE("transparent negative", TransparentBlt(d.dc, 2, 1, -8, 4, s.dc, 1, 1, 8, 4, 0), W);
    CASE("transparent outside", TransparentBlt(d.dc, 2, 1, 8, 4, s.dc, -1, 1, 8, 4, 0), W);
    CASE("transparent overlap", TransparentBlt(d.dc, 2, 1, 8, 4, d.dc, 5, 3, 8, 4, 0), W);
    CASE("transparent no destination", TransparentBlt(NULL, 2, 1, 8, 4, s.dc, 1, 1, 8, 4, 0), W);

    HRGN clip = CreateRectRgn(3, 0, 6, 3);
    SelectClipRgn(d.dc, clip);
    CASE("clipped", AlphaBlend(d.dc, 2, 1, 8, 4, s.dc, 1, 1, 8, 4, with(255, 1)), W);
    CASE("transparent clipped", TransparentBlt(d.dc, 2, 1, 8, 4, s.dc, 1, 1, 8, 4, RGB(18, 0, 20)), W);
    SelectClipRgn(d.dc, NULL);
    DeleteObject(clip);

    XFORM mirror = {-1, 0, 0, 1, 12, 0}, turn = {0, 1, -1, 0, 9, 0}, twice = {2, 0, 0, 2, 0, 0};
    SetGraphicsMode(d.dc, GM_ADVANCED);
    SetWorldTransform(d.dc, &mirror);
    CASE("mirrored", AlphaBlend(d.dc, 2, 1, 8, 4, s.dc, 1, 1, 8, 4, with(255, 1)), W);
    SetWorldTransform(d.dc, &twice);
    CASE("doubled", AlphaBlend(d.dc, 1, 1, 5, 4, s.dc, 1, 1, 5, 4, with(255, 1)), 2 * W);
    SetWorldTransform(d.dc, &turn);
    CASE("turned", AlphaBlend(d.dc, 1, 1, 5, 4, s.dc, 1, 1, 5, 4, with(255, 1)), 2 * W);
    /* (Mirrored, Windows compares the top byte too.) */
    for (int i = 0; i < W * H; i++)
        sp[i] &= 0xFFFFFF;
    SetWorldTransform(d.dc, &mirror);
    CASE("transparent mirrored", TransparentBlt(d.dc, 2, 1, 8, 4, s.dc, 1, 1, 8, 4, RGB(18, 0, 20)), W);
#undef CASE
    release(&s);
    release(&d);
}

/* Sources and destinations of other depths. */
static void blend_depths(void)
{
    static const int depths[] = {1, 8, 16, 24};
    Canvas d = canvas(W, H, 32);
    for (int k = 0; k < 4; k++) {
        char name[40];
        Canvas s = canvas(W, H, depths[k]);
        DWORD e;
        int ok;
        for (int i = 0; i < 16; i++)
            SetPixelV(s.dc, i, 0, RGB(i * 16, 255 - i * 8, i & 1 ? 200 : 10));
        fill(&d, 0x40102030);
        SetLastError(0);
        ok = AlphaBlend(d.dc, 0, 0, 12, 1, s.dc, 0, 0, 12, 1, with(100, 0));
        e = GetLastError();
        sprintf(name, "from %d", depths[k]);
        row(name, ok, e, (DWORD *)d.bits, 12);
        SetLastError(0);
        ok = AlphaBlend(d.dc, 0, 0, 12, 1, s.dc, 0, 0, 12, 1, with(100, 1));
        e = GetLastError();
        sprintf(name, "from %d with alpha", depths[k]);
        row(name, ok, e, (DWORD *)d.bits, 1);
        fill(&d, 0x40102030);
        ok = TransparentBlt(d.dc, 0, 0, 12, 1, s.dc, 0, 0, 12, 1, GetPixel(s.dc, 5, 0));
        sprintf(name, "transparent from %d", depths[k]);
        row(name, ok, 0, (DWORD *)d.bits, 12);
        release(&s);
        if (depths[k] < 16)
            continue;
        /* Into it. */
        s = canvas(W, H, depths[k]);
        PatBlt(s.dc, 0, 0, W, H, WHITENESS);
        for (int i = 0; i < 12; i++)
            ((DWORD *)d.bits)[i] = (DWORD)i * 0x16111315u;
        ok = AlphaBlend(s.dc, 0, 0, 12, 1, d.dc, 0, 0, 12, 1, with(180, 1));
        printf("into %d: %d", depths[k], ok);
        for (int i = 0; i < 12; i++)
            printf(" %06lx", GetPixel(s.dc, i, 0));
        printf("\n");
        release(&s);
    }
    release(&d);
}

static void gradients(void)
{
    Canvas d = canvas(W, H, 32);
    DWORD *p = (DWORD *)d.bits;
    TRIVERTEX v[4] = {
        {3, 1, 0xFF00, 0x0000, 0x1234, 0x0000},
        {30, 9, 0x0000, 0xFF00, 0x8000, 0xFF00},
        {26, 1, 0x4000, 0xC000, 0x0000, 0x0000},
        {-5, 11, 0x0000, 0x0000, 0xFF00, 0x8000},
    };
    GRADIENT_RECT forward = {0, 1}, back = {1, 0}, beyond = {0, 3}, bad = {0, 9};
    GRADIENT_TRIANGLE triangle = {0, 1, 2};
    int ok;
    DWORD e;
#define CASE(what, call, at)          \
    fill(&d, 0);                      \
    SetLastError(0);                  \
    ok = call;                        \
    e = GetLastError();               \
    row(what, ok, e, p + (at), 10);   \
    printf("  %08lx\n", sum(p, W * H))
    CASE("across", GradientFill(d.dc, v, 4, &forward, 1, GRADIENT_FILL_RECT_H), 2 * W);
    CASE("across backwards", GradientFill(d.dc, v, 4, &back, 1, GRADIENT_FILL_RECT_H), 2 * W);
    CASE("down", GradientFill(d.dc, v, 4, &forward, 1, GRADIENT_FILL_RECT_V), 2 * W);
    CASE("over the edge", GradientFill(d.dc, v, 4, &beyond, 1, GRADIENT_FILL_RECT_H), 2 * W);
    CASE("triangle", GradientFill(d.dc, v, 4, &triangle, 1, GRADIENT_FILL_TRIANGLE), 2 * W + 6);
    CASE("bad corner", GradientFill(d.dc, v, 4, &bad, 1, GRADIENT_FILL_RECT_H), 0);
    CASE("bad mode", GradientFill(d.dc, v, 4, &forward, 1, 3), 0);
    CASE("no corners", GradientFill(d.dc, NULL, 4, &forward, 1, GRADIENT_FILL_RECT_H), 0);
    CASE("no DC", GradientFill(NULL, v, 4, &forward, 1, GRADIENT_FILL_RECT_H), 0);
#undef CASE
    release(&d);
}

int main(void)
{
    blend_values();
    blend_shapes();
    blend_depths();
    gradients();
    return 0;
}
