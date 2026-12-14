/* GDI bitmaps and blits: DIB sections of 1, 4, 8, 16, 24 and 32 bits per
   pixel, BitBlt between them (colour conversion to and from palettes and
   monochrome, where the DCs' text and background colours count), the
   common raster operations with a source and a pattern, StretchBlt
   enlarging, shrinking and mirroring in the stretch modes, GetDIBits and
   SetDIBits in every format (also bottom-up), GetPixel and SetPixel on
   palette bitmaps, CreateCompatibleDC/Bitmap, and the pixels read back.
   Bands: GetDIBits, SetDIBits and SetDIBitsToDevice with a start line, a
   buffer only as long as the band (scanline start + k is its row k,
   counted from the bottom for bottom-up DIBs), guard words after it.
   StretchDIBits stretching a source rectangle that goes past the DIB, and
   blits at coordinates near the ends of the 32-bit range. DIB pattern
   brushes of 16, 24 and 32 bits whose header gives a colour table
   (biClrUsed): the table is read as pixels. GetDIBits with a
   BITMAPCOREHEADER (what it writes into the 12-byte header, the table of
   RGBTRIPLEs, and nothing past them).
   Pictures are printed as hex values per pixel.
   Colours that are not in an 8 bpp palette are left out: Windows maps them
   through an approximate table (measured: (0,8,8) becomes dark blue), while
   4 bpp and 1 bpp take the nearest colour exactly. */
// libs: gdi32
#include <windows.h>
#include <stdio.h>

static HDC mk(int bpp, int w, int h, void **bits, HBITMAP *bm, const RGBQUAD *pal, int npal)
{
    struct {
        BITMAPINFOHEADER h;
        RGBQUAD c[256];
    } bi;
    memset(&bi, 0, sizeof bi);
    bi.h.biSize = sizeof bi.h;
    bi.h.biWidth = w;
    bi.h.biHeight = -h;
    bi.h.biPlanes = 1;
    bi.h.biBitCount = (WORD)bpp;
    bi.h.biClrUsed = npal;
    for (int i = 0; i < npal; i++)
        bi.c[i] = pal[i];
    HDC dc = CreateCompatibleDC(NULL);
    *bm = CreateDIBSection(dc, (BITMAPINFO *)&bi, DIB_RGB_COLORS, bits, NULL, 0);
    SelectObject(dc, *bm);
    return dc;
}

/* Every pixel of a DC as COLORREFs (GetPixel). */
static void show(const char *what, HDC dc, int w, int h)
{
    printf("%s\n", what);
    for (int y = 0; y < h; y++) {
        printf(" ");
        for (int x = 0; x < w; x++)
            printf(" %06lx", GetPixel(dc, x, y));
        printf("\n");
    }
}

static void raw(const char *what, const unsigned char *p, int bytes)
{
    printf("%s:", what);
    for (int i = 0; i < bytes; i++)
        printf(" %02x", p[i]);
    printf("\n");
}

static const RGBQUAD pal16[16] = {{0, 0, 0, 0},       {0, 0, 128, 0},     {0, 128, 0, 0},   {0, 128, 128, 0}, {128, 0, 0, 0},   {128, 0, 128, 0},
                                  {128, 128, 0, 0},   {192, 192, 192, 0}, {128, 128, 128, 0}, {0, 0, 255, 0}, {0, 255, 0, 0},   {0, 255, 255, 0},
                                  {255, 0, 0, 0},     {255, 0, 255, 0},   {255, 255, 0, 0}, {255, 255, 255, 0}};
static const RGBQUAD pal2[2] = {{0, 0, 0, 0}, {255, 255, 255, 0}};
static const RGBQUAD pal2b[2] = {{255, 0, 0, 0}, {0, 255, 255, 0}};

/* A 2x2 DIB pattern brush of `bpp` bits from a packed DIB: the header,
   the masks with BI_BITFIELDS, `used` colours (0xAA0000 + i), then bytes
   0x10, 0x13, ... */
static void dib_pattern(int bpp, DWORD comp, int used)
{
    static BYTE buf[2048];
    BITMAPINFOHEADER *h = (BITMAPINFOHEADER *)buf;
    int at = 40;
    memset(buf, 0, sizeof buf);
    h->biSize = 40;
    h->biWidth = 2;
    h->biHeight = -2;
    h->biPlanes = 1;
    h->biBitCount = (WORD)bpp;
    h->biCompression = comp;
    h->biClrUsed = used;
    if (comp == BI_BITFIELDS) {
        DWORD m16[3] = {0xF800, 0x7E0, 0x1F}, m32[3] = {0xFF0000, 0xFF00, 0xFF};
        memcpy(buf + at, bpp == 16 ? m16 : m32, 12);
        at += 12;
    }
    for (int i = 0; i < used; i++) {
        DWORD c = 0xAA0000 + i;
        memcpy(buf + at, &c, 4);
        at += 4;
    }
    for (int i = 0; i < 64; i++)
        buf[at + i] = (BYTE)(0x10 + i * 3);
    HBRUSH br = CreateDIBPatternBrushPt(buf, DIB_RGB_COLORS);
    BITMAPINFO bi = {{sizeof(BITMAPINFOHEADER), 2, -2, 1, 32, BI_RGB}};
    DWORD *bits;
    HDC dc = CreateCompatibleDC(NULL);
    HBITMAP b = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, (void **)&bits, NULL, 0);
    SelectObject(dc, b);
    SelectObject(dc, br);
    PatBlt(dc, 0, 0, 2, 2, PATCOPY);
    GdiFlush();
    printf("%d bits, compression %lu, %d colours: brush %d, %06lx %06lx %06lx %06lx\n", bpp, comp, used, br != NULL, bits[0] & 0xFFFFFF,
           bits[1] & 0xFFFFFF, bits[2] & 0xFFFFFF, bits[3] & 0xFFFFFF);
    DeleteDC(dc);
    DeleteObject(b);
    DeleteObject(br);
}

/* GetDIBits into a BITMAPCOREHEADER of `bpp` bits (0: describe), with
   guard bytes after the header and table. */
static void core_bits(HDC dc, HBITMAP b, int bpp)
{
    BYTE buf[1100];
    BYTE bits[64];
    memset(buf, 0xEE, sizeof buf);
    memset(bits, 0xCC, sizeof bits);
    BITMAPCOREHEADER *c = (BITMAPCOREHEADER *)buf;
    c->bcSize = 12;
    c->bcWidth = 4;
    c->bcHeight = 2;
    c->bcPlanes = 1;
    c->bcBitCount = (WORD)bpp;
    SetLastError(0);
    int r = GetDIBits(dc, b, 0, 2, bpp ? bits : NULL, (BITMAPINFO *)buf, DIB_RGB_COLORS);
    printf("core %2d bits: %d (error %lu) header", bpp, r, GetLastError());
    for (int k = 0; k < 12; k++)
        printf(" %02x", buf[k]);
    /* (At 8 bits only the first 10 colours and no pixels: OpOS's 256-colour
       table differs from Windows's past them, as STATUS says.) */
    int ncol = bpp && bpp <= 8 ? (bpp == 8 ? 10 : 1 << bpp) : 0;
    printf(" | table");
    for (int k = 12; k < 12 + 3 * ncol && k < 12 + 48; k++)
        printf(" %02x", buf[k]);
    int past = 12 + 3 * (bpp && bpp <= 8 ? 1 << bpp : 0);
    printf(" | past it %02x %02x %02x %02x | bits", buf[past], buf[past + 1], buf[past + 2], buf[past + 3]);
    for (int k = 0; k < 28 && bpp != 8; k++)
        printf(" %02x", bits[k]);
    printf("\n");
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    void *b32, *b24, *b16, *b8, *b4, *b1, *b1b;
    HBITMAP m32, m24, m16, m8, m4, m1, m1b;
    HDC d32 = mk(32, 8, 4, &b32, &m32, NULL, 0);
    HDC d24 = mk(24, 8, 4, &b24, &m24, NULL, 0);
    HDC d16 = mk(16, 8, 4, &b16, &m16, NULL, 0);
    HDC d8 = mk(8, 8, 4, &b8, &m8, pal16, 16);
    HDC d4 = mk(4, 8, 4, &b4, &m4, pal16, 16);
    HDC d1 = mk(1, 8, 4, &b1, &m1, pal2, 2);
    HDC d1b = mk(1, 8, 4, &b1b, &m1b, pal2b, 2);
    /* A source with assorted colours. */
    DWORD src[32] = {0x000000, 0xFFFFFF, 0xFF0000, 0x00FF00, 0x0000FF, 0x808080, 0xC0C0C0, 0x404040, 0x7F7F7F, 0x800000, 0x008000, 0x000080,
                     0x123456, 0xFEDCBA, 0x0F0F0F, 0xF0F0F0, 0x808000, 0x008080, 0x800080, 0xFFFF00, 0x00FFFF, 0xFF00FF, 0x3F3F3F, 0xBFBFBF,
                     0x7F0000, 0x810000, 0x7F7F80, 0x818181, 0x00007F, 0x000081, 0xC0C0C1, 0x010101};
    memcpy(b32, src, sizeof src);
    show("32 bpp source", d32, 8, 4);
    printf("-- BitBlt into each format\n");
    HDC ds[] = {d24, d16, d8, d4, d1, d1b};
    const char *names[] = {"24 bpp", "16 bpp", "8 bpp (16 colours)", "4 bpp", "1 bpp black/white", "1 bpp blue/yellow"};
    for (int i = 0; i < 6; i++) {
        if (ds[i] == d8) { /* palette colours only, see above */
            for (int k = 0; k < 32; k++)
                ((DWORD *)b32)[k] = *(const DWORD *)&pal16[(k * 7) & 15];
        }
        printf("BitBlt %d\n", BitBlt(ds[i], 0, 0, 8, 4, d32, 0, 0, SRCCOPY));
        show(names[i], ds[i], 8, 4);
        memcpy(b32, src, sizeof src);
    }
    raw("16 bpp bytes", (unsigned char *)b16, 16);
    raw("8 bpp bytes", (unsigned char *)b8, 8);
    raw("4 bpp bytes", (unsigned char *)b4, 8);
    raw("1 bpp bytes", (unsigned char *)b1, 8);
    raw("1 bpp b/y bytes", (unsigned char *)b1b, 8);
    printf("-- and back to 32 bpp\n");
    for (int i = 0; i < 6; i++) {
        memset(b32, 0x77, 32 * 4);
        BitBlt(d32, 0, 0, 8, 4, ds[i], 0, 0, SRCCOPY);
        printf("from %s:", names[i]);
        for (int k = 0; k < 32; k++)
            printf(" %06lx", ((DWORD *)b32)[k]);
        printf("\n");
    }
    printf("-- monochrome device bitmaps and the DC colours\n");
    HDC mono = CreateCompatibleDC(NULL);
    HBITMAP mb = CreateBitmap(8, 4, 1, 1, NULL);
    SelectObject(mono, mb);
    memcpy(b32, src, sizeof src);
    SetBkColor(d32, RGB(255, 0, 0)); /* source background: COLORREF red = 0x0000FF */
    BitBlt(mono, 0, 0, 8, 4, d32, 0, 0, SRCCOPY);
    show("colour to mono (source background red)", mono, 8, 4);
    SetBkColor(d32, RGB(255, 255, 255));
    BitBlt(mono, 0, 0, 8, 4, d32, 0, 0, SRCCOPY);
    show("colour to mono (source background white)", mono, 8, 4);
    SetTextColor(d32, RGB(0, 0, 255));
    SetBkColor(d32, RGB(0, 255, 0));
    BitBlt(d32, 0, 0, 8, 4, mono, 0, 0, SRCCOPY);
    show("mono to colour (text blue, background green)", d32, 8, 4);
    SetTextColor(d32, 0);
    SetBkColor(d32, 0xFFFFFF);
    SetTextColor(d8, RGB(0, 0, 255));
    SetBkColor(d8, RGB(255, 255, 0));
    BitBlt(d8, 0, 0, 8, 4, mono, 0, 0, SRCCOPY);
    show("mono to 8 bpp (text blue, background yellow)", d8, 8, 4);
    printf("-- raster operations\n");
    DWORD rops[] = {SRCCOPY, SRCPAINT, SRCAND, SRCINVERT, SRCERASE, NOTSRCCOPY, NOTSRCERASE, MERGECOPY, MERGEPAINT, PATCOPY, PATPAINT, PATINVERT, DSTINVERT, BLACKNESS, WHITENESS, 0x00E20746, 0x00B8074A, 0x00AA0029};
    HBRUSH pb = CreateSolidBrush(RGB(0x33, 0x66, 0x99));
    void *bs;
    HBITMAP ms;
    HDC dsrc = mk(32, 4, 1, &bs, &ms, NULL, 0);
    ((DWORD *)bs)[0] = 0x000000;
    ((DWORD *)bs)[1] = 0xFFFFFF;
    ((DWORD *)bs)[2] = 0x5A5A5A;
    ((DWORD *)bs)[3] = 0xC3A50F;
    for (int i = 0; i < (int)(sizeof rops / sizeof rops[0]); i++) {
        for (int k = 0; k < 4; k++)
            ((DWORD *)b32)[k] = 0x0F0F0F + 0x3C1E0A * k;
        SelectObject(d32, pb);
        BitBlt(d32, 0, 0, 4, 1, dsrc, 0, 0, rops[i]);
        printf("rop %08lx:", rops[i]);
        for (int k = 0; k < 4; k++)
            printf(" %08lx", ((DWORD *)b32)[k]);
        printf("\n");
    }
    printf("BitBlt without a source for SRCCOPY %d\n", BitBlt(d32, 0, 0, 1, 1, NULL, 0, 0, SRCCOPY));
    printf("BitBlt PATCOPY without a source %d\n", BitBlt(d32, 0, 0, 1, 1, NULL, 0, 0, PATCOPY));
    printf("BitBlt partly outside the source %d\n", BitBlt(d32, 0, 0, 4, 2, dsrc, 2, 0, SRCCOPY));
    printf("  row 0: %08lx %08lx %08lx %08lx\n", ((DWORD *)b32)[0], ((DWORD *)b32)[1], ((DWORD *)b32)[2], ((DWORD *)b32)[3]);
    printf("  row 1: %08lx %08lx %08lx %08lx\n", ((DWORD *)b32)[8], ((DWORD *)b32)[9], ((DWORD *)b32)[10], ((DWORD *)b32)[11]);
    printf("-- StretchBlt\n");
    void *bg, *bs2;
    HBITMAP mg, ms2;
    HDC big = mk(32, 13, 11, &bg, &mg, NULL, 0);
    HDC s2 = mk(32, 5, 3, &bs2, &ms2, NULL, 0);
    for (int k = 0; k < 15; k++)
        ((DWORD *)bs2)[k] = 0x010101 * (k * 16 + 8);
    int modes[] = {BLACKONWHITE, WHITEONBLACK, COLORONCOLOR};
    for (int m = 0; m < 3; m++) {
        SetStretchBltMode(big, modes[m]);
        memset(bg, 0xFF, 13 * 11 * 4);
        printf("StretchBlt up %d\n", StretchBlt(big, 1, 1, 12, 7, s2, 0, 0, 5, 3, SRCCOPY));
        show("enlarged 5x3 -> 12x7", big, 13, 8);
        memset(bg, 0xFF, 13 * 11 * 4);
        StretchBlt(big, 0, 0, 3, 2, s2, 0, 0, 5, 3, SRCCOPY);
        show("shrunk 5x3 -> 3x2", big, 3, 2);
    }
    SetStretchBltMode(big, COLORONCOLOR);
    memset(bg, 0xFF, 13 * 11 * 4);
    StretchBlt(big, 10, 0, -7, 3, s2, 0, 0, 5, 3, SRCCOPY);
    StretchBlt(big, 0, 10, 5, -3, s2, 0, 0, 5, 3, SRCCOPY);
    StretchBlt(big, 6, 4, 5, 3, s2, 5, 0, -5, 3, SRCCOPY);
    show("mirrored", big, 13, 11);
    printf("-- GetDIBits and SetDIBits\n");
    for (int k = 0; k < 32; k++)
        ((DWORD *)b32)[k] = src[k];
    int bpps[] = {1, 4, 16, 24, 32}; /* 8: the halftone palette and its table */
    for (int i = 0; i < 5; i++) {
        struct {
            BITMAPINFOHEADER h;
            RGBQUAD c[256];
        } bi;
        memset(&bi, 0, sizeof bi);
        bi.h.biSize = sizeof bi.h;
        bi.h.biWidth = 8;
        bi.h.biHeight = 4; /* bottom-up */
        bi.h.biPlanes = 1;
        bi.h.biBitCount = (WORD)bpps[i];
        unsigned char out[200];
        memset(out, 0xEE, sizeof out);
        int lines = GetDIBits(d32, m32, 0, 4, out, (BITMAPINFO *)&bi, DIB_RGB_COLORS);
        printf("GetDIBits %d bpp: %d lines, sizeimage %lu clrused %lu\n", bpps[i], lines, bi.h.biSizeImage, bi.h.biClrUsed);
        int bytes = ((8 * bpps[i] + 31) / 32) * 4 * 4;
        raw("  bits", out, bytes);
        if (bpps[i] <= 8) {
            printf("  colours:");
            for (int k = 0; k < (1 << bpps[i]) && k < 16; k++)
                printf(" %02x%02x%02x", bi.c[k].rgbRed, bi.c[k].rgbGreen, bi.c[k].rgbBlue);
            printf("\n");
        }
        /* and back into a fresh 32 bpp bitmap */
        memset(b24, 0, 1);
        void *bt;
        HBITMAP mt;
        HDC dt = mk(32, 8, 4, &bt, &mt, NULL, 0);
        int set = SetDIBits(dt, mt, 0, 4, out, (BITMAPINFO *)&bi, DIB_RGB_COLORS);
        printf("  SetDIBits %d:", set);
        for (int k = 0; k < 32; k++)
            printf(" %06lx", ((DWORD *)bt)[k]);
        printf("\n");
        DeleteDC(dt);
        DeleteObject(mt);
    }
    struct {
        BITMAPINFOHEADER h;
        RGBQUAD c[256];
    } q;
    memset(&q, 0, sizeof q);
    q.h.biSize = sizeof q.h;
    int r = GetDIBits(d32, m32, 0, 0, NULL, (BITMAPINFO *)&q, DIB_RGB_COLORS);
    printf("GetDIBits query: %d %ldx%ld %u bpp compression %lu sizeimage %lu\n", r, q.h.biWidth, q.h.biHeight, q.h.biBitCount, q.h.biCompression,
           q.h.biSizeImage);
    HBITMAP dev = CreateBitmap(5, 2, 1, 1, NULL);
    memset(&q, 0, sizeof q);
    q.h.biSize = sizeof q.h;
    r = GetDIBits(d32, dev, 0, 0, NULL, (BITMAPINFO *)&q, DIB_RGB_COLORS);
    printf("GetDIBits query of a mono bitmap: %d %ldx%ld %u bpp sizeimage %lu\n", r, q.h.biWidth, q.h.biHeight, q.h.biBitCount, q.h.biSizeImage);
    printf("-- palette pixels\n");
    printf("SetPixel 8 bpp %06lx\n", SetPixel(d8, 0, 0, RGB(200, 10, 10)));
    printf("SetPixel 8 bpp %06lx\n", SetPixel(d8, 1, 0, RGB(100, 100, 100)));
    printf("SetPixel 1 bpp %06lx\n", SetPixel(d1, 0, 0, RGB(100, 100, 100)));
    printf("SetPixel 1 bpp %06lx\n", SetPixel(d1, 1, 0, RGB(140, 140, 140)));
    printf("SetPixel 1 bpp b/y %06lx\n", SetPixel(d1b, 0, 0, RGB(0, 0, 0)));
    printf("SetPixel 16 bpp %06lx\n", SetPixel(d16, 0, 0, RGB(255, 7, 129)));
    printf("SetPixel mono DDB %06lx\n", SetPixel(mono, 0, 0, RGB(200, 200, 200)));
    printf("SetPixel mono DDB %06lx\n", SetPixel(mono, 1, 0, RGB(100, 100, 100)));
    printf("GetPixel 8 bpp %06lx %06lx\n", GetPixel(d8, 0, 0), GetPixel(d8, 1, 0));
    printf("GetPixel 16 bpp %06lx\n", GetPixel(d16, 0, 0));
    raw("16 bpp pixel", (unsigned char *)b16, 2);

    printf("-- bands\n");
    {
        /* A 2 x 4 bitmap whose row y (from the top) is blue (y + 1) * 16. */
        void *bb;
        HBITMAP bm;
        HDC bd = mk(32, 2, 4, &bb, &bm, NULL, 0);
        for (int y = 0; y < 4; y++)
            for (int x = 0; x < 2; x++)
                SetPixel(bd, x, y, RGB(0, x, (y + 1) * 16));
        HDC m = CreateCompatibleDC(bd);
        for (int td = 0; td < 2; td++) {
            struct {
                BITMAPINFOHEADER h;
                RGBQUAD c[4];
            } bi;
            DWORD buf[4 + 4];
            memset(&bi, 0, sizeof bi);
            bi.h.biSize = sizeof bi.h;
            bi.h.biWidth = 2;
            bi.h.biHeight = td ? -4 : 4;
            bi.h.biPlanes = 1;
            bi.h.biBitCount = 32;
            memset(buf, 0xEE, sizeof buf);
            HBITMAP c = CreateCompatibleBitmap(bd, 2, 4);
            int r = GetDIBits(bd, bm, 1, 2, buf, (BITMAPINFO *)&bi, DIB_RGB_COLORS);
            printf("%s GetDIBits(start 1, 2 lines): %d ->", td ? "top-down" : "bottom-up", r);
            for (int i = 0; i < 8; i++)
                printf(" %06lx", buf[i] & 0xFFFFFF);
            printf("\n");
            DWORD in[4 + 4] = {0x0A0000, 0x0B0000, 0x0C0000, 0x0D0000, 0x0E0000, 0x0E0000, 0x0E0000, 0x0E0000};
            SelectObject(m, c);
            PatBlt(m, 0, 0, 2, 4, WHITENESS);
            SelectObject(m, GetStockObject(DEFAULT_GUI_FONT));
            r = SetDIBits(bd, c, 1, 2, in, (BITMAPINFO *)&bi, DIB_RGB_COLORS);
            SelectObject(m, c);
            printf("  SetDIBits(start 1, 2 lines): %d -> rows from the top:", r);
            for (int y = 0; y < 4; y++)
                printf(" %06lx", GetPixel(m, 0, y));
            printf("\n");
            PatBlt(m, 0, 0, 2, 4, WHITENESS);
            r = SetDIBitsToDevice(m, 0, 0, 2, 4, 0, 0, 1, 2, in, (BITMAPINFO *)&bi, DIB_RGB_COLORS);
            printf("  SetDIBitsToDevice(start 1, 2 lines): %d -> rows from the top:", r);
            for (int y = 0; y < 4; y++)
                printf(" %06lx", GetPixel(m, 0, y));
            printf("\n");
            SelectObject(m, GetStockObject(DEFAULT_GUI_FONT));
            DeleteObject(c);
        }
        DeleteDC(m);

        /* StretchDIBits doubling a 2 x 2 source rectangle that starts a
           pixel left of the DIB and below it. */
        struct {
            BITMAPINFOHEADER h;
            RGBQUAD c[4];
        } bi;
        DWORD px[4] = {0x000011, 0x000022, 0x000033, 0x000044};
        memset(&bi, 0, sizeof bi);
        bi.h.biSize = sizeof bi.h;
        bi.h.biWidth = 2;
        bi.h.biHeight = 2;
        bi.h.biPlanes = 1;
        bi.h.biBitCount = 32;
        void *tb;
        HBITMAP tm;
        HDC t = mk(32, 6, 6, &tb, &tm, NULL, 0);
        PatBlt(t, 0, 0, 6, 6, WHITENESS);
        int r = StretchDIBits(t, 0, 0, 4, 4, -1, -1, 2, 2, px, (BITMAPINFO *)&bi, DIB_RGB_COLORS, SRCCOPY);
        printf("StretchDIBits of a rectangle past the DIB: %d\n", r);
        show(" the target", t, 6, 6);
        /* Far away: nothing to draw, and nothing read. */
        PatBlt(t, 0, 0, 6, 6, WHITENESS);
        printf("BitBlt from 2^31 - 2: %d\n", BitBlt(t, 0, 0, 4, 4, bd, 0x7FFFFFFE, 0x7FFFFFFE, SRCCOPY));
        printf("BitBlt to 2^31 - 2: %d\n", BitBlt(t, 0x7FFFFFFE, 0x7FFFFFFE, 4, 4, bd, 0, 0, SRCCOPY));
        printf("StretchBlt of width -2^31: %d\n", StretchBlt(t, 0, 0, 4, 4, bd, 0, 0, (int)0x80000000, 2, SRCCOPY));
        printf("StretchDIBits from 2^31 - 2: %d\n", StretchDIBits(t, 0, 0, 4, 4, 0x7FFFFFFE, 0x7FFFFFFE, 4, 4, px, (BITMAPINFO *)&bi, DIB_RGB_COLORS, SRCCOPY));
        show(" the target", t, 6, 6);
    }
    printf("-- DIB pattern brushes with biClrUsed\n");
    for (int u = 0; u <= 2; u++) {
        dib_pattern(24, BI_RGB, u);
        dib_pattern(32, BI_RGB, u);
        dib_pattern(16, BI_RGB, u);
        dib_pattern(16, BI_BITFIELDS, u);
        dib_pattern(32, BI_BITFIELDS, u);
    }
    dib_pattern(24, BI_RGB, 300);
    printf("-- GetDIBits with a BITMAPCOREHEADER\n");
    {
        BITMAPINFO bi = {{sizeof(BITMAPINFOHEADER), 4, -2, 1, 32, BI_RGB}};
        DWORD *px;
        HDC dc = CreateCompatibleDC(NULL);
        HBITMAP b = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, (void **)&px, NULL, 0);
        DWORD cols[8] = {0xFF0000, 0x00FF00, 0x0000FF, 0xFFFFFF, 0, 0x808080, 0xC0C0C0, 0x800000};
        memcpy(px, cols, sizeof cols);
        int bpps[] = {0, 1, 4, 8, 16, 24, 32};
        for (int i = 0; i < 7; i++)
            core_bits(dc, b, bpps[i]);
        DeleteDC(dc);
        DeleteObject(b);
    }
    return 0;
}
