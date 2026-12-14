/* GDI regions: rectangles and their combinations (AND, OR, XOR, DIFF,
   COPY) with the rectangles Windows stores (GetRegionData lists them in
   bands, top to bottom, left to right), the complexity each call returns,
   boxes, hit tests, offsets, equality, polygon regions in both fill modes
   (the same pixels as a filled polygon), elliptic and rounded-rectangle
   regions (the pixels Ellipse and RoundRect fill with the NULL pen), and
   the errors of bad handles and modes.

   The bounding box of a polygon region is not printed: Windows's can reach
   below the region's last rectangle when the polygon ends in a spike too
   thin to hold a pixel (OpOS gives the rectangles' bounds). */
// libs: gdi32
#include <windows.h>
#include <stdio.h>

static const char *kind(int k)
{
    switch (k) {
    case ERROR: return "ERROR";
    case NULLREGION: return "NULLREGION";
    case SIMPLEREGION: return "SIMPLEREGION";
    case COMPLEXREGION: return "COMPLEXREGION";
    }
    return "?";
}

/* Whether show() prints the bounding box. */
static int show_bound = 1;

static void show(const char *name, HRGN r)
{
    DWORD n = GetRegionData(r, 0, NULL);
    printf("%s: size %lu", name, n);
    if (n == 0) {
        printf(" (error %lu)\n", GetLastError());
        return;
    }
    RGNDATA *d = (RGNDATA *)malloc(n);
    DWORD got = GetRegionData(r, n, d);
    printf(" got %lu type %lu count %lu rgnsize %lu", got, d->rdh.iType, d->rdh.nCount, d->rdh.nRgnSize);
    if (show_bound)
        printf(" bound %ld %ld %ld %ld", d->rdh.rcBound.left, d->rdh.rcBound.top, d->rdh.rcBound.right, d->rdh.rcBound.bottom);
    printf("\n");
    RECT *rc = (RECT *)d->Buffer;
    for (DWORD i = 0; i < d->rdh.nCount; i++)
        printf("  %ld %ld %ld %ld\n", rc[i].left, rc[i].top, rc[i].right, rc[i].bottom);
    free(d);
}

static void box(const char *name, HRGN r)
{
    RECT b;
    int k = GetRgnBox(r, &b);
    printf("%s box: %s %ld %ld %ld %ld\n", name, kind(k), b.left, b.top, b.right, b.bottom);
}

static unsigned seed = 7;
static int rnd(int n)
{
    seed = seed * 1103515245 + 12345;
    return (seed >> 16) % n;
}

/* A region as a 40x40 bitmap of characters, for the polygon cases. */
static void picture(HRGN r)
{
    for (int y = 0; y < 40; y++) {
        char line[41];
        for (int x = 0; x < 40; x++)
            line[x] = PtInRegion(r, x, y) ? '#' : '.';
        line[40] = 0;
        printf("  %s\n", line);
    }
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    HRGN a = CreateRectRgn(10, 10, 50, 40);
    HRGN b = CreateRectRgn(30, 20, 70, 60);
    HRGN d = CreateRectRgn(0, 0, 0, 0);
    show("a", a);
    show("empty", d);
    box("empty", d);
    printf("-- combinations of two overlapping rectangles\n");
    const char *modes[] = {"?", "AND", "OR", "XOR", "DIFF", "COPY"};
    for (int m = RGN_AND; m <= RGN_COPY; m++) {
        int k = CombineRgn(d, a, b, m);
        printf("%s -> %s\n", modes[m], kind(k));
        show(modes[m], d);
        box(modes[m], d);
    }
    printf("-- bands that merge and spans that touch\n");
    HRGN c1 = CreateRectRgn(0, 0, 10, 10), c2 = CreateRectRgn(10, 0, 20, 10), c3 = CreateRectRgn(0, 10, 20, 20);
    CombineRgn(d, c1, c2, RGN_OR);
    show("touching side by side", d);
    CombineRgn(d, d, c3, RGN_OR);
    show("then the band below", d);
    HRGN c4 = CreateRectRgn(5, 5, 15, 15);
    printf("DIFF hole -> %s\n", kind(CombineRgn(d, d, c4, RGN_DIFF)));
    show("with a hole", d);
    printf("XOR self -> %s\n", kind(CombineRgn(d, d, d, RGN_XOR)));
    show("xor self", d);
    printf("-- reversed and empty rectangles\n");
    HRGN rv = CreateRectRgn(50, 60, 10, 20);
    show("reversed", rv);
    HRGN e1 = CreateRectRgn(10, 10, 10, 50);
    show("zero width", e1);
    box("zero width", e1);
    printf("SetRectRgn %d\n", SetRectRgn(e1, 1, 2, 3, 4));
    show("set", e1);
    RECT ri = {5, 6, 7, 8};
    HRGN ind = CreateRectRgnIndirect(&ri);
    show("indirect", ind);
    printf("-- offsets, equality, hit tests\n");
    CombineRgn(d, a, b, RGN_OR);
    printf("OffsetRgn %s\n", kind(OffsetRgn(d, -5, 3)));
    show("offset", d);
    HRGN d2 = CreateRectRgn(0, 0, 0, 0);
    CombineRgn(d2, a, b, RGN_OR);
    printf("EqualRgn %d\n", EqualRgn(d, d2));
    OffsetRgn(d2, -5, 3);
    printf("EqualRgn after the same offset %d\n", EqualRgn(d, d2));
    printf("PtInRegion: %d %d %d %d %d\n", PtInRegion(d, 5, 13), PtInRegion(d, 4, 13), PtInRegion(d, 44, 42), PtInRegion(d, 45, 42), PtInRegion(d, 25, 62));
    RECT t1 = {0, 0, 6, 14}, t2 = {0, 0, 5, 13}, t3 = {60, 60, 100, 100};
    printf("RectInRegion: %d %d %d\n", RectInRegion(d, &t1), RectInRegion(d, &t2), RectInRegion(d, &t3));
    printf("-- many random rectangles\n");
    HRGN acc = CreateRectRgn(0, 0, 0, 0);
    for (int i = 0; i < 40; i++) {
        int x = rnd(60), y = rnd(60);
        HRGN t = CreateRectRgn(x, y, x + 1 + rnd(25), y + 1 + rnd(25));
        int m = 1 + rnd(4);
        int k = CombineRgn(acc, acc, t, m);
        if (i % 8 == 7) {
            printf("step %d %s -> %s\n", i, modes[m], kind(k));
            show("acc", acc);
        }
        DeleteObject(t);
    }
    printf("-- polygon regions\n");
    for (int i = 0; i < 12; i++) {
        POINT p[6];
        int n = 3 + rnd(4);
        for (int k = 0; k < n; k++) {
            p[k].x = rnd(40);
            p[k].y = rnd(40);
        }
        for (int mode = ALTERNATE; mode <= WINDING; mode++) {
            HRGN pr = CreatePolygonRgn(p, n, mode);
            printf("polygon %d mode %d:", i, mode);
            for (int k = 0; k < n; k++)
                printf(" %ld,%ld", p[k].x, p[k].y);
            printf("\n");
            show_bound = 0;
            show("polygon", pr);
            show_bound = 1;
            if (i < 3)
                picture(pr);
            DeleteObject(pr);
        }
    }
    POINT tri[3] = {{0, 0}, {10, 0}, {0, 10}};
    HRGN tr = CreatePolygonRgn(tri, 3, ALTERNATE);
    show("triangle", tr);
    POINT two[2] = {{0, 0}, {10, 10}};
    HRGN tw = CreatePolygonRgn(two, 2, ALTERNATE);
    printf("two points: %s\n", tw ? "region" : "null");
    if (tw)
        show("two points", tw);
    printf("-- errors\n");
    SetLastError(0);
    int k = CombineRgn(d, a, b, 9);
    printf("bad mode: %s error %lu\n", kind(k), GetLastError());
    SetLastError(0);
    k = CombineRgn((HRGN)0x1234, a, b, RGN_OR);
    printf("bad handle: %s error %lu\n", kind(k), GetLastError());
    SetLastError(0);
    RECT rb;
    k = GetRgnBox((HRGN)0x1234, &rb);
    printf("GetRgnBox bad handle: %s error %lu\n", kind(k), GetLastError());
    /* (A deleted region's handle may stay valid for a while on Windows,
       which keeps a cache of them, so nothing is asked of it.) */
    printf("GetObjectType %lu\n", GetObjectType(d));
    printf("DeleteObject %d\n", DeleteObject(a));
    printf("DeleteObject %d\n", DeleteObject(b));

    printf("-- elliptic regions\n");
    {
        static const int er[][4] = {{0, 0, 1, 1}, {0, 0, 2, 2}, {0, 0, 3, 3}, {5, 5, 15, 13}, {3, 4, 40, 9}, {30, 30, 2, 1}, {-7, -3, 9, 22}};
        for (int i = 0; i < 7; i++) {
            char name[64];
            HRGN e = CreateEllipticRgn(er[i][0], er[i][1], er[i][2], er[i][3]);
            sprintf(name, "CreateEllipticRgn %d %d %d %d", er[i][0], er[i][1], er[i][2], er[i][3]);
            show_bound = er[i][2] - er[i][0] > 2;
            show(name, e);
            DeleteObject(e);
        }
        show_bound = 1;
        unsigned h = 2166136261u;
        for (int w = 1; w <= 30; w++)
            for (int hh = 1; hh <= 30; hh++) {
                HRGN e = CreateEllipticRgn(2, 3, 2 + w, 3 + hh);
                char buf[4096];
                DWORD n = GetRegionData(e, sizeof buf, (RGNDATA *)buf);
                RGNDATA *d = (RGNDATA *)buf;
                RECT *rc = (RECT *)d->Buffer;
                for (DWORD k = 0; n && k < d->rdh.nCount; k++) {
                    h = (h ^ (unsigned)rc[k].left) * 16777619u;
                    h = (h ^ (unsigned)rc[k].top) * 16777619u;
                    h = (h ^ (unsigned)rc[k].right) * 16777619u;
                    h = (h ^ (unsigned)rc[k].bottom) * 16777619u;
                }
                DeleteObject(e);
            }
        printf("every elliptic region up to 30 x 30: %08x\n", h);
    }
    printf("-- rounded-rectangle regions\n");
    {
        static const int rr[][6] = {{0, 0, 20, 10, 6, 4}, {0, 0, 20, 10, 40, 40}, {0, 0, 20, 10, 0, 5}, {0, 0, 31, 17, -12, 30}, {2, 2, 4, 4, 2, 2}};
        for (int i = 0; i < 5; i++) {
            char name[64];
            HRGN e = CreateRoundRectRgn(rr[i][0], rr[i][1], rr[i][2], rr[i][3], rr[i][4], rr[i][5]);
            sprintf(name, "CreateRoundRectRgn %d %d %d %d %d %d", rr[i][0], rr[i][1], rr[i][2], rr[i][3], rr[i][4], rr[i][5]);
            show(name, e);
            DeleteObject(e);
        }
    }
    return 0;
}
