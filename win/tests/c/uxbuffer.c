/* Buffered painting: the buffer's DC and bits, clearing, alpha, what the
   target gets, the errors. */
// libs: uxtheme user32 gdi32
#include <windows.h>
#include <uxtheme.h>
#include <stdio.h>
#include <string.h>

static DWORD *target_bits;
static HDC target;
static const RECT R = {2, 3, 12, 8};

static DWORD target_at(int x, int y)
{
    GdiFlush();
    return target_bits[y * 20 + x];
}

static void prepare(void)
{
    int i;
    GdiFlush();
    for (i = 0; i < 200; i++)
        target_bits[i] = 0x11223344;
}

static void format(int f, HBRUSH red)
{
    HDC dc = NULL;
    HPAINTBUFFER b;
    RGBQUAD *bits = NULL;
    RECT part = {3, 4, 5, 6}, r;
    POINT v, o;
    HRESULT h;
    int row = -5, kind, clear;
    prepare();
    b = BeginBufferedPaint(target, &R, (BP_BUFFERFORMAT)f, NULL, &dc);
    printf("format %d: %d %d", f, b != NULL, dc != NULL);
    if (!b) {
        printf("\n");
        return;
    }
    h = GetBufferedPaintBits(b, &bits, &row);
    printf(", bits %lx %d, row %d", h, bits != NULL, row);
    GetViewportOrgEx(dc, &v);
    GetWindowOrgEx(dc, &o);
    kind = GetClipBox(dc, &r);
    printf(", origin %ld %ld %ld %ld, clip %d %ld %ld %ld", v.x, v.y, o.x, o.y, kind, r.left, r.top, r.bottom);
    clear = GetPixel(dc, 3, 4);
    printf(", starts %x\n", clear);
    FillRect(dc, &R, red);
    GdiFlush();
    if (bits && row == 10)
        printf("  pixel %lx", ((DWORD *)bits)[0]);
    h = BufferedPaintSetAlpha(b, NULL, 0x80);
    printf("  alpha %lx", h);
    if (bits && row == 10)
        printf(" %lx", ((DWORD *)bits)[0]);
    h = BufferedPaintClear(b, &part);
    printf(", cleared %lx %d", h, (int)GetPixel(dc, 3, 4) == clear);
    h = GetBufferedPaintTargetRect(b, &r);
    printf(", rectangle %lx %d, its DCs %d %d", h, EqualRect(&r, &R), GetBufferedPaintTargetDC(b) == target, GetBufferedPaintDC(b) == dc);
    h = EndBufferedPaint(b, TRUE);
    printf(", end %lx: %lx %lx %lx %lx\n", h, target_at(2, 3) & 0xFFFFFF, target_at(3, 4) & 0xFFFFFF, target_at(11, 7) & 0xFFFFFF, target_at(12, 8));
}

static void parameters(HBRUSH red)
{
    BP_PAINTPARAMS p;
    RECT hole = {4, 4, 6, 6}, empty = {5, 5, 5, 5}, inverse = {9, 9, 2, 2};
    HPAINTBUFFER b;
    HDC dc;
    HRESULT h;
    memset(&p, 0, sizeof p);
    p.cbSize = sizeof p;
    p.dwFlags = BPPF_ERASE | BPPF_NOCLIP;
    p.prcExclude = &hole;
    prepare();
    b = BeginBufferedPaint(target, &R, BPBF_TOPDOWNDIB, &p, &dc);
    FillRect(dc, &R, red);
    h = EndBufferedPaint(b, TRUE);
    printf("with a hole: %lx %lx %lx %lx\n", h, target_at(2, 3) & 0xFFFFFF, target_at(4, 4), target_at(6, 6) & 0xFFFFFF);
    prepare();
    b = BeginBufferedPaint(target, &R, BPBF_DIB, NULL, &dc);
    FillRect(dc, &R, red);
    h = EndBufferedPaint(b, FALSE);
    printf("not copied: %lx %lx, again: %lx\n", h, target_at(2, 3), EndBufferedPaint(b, FALSE));
    p.cbSize = 5;
    printf("wrong size: %d", BeginBufferedPaint(target, &R, BPBF_DIB, &p, &dc) != NULL);
    printf(", empty: %d, inverse: %d", BeginBufferedPaint(target, &empty, BPBF_DIB, NULL, &dc) != NULL, BeginBufferedPaint(target, &inverse, BPBF_DIB, NULL, &dc) != NULL);
    printf(", nothing: %d %d\n", BeginBufferedPaint(target, NULL, BPBF_DIB, NULL, &dc) != NULL, BeginBufferedPaint(target, &R, BPBF_DIB, NULL, NULL) != NULL);
}

static DWORD WINAPI other_thread(void *unused)
{
    (void)unused;
    printf("another thread: %lx\n", BufferedPaintUnInit());
    return 0;
}

static void counting(void)
{
    HPAINTBUFFER none = (HPAINTBUFFER)(ULONG_PTR)0x1234;
    RGBQUAD *bits;
    RECT r;
    HANDLE t;
    HRESULT a, b, c;
    int row;
    a = BufferedPaintInit();
    b = BufferedPaintInit();
    printf("begin: %lx %lx\n", a, b);
    t = CreateThread(NULL, 0, other_thread, NULL, 0, NULL);
    WaitForSingleObject(t, INFINITE);
    a = BufferedPaintUnInit();
    b = BufferedPaintUnInit();
    c = BufferedPaintUnInit();
    printf("end: %lx %lx %lx\n", a, b, c);
    printf("no buffer: %lx %lx %lx %lx %lx", EndBufferedPaint(none, FALSE), GetBufferedPaintBits(none, &bits, &row), GetBufferedPaintTargetRect(none, &r), BufferedPaintClear(none, NULL), BufferedPaintSetAlpha(none, NULL, 1));
    printf(" %d %d\n", GetBufferedPaintDC(none) != NULL, GetBufferedPaintTargetDC(none) != NULL);
}

int main(void)
{
    BITMAPINFO info = {{sizeof(BITMAPINFOHEADER), 20, -10, 1, 32, BI_RGB, 0, 0, 0, 0, 0}, {{0}}};
    HBRUSH red = CreateSolidBrush(RGB(255, 0, 0));
    int f;
    target = CreateCompatibleDC(NULL);
    SelectObject(target, CreateDIBSection(NULL, &info, DIB_RGB_COLORS, (void **)&target_bits, NULL, 0));
    for (f = BPBF_COMPATIBLEBITMAP; f <= BPBF_TOPDOWNMONODIB + 1; f++)
        format(f, red);
    parameters(red);
    counting();
    return 0;
}
