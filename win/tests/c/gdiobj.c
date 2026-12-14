/* GDI objects: stock objects and their types and contents, pens, brushes,
   bitmaps and regions made and described (GetObject sizes and fields),
   GetObjectType, what SelectObject returns and refuses, GetCurrentObject,
   deleting objects (also while selected), DC defaults and attributes
   (colours, modes, GetDeviceCaps of a memory DC), and the errors of bad
   handles; the stock 1x1 bitmap, which is in every new memory DC at once
   and goes back into any of them. Handle values are not printed: they
   differ between runs. */
// libs: gdi32 user32
#include <windows.h>
#include <stdio.h>

static void pen(const char *n, HGDIOBJ h)
{
    LOGPEN lp;
    memset(&lp, 0xCC, sizeof lp);
    int r = GetObject(h, sizeof lp, &lp);
    printf("%s: type %lu GetObject %d style %u width %ld %ld color %08lx\n", n, GetObjectType(h), r, lp.lopnStyle, lp.lopnWidth.x, lp.lopnWidth.y,
           lp.lopnColor);
}

static void brush(const char *n, HGDIOBJ h)
{
    LOGBRUSH lb;
    memset(&lb, 0xCC, sizeof lb);
    int r = GetObject(h, sizeof lb, &lb);
    printf("%s: type %lu GetObject %d style %u color %08lx hatch %llu\n", n, GetObjectType(h), r, lb.lbStyle, lb.lbColor,
           lb.lbStyle == BS_HATCHED ? (unsigned long long)lb.lbHatch : 0ull);
}

static void bitmap(const char *n, HGDIOBJ h)
{
    BITMAP b;
    memset(&b, 0xCC, sizeof b);
    int r = GetObject(h, sizeof b, &b);
    printf("%s: type %lu GetObject %d type %ld %ldx%ld widthbytes %ld planes %u bits %u has bits %d\n", n, GetObjectType(h), r, b.bmType, b.bmWidth,
           b.bmHeight, b.bmWidthBytes, b.bmPlanes, b.bmBitsPixel, b.bmBits != NULL);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    printf("-- stock objects\n");
    for (int i = 0; i <= 19; i++) {
        HGDIOBJ h = GetStockObject(i);
        printf("stock %d: %s type %lu\n", i, h ? "object" : "null", h ? GetObjectType(h) : 0);
    }
    brush("WHITE_BRUSH", GetStockObject(WHITE_BRUSH));
    brush("LTGRAY_BRUSH", GetStockObject(LTGRAY_BRUSH));
    brush("GRAY_BRUSH", GetStockObject(GRAY_BRUSH));
    brush("DKGRAY_BRUSH", GetStockObject(DKGRAY_BRUSH));
    brush("BLACK_BRUSH", GetStockObject(BLACK_BRUSH));
    brush("NULL_BRUSH", GetStockObject(NULL_BRUSH));
    brush("DC_BRUSH", GetStockObject(DC_BRUSH));
    pen("WHITE_PEN", GetStockObject(WHITE_PEN));
    pen("BLACK_PEN", GetStockObject(BLACK_PEN));
    pen("NULL_PEN", GetStockObject(NULL_PEN));
    pen("DC_PEN", GetStockObject(DC_PEN));
    printf("GetStockObject(-1) %s\n", GetStockObject(-1) ? "object" : "null");
    printf("stock objects compare equal: %d\n", GetStockObject(BLACK_PEN) == GetStockObject(BLACK_PEN));

    printf("-- pens and brushes\n");
    HPEN p1 = CreatePen(PS_SOLID, 3, RGB(1, 2, 3));
    pen("CreatePen 3", p1);
    HPEN p2 = CreatePen(PS_DASH, 0, RGB(255, 0, 0));
    pen("CreatePen dash", p2);
    HPEN p3 = CreatePen(PS_NULL, 5, 0);
    pen("CreatePen null", p3);
    HPEN p4 = CreatePen(PS_INSIDEFRAME, 2, PALETTEINDEX(3));
    pen("CreatePen insideframe", p4);
    LOGPEN lp = {PS_DOT, {4, 9}, RGB(9, 8, 7)};
    HPEN p5 = CreatePenIndirect(&lp);
    pen("CreatePenIndirect", p5);
    SetLastError(0);
    HPEN p6 = CreatePen(9, 1, 0);
    printf("CreatePen bad style: %s error %lu\n", p6 ? "object" : "null", GetLastError());
    HBRUSH b1 = CreateSolidBrush(RGB(10, 20, 30));
    brush("CreateSolidBrush", b1);
    HBRUSH b2 = CreateHatchBrush(HS_DIAGCROSS, RGB(0, 0, 255));
    brush("CreateHatchBrush", b2);
    LOGBRUSH lb = {BS_SOLID, RGB(5, 6, 7), 0};
    HBRUSH b3 = CreateBrushIndirect(&lb);
    brush("CreateBrushIndirect", b3);
    HBRUSH b4 = GetSysColorBrush(COLOR_WINDOW);
    printf("GetSysColorBrush: type %lu\n", GetObjectType(b4));
    int got4 = GetObject(p1, 4, &lp);
    printf("GetObject of a pen into 4 bytes: %d\n", got4);
    printf("GetObject size only: pen %d brush %d\n", GetObject(p1, 0, NULL), GetObject(b1, 0, NULL));

    printf("-- bitmaps\n");
    HBITMAP m1 = CreateBitmap(17, 5, 1, 1, NULL);
    bitmap("CreateBitmap 1 bpp", m1);
    HBITMAP m2 = CreateBitmap(17, 5, 1, 32, NULL);
    bitmap("CreateBitmap 32 bpp", m2);
    HBITMAP m3 = CreateBitmap(3, 3, 1, 8, NULL);
    bitmap("CreateBitmap 8 bpp", m3);
    HBITMAP m4 = CreateBitmap(0, 0, 1, 1, NULL);
    printf("CreateBitmap 0x0: %s\n", m4 ? "object" : "null");
    if (m4)
        bitmap("0x0", m4);
    HDC screen = GetDC(NULL);
    HBITMAP m5 = CreateCompatibleBitmap(screen, 7, 3);
    bitmap("CreateCompatibleBitmap(screen)", m5);
    HDC mem = CreateCompatibleDC(screen);
    HBITMAP m6 = CreateCompatibleBitmap(mem, 7, 3);
    bitmap("CreateCompatibleBitmap(memory DC)", m6);
    HBITMAP m7 = CreateCompatibleBitmap(screen, 0, 0);
    printf("CreateCompatibleBitmap 0x0: %s\n", m7 ? "object" : "null");
    if (m7)
        bitmap("compatible 0x0", m7);
    BITMAPINFO bi = {0};
    bi.bmiHeader.biSize = sizeof(bi.bmiHeader);
    bi.bmiHeader.biWidth = 9;
    bi.bmiHeader.biHeight = -4;
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 24;
    void *bits;
    HBITMAP d1 = CreateDIBSection(mem, &bi, DIB_RGB_COLORS, &bits, NULL, 0);
    bitmap("DIB section 24 bpp top-down", d1);
    DIBSECTION ds;
    printf("GetObject DIBSECTION %d", GetObject(d1, sizeof ds, &ds));
    printf(" height %ld sizeimage %lu bitfields %08lx\n", ds.dsBmih.biHeight, ds.dsBmih.biSizeImage, ds.dsBitfields[0]);
    printf("GetObject DIBSECTION of a device bitmap %d\n", GetObject(m5, sizeof ds, &ds));
    SIZE dim;
    printf("GetBitmapDimensionEx ok %d\n", GetBitmapDimensionEx(m5, &dim));

    printf("-- selecting\n");
    printf("memory DC defaults: bitmap %ldx", (long)0);
    BITMAP cur;
    GetObject(GetCurrentObject(mem, OBJ_BITMAP), sizeof cur, &cur);
    printf("%ld %d bpp, pen black %d, brush white %d\n", cur.bmWidth, cur.bmBitsPixel, GetCurrentObject(mem, OBJ_PEN) == GetStockObject(BLACK_PEN),
           GetCurrentObject(mem, OBJ_BRUSH) == GetStockObject(WHITE_BRUSH));
    printf("text %08lx bk %08lx bkmode %d rop2 %d stretch %d mapmode %d polyfill %d\n", GetTextColor(mem), GetBkColor(mem), GetBkMode(mem), GetROP2(mem),
           GetStretchBltMode(mem), GetMapMode(mem), GetPolyFillMode(mem));
    printf("DC pen colour %08lx DC brush colour %08lx\n", GetDCPenColor(mem), GetDCBrushColor(mem));
    printf("caps: bits %d planes %d width %d height %d rastercaps %x numcolors %d\n", GetDeviceCaps(mem, BITSPIXEL), GetDeviceCaps(mem, PLANES),
           GetDeviceCaps(mem, HORZRES) == GetDeviceCaps(screen, HORZRES), GetDeviceCaps(mem, VERTRES) == GetDeviceCaps(screen, VERTRES),
           GetDeviceCaps(mem, RASTERCAPS), GetDeviceCaps(mem, NUMCOLORS));
    HGDIOBJ o = SelectObject(mem, p1);
    printf("SelectObject pen: old is BLACK_PEN %d\n", o == GetStockObject(BLACK_PEN));
    o = SelectObject(mem, b1);
    printf("SelectObject brush: old is WHITE_BRUSH %d\n", o == GetStockObject(WHITE_BRUSH));
    o = SelectObject(mem, m5);
    printf("SelectObject bitmap: old type %lu\n", GetObjectType(o));
    HDC mem2 = CreateCompatibleDC(screen);
    SetLastError(0);
    o = SelectObject(mem2, m5);
    printf("the same bitmap into a second DC: %s error %lu\n", o ? "selected" : "null", GetLastError());
    HRGN rg = CreateRectRgn(0, 0, 2, 2);
    printf("SelectObject region: %llu\n", (unsigned long long)(ULONG_PTR)SelectObject(mem, rg));
    printf("GetCurrentObject pen %d brush %d\n", GetCurrentObject(mem, OBJ_PEN) == p1, GetCurrentObject(mem, OBJ_BRUSH) == b1);
    printf("DeleteObject of a selected pen %d, type after %lu\n", DeleteObject(p1), GetObjectType(p1));
    printf("still current %d\n", GetCurrentObject(mem, OBJ_PEN) == p1);
    printf("DeleteObject of a selected bitmap %d\n", DeleteObject(m5));
    /* Deselected, the pen deleted while selected goes, at once or a little
       later: Windows 11 does both (about 1 run in 30 at once), so its type
       is not printed. */
    SelectObject(mem, GetStockObject(BLACK_PEN));
    SetLastError(0);
    o = SelectObject(mem, (HGDIOBJ)0x12345);
    printf("SelectObject bad handle: %s error %lu\n", o ? "object" : "null", GetLastError());
    SetLastError(0);
    o = SelectObject((HDC)0x12345, p2);
    printf("SelectObject bad DC: %s error %lu\n", o ? "object" : "null", GetLastError());
    printf("DeleteObject of a stock object %d\n", DeleteObject(GetStockObject(BLACK_BRUSH)));
    printf("still a brush %lu\n", GetObjectType(GetStockObject(BLACK_BRUSH)));
    SetLastError(0);
    printf("DeleteObject(NULL) %d error %lu\n", DeleteObject(NULL), GetLastError());
    SetLastError(0);
    printf("GetObjectType bad %lu error %lu\n", GetObjectType((HGDIOBJ)0x12345), GetLastError());
    printf("GetObjectType DC %lu memory DC %lu\n", GetObjectType(screen), GetObjectType(mem));

    printf("-- attributes\n");
    printf("SetTextColor old %08lx\n", SetTextColor(mem, RGB(1, 2, 3)));
    printf("SetBkColor old %08lx\n", SetBkColor(mem, RGB(4, 5, 6)));
    printf("SetBkMode old %d\n", SetBkMode(mem, TRANSPARENT));
    SetLastError(0);
    printf("SetBkMode bad %d error %lu\n", SetBkMode(mem, 7), GetLastError());
    printf("SetStretchBltMode old %d\n", SetStretchBltMode(mem, HALFTONE));
    printf("SetDCPenColor old %08lx\n", SetDCPenColor(mem, RGB(7, 8, 9)));
    printf("SetDCBrushColor old %08lx\n", SetDCBrushColor(mem, RGB(10, 11, 12)));
    printf("now %08lx %08lx %d %d\n", GetTextColor(mem), GetBkColor(mem), GetBkMode(mem), GetStretchBltMode(mem));
    SetLastError(0);
    printf("SetROP2 0 %d error %lu\n", SetROP2(mem, 0), GetLastError());
    SetLastError(0);
    printf("SetROP2 17 %d error %lu\n", SetROP2(mem, 17), GetLastError());
    SetLastError(0);
    printf("SetPolyFillMode 3 %d error %lu\n", SetPolyFillMode(mem, 3), GetLastError());

    DeleteDC(mem2);
    printf("DeleteDC %d\n", DeleteDC(mem));
    SetLastError(0);
    printf("DeleteDC again %d error %lu\n", DeleteDC(mem), GetLastError());
    printf("ReleaseDC %d\n", ReleaseDC(NULL, screen));
    /* A bitmap deleted while selected: Windows frees it some milliseconds
       after its DC goes, or keeps it (here, 3 s later and more: measured
       both), OpOS at once. Either is printed as one. */
    DWORD t5 = GetObjectType(m5);
    printf("bitmap deleted while selected, its DC gone: freed or still a bitmap %d\n", t5 == 0 || t5 == OBJ_BITMAP);

    printf("-- the stock bitmap in several DCs\n");
    {
        HDC a = CreateCompatibleDC(NULL), b = CreateCompatibleDC(NULL), c = CreateCompatibleDC(NULL);
        HBITMAP one = CreateBitmap(4, 4, 1, 1, NULL), two = CreateBitmap(4, 4, 1, 1, NULL);
        HGDIOBJ stock = GetCurrentObject(a, OBJ_BITMAP);
        printf("the same in each: %d %d\n", GetCurrentObject(b, OBJ_BITMAP) == stock, GetCurrentObject(c, OBJ_BITMAP) == stock);
        printf("into a: the stock one out %d\n", SelectObject(a, one) == stock);
        printf("into b: the stock one out %d\n", SelectObject(b, two) == stock);
        printf("the stock one back into a: %d\n", SelectObject(a, stock) == one);
        printf("the stock one back into b: %d\n", SelectObject(b, stock) == two);
        printf("one into c: %d\n", SelectObject(c, one) == stock);
        printf("one into a while in c: %d\n", SelectObject(a, one) != NULL);
        printf("the stock one into c again: %d\n", SelectObject(c, stock) == one);
        printf("one into a now: %d\n", SelectObject(a, one) == stock);
        DeleteDC(a);
        DeleteDC(b);
        DeleteDC(c);
        DeleteObject(one);
        DeleteObject(two);
    }
    return 0;
}
