/* A program's own cursors: CreateIconIndirect (with alpha, with a mask
   only), CreateCursor, CreateIconFromResourceEx and what it finds with
   LookupIconIdFromDirectoryEx, and files (LoadCursorFromFile, LoadImage
   with LR_LOADFROMFILE). What GetIconInfo gives back, what SetCursor and
   GetCursor say, what DrawIconEx draws, and what the wrong ones answer.
   (No window: the cursor on the screen stays what it is.) */
// libs: user32 gdi32
#include <windows.h>
#include <stdio.h>
#include <string.h>

#define SAY(what, call) do { long long v_; DWORD e_; SetLastError(77); v_ = (long long)(call); e_ = GetLastError(); printf("%s: %lld (error %lu)\n", what, v_, e_); } while (0)

/* A bitmap's pixels as 32-bit ones. */
static void pixels(const char *what, HBITMAP b, int w, int h)
{
    BITMAPINFO i = {{sizeof(BITMAPINFOHEADER), w, -h, 1, 32, BI_RGB}};
    DWORD px[64 * 64], sum = 0;
    HDC dc = CreateCompatibleDC(NULL);
    int k;
    memset(px, 0, sizeof px);
    GetDIBits(dc, b, 0, h, px, &i, DIB_RGB_COLORS);
    DeleteDC(dc);
    for (k = 0; k < w * h; k++)
        sum = sum * 31 + px[k];
    printf("    %s: %08lx %08lx %08lx %08lx, all %08lx\n", what, px[0], px[1], px[w + 1], px[w * h - 1], sum);
}

static int scaled; /* Windows smooths then: no pixels */

static void info(const char *what, HICON c)
{
    ICONINFO i;
    ICONINFOEXW x;
    BITMAP m, b;
    DWORD e;
    BOOL ok;
    memset(&i, 0x55, sizeof i);
    SetLastError(77);
    ok = GetIconInfo(c, &i);
    e = GetLastError();
    printf("  %s: info %d (error %lu)\n", what, ok, e);
    if (!ok)
        return;
    memset(&m, 0, sizeof m);
    memset(&b, 0, sizeof b);
    GetObjectA(i.hbmMask, sizeof m, &m);
    if (i.hbmColor)
        GetObjectA(i.hbmColor, sizeof b, &b);
    printf("    icon %d, hot spot %lu %lu, mask %ldx%ldx%d, colour %d %ldx%ldx%d\n", i.fIcon, i.xHotspot, i.yHotspot, m.bmWidth, m.bmHeight, m.bmBitsPixel, i.hbmColor != NULL, b.bmWidth, b.bmHeight, b.bmBitsPixel);
    if (!scaled)
        pixels("mask", i.hbmMask, m.bmWidth, m.bmHeight);
    if (i.hbmColor) {
        if (!scaled)
            pixels("colour", i.hbmColor, b.bmWidth, b.bmHeight);
        DeleteObject(i.hbmColor);
    }
    DeleteObject(i.hbmMask);
    memset(&x, 0x55, sizeof x);
    x.cbSize = sizeof x;
    ok = GetIconInfoExW(c, &x);
    printf("    GetIconInfoEx %d: icon %d, resource %u, module [%ls], name [%ls]\n", ok, x.fIcon, x.wResID, x.szModName, x.szResName);
    if (ok) {
        DeleteObject(x.hbmMask);
        DeleteObject(x.hbmColor);
    }
}

/* What DrawIconEx makes of a grey picture. */
static void draw(const char *what, HICON c, UINT flags)
{
    BITMAPINFO i = {{sizeof(BITMAPINFOHEADER), 32, -32, 1, 32, BI_RGB}};
    DWORD *px, sum = 0;
    HDC dc = CreateCompatibleDC(NULL);
    HBITMAP b = CreateDIBSection(dc, &i, DIB_RGB_COLORS, (void **)&px, NULL, 0);
    HGDIOBJ old = SelectObject(dc, b);
    int k;
    BOOL ok;
    for (k = 0; k < 32 * 32; k++)
        px[k] = 0x808080;
    ok = DrawIconEx(dc, 0, 0, c, 0, 0, 0, NULL, flags);
    GdiFlush();
    for (k = 0; k < 32 * 32; k++)
        sum = sum * 31 + (px[k] & 0xFFFFFF);
    printf("  drawn, %s: %d, %06lx %06lx %06lx %06lx, all %08lx\n", what, ok, px[0] & 0xFFFFFF, px[1] & 0xFFFFFF, px[33] & 0xFFFFFF, px[2 + 32 * 3] & 0xFFFFFF, sum);
    SelectObject(dc, old);
    DeleteObject(b);
    DeleteDC(dc);
}

static HCURSOR coloured(int w, int h, BOOL icon, int alpha)
{
    BITMAPINFO i = {{sizeof(BITMAPINFOHEADER), w, -h, 1, 32, BI_RGB}};
    BYTE bits[64 * 8];
    ICONINFO c = {icon, 3, 5};
    DWORD *px;
    HCURSOR r;
    int x, y;
    c.hbmColor = CreateDIBSection(NULL, &i, DIB_RGB_COLORS, (void **)&px, NULL, 0);
    for (y = 0; y < h; y++)
        for (x = 0; x < w; x++)
            px[y * w + x] = (alpha ? (DWORD)((x * 40 + y * 9) & 0xFF) << 24 : 0) | (x * 8) << 16 | (y * 8) << 8 | 0x33;
    memset(bits, 0, sizeof bits);
    bits[0] = 0xA0;
    c.hbmMask = CreateBitmap(w, h, 1, 1, bits);
    r = CreateIconIndirect(&c);
    DeleteObject(c.hbmColor);
    DeleteObject(c.hbmMask);
    return r;
}

/* The bits of a 16x16 cursor resource: the hot spot, a 32-bit image, its mask. */
static BYTE res[4 + 40 + 16 * 16 * 4 + 16 * 4];

static void make_resource(void)
{
    BITMAPINFOHEADER h = {sizeof h, 16, 32, 1, 32, BI_RGB};
    int k;
    ((WORD *)res)[0] = 2;
    ((WORD *)res)[1] = 7;
    memcpy(res + 4, &h, sizeof h);
    for (k = 0; k < 256; k++)
        ((DWORD *)(res + 44))[k] = (DWORD)(k < 100 ? 0xFF : k & 0xFF) << 24 | k * 0x010203;
    memset(res + 44 + 1024, 0x0F, 64);
}

static const char *temp(const char *name)
{
    static char p[MAX_PATH + 32];
    DWORD n = GetTempPathA(MAX_PATH, p);
    sprintf(p + n, "opos-curown-%lu.%s", GetCurrentProcessId(), name);
    return p;
}

static void put(const char *path, const void *a, DWORD na, const void *b, DWORD nb)
{
    DWORD n;
    HANDLE f = CreateFileA(path, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    WriteFile(f, a, na, &n, NULL);
    WriteFile(f, b, nb, &n, NULL);
    CloseHandle(f);
}

static void files(void)
{
    /* ICONDIR and one ICONDIRENTRY; for a cursor the hot spot stands where
       planes and depth do. */
    WORD dir[11] = {0, 2, 1, 16 | 16 << 8, 0, 2, 7, sizeof res - 4, 0, 22, 0};
    char name[MAX_PATH];
    WCHAR wide[MAX_PATH];
    HANDLE c;
    BITMAPFILEHEADER fh = {0x4D42, 14 + 40 + 16, 0, 0, 54};
    struct {
        BITMAPINFOHEADER h;
        DWORD px[4];
    } bmp = {{40, 2, 2, 1, 32, BI_RGB}, {0x112233, 0x445566, 0x778899, 0xAABBCC}};
    BITMAP b;

    printf("-- files\n");
    strcpy(name, temp("cur"));
    put(name, dir, 22, res + 4, sizeof res - 4);
    c = LoadCursorFromFileA(name);
    printf("LoadCursorFromFile: %d\n", c != NULL);
    scaled = 1;
    info("it", c);
    scaled = 0;
    MultiByteToWideChar(CP_ACP, 0, name, -1, wide, MAX_PATH);
    c = LoadCursorFromFileW(wide);
    printf("LoadCursorFromFileW: %d\n", c != NULL);
    c = LoadImageA(NULL, name, IMAGE_CURSOR, 0, 0, LR_LOADFROMFILE);
    printf("LoadImage, a cursor: %d\n", c != NULL);
    info("it", c);
    SAY("destroyed", DestroyCursor(c));
    c = LoadImageA(NULL, name, IMAGE_ICON, 0, 0, LR_LOADFROMFILE);
    printf("a cursor's file as an icon: %d\n", c != NULL);
    DeleteFileA(name);
    SAY("LoadCursorFromFile, no such file", LoadCursorFromFileA(name) != NULL);
    SAY("LoadImage, no such file", LoadImageA(NULL, name, IMAGE_CURSOR, 0, 0, LR_LOADFROMFILE) != NULL);
    put(name, "nothing", 7, "", 0);
    SAY("LoadCursorFromFile, no cursor", LoadCursorFromFileA(name) != NULL);
    SAY("LoadImage, no cursor", LoadImageA(NULL, name, IMAGE_CURSOR, 0, 0, LR_LOADFROMFILE) != NULL);
    DeleteFileA(name);

    strcpy(name, temp("ico"));
    dir[1] = 1;
    dir[5] = 1;
    dir[6] = 32;
    put(name, dir, 22, res + 4, sizeof res - 4);
    c = LoadImageA(NULL, name, IMAGE_ICON, 0, 0, LR_LOADFROMFILE);
    printf("LoadImage, an icon: %d\n", c != NULL);
    info("it", c);
    c = LoadImageA(NULL, name, IMAGE_ICON, 32, 32, LR_LOADFROMFILE);
    {
        ICONINFO i;
        GetIconInfo(c, &i);
        GetObjectA(i.hbmColor, sizeof b, &b);
        printf("at 32: %ldx%ld\n", b.bmWidth, b.bmHeight);
    }
    DeleteFileA(name);

    strcpy(name, temp("bmp"));
    put(name, &fh, 14, &bmp, sizeof bmp);
    c = LoadImageA(NULL, name, IMAGE_BITMAP, 0, 0, LR_LOADFROMFILE);
    printf("LoadImage, a bitmap: %d\n", c != NULL);
    memset(&b, 0, sizeof b);
    GetObjectA(c, sizeof b, &b);
    printf("    %ldx%ldx%d, bits %d\n", b.bmWidth, b.bmHeight, b.bmBitsPixel, b.bmBits != NULL);
    pixels("it", c, 2, 2);
    c = LoadImageA(NULL, name, IMAGE_BITMAP, 0, 0, LR_LOADFROMFILE | LR_CREATEDIBSECTION);
    memset(&b, 0, sizeof b);
    GetObjectA(c, sizeof b, &b);
    printf("    a DIB section: %ldx%ldx%d, bits %d\n", b.bmWidth, b.bmHeight, b.bmBitsPixel, b.bmBits != NULL);
    pixels("it", c, 2, 2);
    DeleteFileA(name);
    SAY("a bitmap that is not there", LoadImageA(NULL, name, IMAGE_BITMAP, 0, 0, LR_LOADFROMFILE) != NULL);
}

/* SetCursor(to): whether it gives `from` back and GetCursor `to`. */
static void set(const char *what, HCURSOR to, HCURSOR from)
{
    int was = SetCursor(to) == from, is = GetCursor() == to;
    printf("%s: %d %d\n", what, was, is);
}

int main(void)
{
    HCURSOR a, b, m, k, old;
    HICON icon;
    BYTE and[32 * 4], xor[32 * 4];
    int i;

    setvbuf(stdout, NULL, _IONBF, 0);
    printf("-- made\n");
    a = coloured(24, 20, FALSE, 1);
    info("with alpha", a);
    draw("with alpha", a, DI_NORMAL);
    draw("its mask", a, DI_MASK);
    draw("its image", a, DI_IMAGE);
    b = coloured(32, 32, FALSE, 0);
    info("without", b);
    draw("without", b, DI_NORMAL);
    icon = coloured(32, 32, TRUE, 1);
    info("an icon", icon);
    {
        ICONINFO c = {FALSE, 40, 50};
        BYTE bits[64 * 4];
        for (i = 0; i < 256; i++)
            bits[i] = (BYTE)(i < 128 ? i : 0x81);
        c.hbmMask = CreateBitmap(32, 64, 1, 1, bits);
        m = CreateIconIndirect(&c);
        info("a mask only", m);
        draw("a mask only", m, DI_NORMAL);
        DeleteObject(c.hbmMask);
        c.hbmMask = NULL;
        SAY("nothing", CreateIconIndirect(&c) != NULL);
    }
    for (i = 0; i < 128; i++)
        and[i] = (BYTE)i, xor[i] = (BYTE)(i * 3);
    k = CreateCursor(NULL, 1, 2, 32, 32, and, xor);
    info("CreateCursor", k);
    info("a copy of the first", CopyCursor(a));
    scaled = 1;
    info("a copy at 48", CopyImage(a, IMAGE_CURSOR, 48, 40, 0));
    scaled = 0;

    printf("-- set\n");
    old = SetCursor(a);
    printf("the one before: %d\n", old != NULL && old != a);
    printf("GetCursor: %d\n", GetCursor() == a);
    set("another", b, a);
    set("an icon", icon, b);
    set("none", NULL, icon);
    set("the arrow", LoadCursor(NULL, IDC_ARROW), NULL);
    SetCursor(a);
    SAY("a wrong one", SetCursor((HCURSOR)(ULONG_PTR)0x1234) != NULL);
    printf("still the first: %d\n", GetCursor() == a);

    printf("-- destroyed\n");
    SAY("the one in use", DestroyCursor(a));
    printf("GetCursor: %d\n", GetCursor() == a);
    printf("replaced: %d\n", SetCursor(b) == a);
    info("the first", a);
    SAY("another, not in use", DestroyCursor(m));
    SAY("again", DestroyCursor(m));
    SAY("set after that", SetCursor(m) != NULL);
    printf("still the second: %d\n", GetCursor() == b);
    SAY("an icon as a cursor", DestroyCursor(icon));
    SAY("a cursor as an icon", DestroyIcon(k));
    SAY("the arrow", DestroyCursor(LoadCursor(NULL, IDC_ARROW)));
    SAY("nothing", DestroyCursor(NULL));

    printf("-- from a resource's bits\n");
    make_resource();
    a = (HCURSOR)CreateIconFromResourceEx(res, sizeof res, FALSE, 0x30000, 0, 0, 0);
    info("a cursor", a);
    a = (HCURSOR)CreateIconFromResourceEx(res, sizeof res, FALSE, 0x30000, 0, 0, LR_DEFAULTSIZE);
    {
        ICONINFO c;
        BITMAP bm;
        GetIconInfo(a, &c);
        GetObjectA(c.hbmMask, sizeof bm, &bm);
        printf("  at the system's size: %ldx%ld, hot spot %lu %lu\n", bm.bmWidth, bm.bmHeight, c.xHotspot, c.yHotspot);
    }
    icon = CreateIconFromResource(res + 4, sizeof res - 4, TRUE, 0x30000);
    printf("  CreateIconFromResource: %d\n", icon != NULL);
    icon = CreateIconFromResourceEx(res + 4, sizeof res - 4, TRUE, 0x30000, 16, 16, 0);
    info("an icon", icon);
    SAY("another version", CreateIconFromResourceEx(res, sizeof res, FALSE, 0x10000, 0, 0, 0) != NULL);
    {
        /* GRPICONDIR: three images. */
        WORD g[3 + 7 * 3] = {0, 1, 3, 16 | 16 << 8, 0, 1, 32, 1128, 0, 11, 32 | 32 << 8, 0, 1, 32, 4264, 0, 12, 48 | 48 << 8, 0, 1, 8, 3752, 0, 13};
        printf("  the directory: %d %d %d %d %d %d\n", LookupIconIdFromDirectoryEx((BYTE *)g, TRUE, 16, 16, 0), LookupIconIdFromDirectoryEx((BYTE *)g, TRUE, 32, 32, 0), LookupIconIdFromDirectoryEx((BYTE *)g, TRUE, 48, 48, 0),
               LookupIconIdFromDirectoryEx((BYTE *)g, TRUE, 0, 0, LR_DEFAULTSIZE), LookupIconIdFromDirectoryEx((BYTE *)g, TRUE, 20, 20, 0), LookupIconIdFromDirectoryEx((BYTE *)g, TRUE, 256, 256, 0));
        printf("  LookupIconIdFromDirectory: %d\n", LookupIconIdFromDirectory((BYTE *)g, TRUE));
    }
    files();
    return 0;
}
