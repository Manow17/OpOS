/* STATIC: the styles (text, icons and bitmaps from the program's
   resources, rectangles, frames, owner-drawn), what they answer to hit
   tests and WM_GETDLGCODE, SS_NOTIFY's notifications, the STM_* messages
   and their return values, and the sizes icon and bitmap controls take;
   and the resource functions behind them: LoadIcon, LoadImage,
   LoadBitmap, GetIconInfo, CopyImage, DestroyIcon, and the pixels
   DrawIconEx and DrawIcon draw (24-bit images with a colour table too;
   the icon and bitmap are made by
   tools/gen_ctl_images.py). */
// libs: user32 gdi32
#include "helpers/ctllog.h"

static HWND make_static(const char *text, DWORD style, int x, int y, UINT id, const char *name)
{
    return cl_make("STATIC", text, WS_CHILD | WS_VISIBLE | style, x, y, 60, 20, id, name);
}

static void describe(HWND h)
{
    RECT r, c;
    GetWindowRect(h, &r);
    GetClientRect(h, &c);
    MapWindowPoints(NULL, cl_parent, (POINT *)&r, 2);
    LRESULT code = SendMessageA(h, WM_GETDLGCODE, 0, 0);
    POINT mid = {(r.left + r.right) / 2, (r.top + r.bottom) / 2};
    ClientToScreen(cl_parent, &mid);
    LRESULT hit = SendMessageA(h, WM_NCHITTEST, 0, MAKELPARAM(mid.x, mid.y));
    printf("%s style %08lx ex %08lx rect %ld %ld %ld %ld client %ld %ld dlgcode %llx hit %lld\n", wl(h), (unsigned long)GetWindowLongA(h, GWL_STYLE),
           (unsigned long)GetWindowLongA(h, GWL_EXSTYLE), r.left, r.top, r.right, r.bottom, c.right, c.bottom, (unsigned long long)code, (long long)hit);
}

/* A 32-bit DIB section to draw into, filled with `fill`. */
static HDC dib_dc(int w, int h, DWORD fill, DWORD **bits)
{
    BITMAPINFO bi = {{sizeof(BITMAPINFOHEADER), w, -h, 1, 32, BI_RGB}};
    HDC dc = CreateCompatibleDC(NULL);
    HBITMAP b = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, (void **)bits, NULL, 0);
    SelectObject(dc, b);
    for (int i = 0; i < w * h; i++)
        (*bits)[i] = fill;
    return dc;
}

static void free_dib(HDC dc)
{
    HBITMAP b = (HBITMAP)GetCurrentObject(dc, OBJ_BITMAP);
    DeleteDC(dc);
    DeleteObject(b);
}

/* Prints a DIB's pixels, a letter for each colour (in order of first
   appearance; the colours are listed after). */
static void print_pixels(const DWORD *bits, int w, int h)
{
    DWORD seen[64];
    int n = 0;
    for (int y = 0; y < h; y++) {
        char row[128];
        for (int x = 0; x < w; x++) {
            DWORD c = bits[y * w + x] & 0xFFFFFF;
            int i = 0;
            while (i < n && seen[i] != c)
                i++;
            if (i == n && n < 64)
                seen[n++] = c;
            row[x] = (char)(i < 26 ? 'a' + i : i < 52 ? 'A' + i - 26 : '#');
        }
        row[w] = 0;
        printf("  %s\n", row);
    }
    printf("  colours:");
    for (int i = 0; i < n; i++)
        printf(" %c=%06lx", i < 26 ? 'a' + i : 'A' + i - 26, (unsigned long)seen[i]);
    printf("\n");
}

static void icon_info(const char *what, HICON i)
{
    ICONINFO ii;
    if (!i) {
        printf("%s: null\n", what);
        return;
    }
    if (!GetIconInfo(i, &ii)) {
        printf("%s: GetIconInfo failed (%lu)\n", what, GetLastError());
        return;
    }
    BITMAP c = {0}, m = {0};
    if (ii.hbmColor)
        GetObjectA(ii.hbmColor, sizeof c, &c);
    GetObjectA(ii.hbmMask, sizeof m, &m);
    printf("%s: icon %d hotspot %lu %lu color %ldx%ld %u bpp mask %ldx%ld %u bpp\n", what, ii.fIcon, ii.xHotspot, ii.yHotspot, c.bmWidth, c.bmHeight,
           c.bmBitsPixel, m.bmWidth, m.bmHeight, m.bmBitsPixel);
    if (ii.hbmColor)
        DeleteObject(ii.hbmColor);
    DeleteObject(ii.hbmMask);
}

static void bitmap_info(const char *what, HBITMAP b)
{
    BITMAP o = {0};
    if (!b) {
        printf("%s: null (error %lu)\n", what, GetLastError());
        return;
    }
    GetObjectA(b, sizeof o, &o);
    printf("%s: %ldx%ld %u bpp %u planes\n", what, o.bmWidth, o.bmHeight, o.bmBitsPixel, o.bmPlanes);
}

int main(void)
{
    HINSTANCE exe = GetModuleHandleA(NULL);
    cl_setup();

    printf("-- resources\n");
    HICON icon = LoadIconA(exe, "TESTICON");
    icon_info("LoadIcon TESTICON", icon);
    HICON icon2 = LoadIconA(exe, MAKEINTRESOURCEA(201));
    icon_info("LoadIcon 201", icon2);
    printf("LoadIcon twice gives the same handle: %d\n", LoadIconA(exe, "TESTICON") == icon);
    SetLastError(0);
    HICON none = LoadIconA(exe, "NOSUCH");
    printf("LoadIcon NOSUCH: %s (error %lu)\n", none ? "some" : "null", GetLastError());
    HICON smallic = (HICON)LoadImageA(exe, "TESTICON", IMAGE_ICON, 16, 16, 0);
    icon_info("LoadImage 16", smallic);
    HICON big = (HICON)LoadImageA(exe, "TESTICON", IMAGE_ICON, 0, 0, LR_DEFAULTSIZE);
    icon_info("LoadImage default size", big);
    HICON native = (HICON)LoadImageA(exe, "TESTICON", IMAGE_ICON, 0, 0, 0);
    icon_info("LoadImage size 0", native);
    HBITMAP bmp = LoadBitmapA(exe, "TESTBMP");
    bitmap_info("LoadBitmap TESTBMP", bmp);
    HBITMAP bmp2 = (HBITMAP)LoadImageA(exe, MAKEINTRESOURCEA(202), IMAGE_BITMAP, 0, 0, 0);
    bitmap_info("LoadImage bitmap 202", bmp2);
    HBITMAP bmp3 = (HBITMAP)LoadImageA(exe, "TESTBMP", IMAGE_BITMAP, 0, 0, LR_CREATEDIBSECTION);
    bitmap_info("LoadImage bitmap DIB section", bmp3);
    SetLastError(0);
    HBITMAP nob = LoadBitmapA(exe, "NOSUCH");
    printf("LoadBitmap NOSUCH: %s (error %lu)\n", nob ? "some" : "null", GetLastError());
    HICON copy = (HICON)CopyImage(icon, IMAGE_ICON, 0, 0, 0);
    icon_info("CopyImage", copy);
    printf("DestroyIcon copy: %d\n", DestroyIcon(copy));
    printf("DestroyIcon small: %d\n", DestroyIcon(smallic));

    printf("-- drawing icons\n");
    DWORD *bits;
    HDC dc = dib_dc(36, 36, 0x00336699, &bits);
    printf("DrawIconEx normal: %d\n", DrawIconEx(dc, 2, 2, icon, 32, 32, 0, NULL, DI_NORMAL));
    print_pixels(bits, 36, 36);
    free_dib(dc);
    dc = dib_dc(20, 20, 0x00336699, &bits);
    HICON s16 = (HICON)LoadImageA(exe, "TESTICON", IMAGE_ICON, 16, 16, 0);
    printf("DrawIconEx 16 normal: %d\n", DrawIconEx(dc, 2, 2, s16, 16, 16, 0, NULL, DI_NORMAL));
    print_pixels(bits, 20, 20);
    free_dib(dc);
    dc = dib_dc(20, 20, 0x00336699, &bits);
    printf("DrawIconEx 16 mask: %d\n", DrawIconEx(dc, 2, 2, s16, 16, 16, 0, NULL, DI_MASK));
    print_pixels(bits, 20, 20);
    free_dib(dc);
    dc = dib_dc(20, 20, 0x00336699, &bits);
    printf("DrawIconEx 16 image: %d\n", DrawIconEx(dc, 2, 2, s16, 16, 16, 0, NULL, DI_IMAGE));
    print_pixels(bits, 20, 20);
    free_dib(dc);
    dc = dib_dc(36, 36, 0x00FFFFFF, &bits);
    printf("DrawIcon: %d\n", DrawIcon(dc, 1, 3, icon));
    print_pixels(bits, 36, 36);
    free_dib(dc);
    DestroyIcon(s16);

    printf("-- 24 bits with a colour table (biClrUsed)\n");
    {
        HICON ui = (HICON)LoadImageA(exe, "USEDICON", IMAGE_ICON, 16, 16, 0);
        icon_info("LoadImage USEDICON", ui);
        dc = dib_dc(20, 20, 0x00336699, &bits);
        printf("DrawIconEx: %d\n", DrawIconEx(dc, 2, 2, ui, 16, 16, 0, NULL, DI_NORMAL));
        print_pixels(bits, 20, 20);
        free_dib(dc);
        DestroyIcon(ui);
        for (int k = 0; k < 2; k++) {
            HBITMAP ub = k ? (HBITMAP)LoadImageA(exe, "USEDBMP", IMAGE_BITMAP, 0, 0, LR_CREATEDIBSECTION) : LoadBitmapA(exe, "USEDBMP");
            bitmap_info(k ? "LoadImage USEDBMP DIB section" : "LoadBitmap USEDBMP", ub);
            dc = dib_dc(8, 6, 0, &bits);
            HDC s2 = CreateCompatibleDC(NULL);
            HGDIOBJ o2 = SelectObject(s2, ub);
            BitBlt(dc, 0, 0, 8, 6, s2, 0, 0, SRCCOPY);
            SelectObject(s2, o2);
            DeleteDC(s2);
            print_pixels(bits, 8, 6);
            free_dib(dc);
            DeleteObject(ub);
        }
    }

    printf("-- the bitmap's pixels\n");
    dc = dib_dc(24, 12, 0, &bits);
    HDC src = CreateCompatibleDC(NULL);
    HGDIOBJ old = SelectObject(src, bmp);
    BitBlt(dc, 0, 0, 24, 12, src, 0, 0, SRCCOPY);
    SelectObject(src, old);
    DeleteDC(src);
    for (int y = 0; y < 12; y++) {
        printf(" ");
        for (int x = 0; x < 24; x++)
            printf(" %06lx", (unsigned long)(bits[y * 24 + x] & 0xFFFFFF));
        printf("\n");
    }
    free_dib(dc);

    printf("-- creating statics\n");
    HWND left = make_static("Left &text", SS_LEFT, 10, 10, 201, "left");
    HWND center = make_static("Center", SS_CENTER | SS_NOTIFY, 80, 10, 202, "center");
    HWND right = make_static("Right", SS_RIGHT, 150, 10, 203, "right");
    HWND simple = make_static("Simple", SS_SIMPLE, 220, 10, 204, "simple");
    HWND nowrap = make_static("No wrap", SS_LEFTNOWORDWRAP, 290, 10, 205, "nowrap");
    HWND ic = make_static("TESTICON", SS_ICON, 10, 40, 206, "ic");
    HWND icnum = make_static("#201", SS_ICON | SS_NOTIFY, 80, 40, 207, "icnum");
    HWND icnone = make_static("NOSUCH", SS_ICON, 150, 40, 208, "icnone");
    HWND iccenter = make_static("TESTICON", SS_ICON | SS_CENTERIMAGE, 220, 40, 209, "iccenter");
    HWND icreal = make_static("TESTICON", SS_ICON | SS_REALSIZEIMAGE, 290, 40, 210, "icreal");
    HWND bm = make_static("TESTBMP", SS_BITMAP, 10, 90, 211, "bm");
    HWND bmcenter = make_static("TESTBMP", SS_BITMAP | SS_CENTERIMAGE, 80, 90, 212, "bmcenter");
    HWND bmnone = make_static("", SS_BITMAP, 150, 90, 213, "bmnone");
    HWND black = make_static("", SS_BLACKRECT, 10, 120, 214, "black");
    HWND gray = make_static("", SS_GRAYRECT, 80, 120, 215, "gray");
    HWND white = make_static("", SS_WHITERECT, 150, 120, 216, "white");
    HWND bframe = make_static("", SS_BLACKFRAME, 220, 120, 217, "bframe");
    HWND gframe = make_static("", SS_GRAYFRAME, 290, 120, 218, "gframe");
    HWND wframe = make_static("", SS_WHITEFRAME, 10, 150, 219, "wframe");
    HWND ehorz = make_static("", SS_ETCHEDHORZ, 80, 150, 220, "ehorz");
    HWND evert = make_static("", SS_ETCHEDVERT, 150, 150, 221, "evert");
    HWND eframe = make_static("", SS_ETCHEDFRAME, 220, 150, 222, "eframe");
    HWND owner = make_static("Owner", SS_OWNERDRAW | SS_NOTIFY, 290, 150, 223, "owner");
    HWND sunken = make_static("Sunken", SS_SUNKEN, 10, 180, 224, "sunken");
    HWND ellipsis = make_static("A long text that ends", SS_ENDELLIPSIS, 80, 180, 225, "ellipsis");
    HWND noprefix = make_static("A&B", SS_NOPREFIX, 150, 180, 226, "noprefix");
    HWND user = make_static("User", SS_USERITEM, 220, 180, 227, "user");
    HWND all[] = {left, center, right, simple, nowrap, ic, icnum, icnone, iccenter, icreal, bm, bmcenter, bmnone, black, gray, white, bframe,
                  gframe, wframe, ehorz, evert, eframe, owner, sunken, ellipsis, noprefix, user};
    int n = (int)(sizeof all / sizeof all[0]);
    for (int i = 0; i < n; i++)
        describe(all[i]);

    printf("-- images\n");
    printf("ic STM_GETICON %s\n", SendMessageA(ic, STM_GETICON, 0, 0) == (LRESULT)icon ? "the loaded icon" : SendMessageA(ic, STM_GETICON, 0, 0) ? "other" : "null");
    printf("ic STM_GETIMAGE icon %s\n", SendMessageA(ic, STM_GETIMAGE, IMAGE_ICON, 0) == (LRESULT)icon ? "the loaded icon" : "other");
    printf("ic STM_GETIMAGE bitmap %s\n", SendMessageA(ic, STM_GETIMAGE, IMAGE_BITMAP, 0) ? "some" : "null");
    printf("icnone STM_GETICON %s\n", SendMessageA(icnone, STM_GETICON, 0, 0) ? "some" : "null");
    printf("bm STM_GETIMAGE bitmap %s\n", SendMessageA(bm, STM_GETIMAGE, IMAGE_BITMAP, 0) ? "some" : "null");
    printf("bm STM_GETIMAGE icon %s\n", SendMessageA(bm, STM_GETIMAGE, IMAGE_ICON, 0) ? "some" : "null");
    printf("left STM_GETICON %s\n", SendMessageA(left, STM_GETICON, 0, 0) ? "some" : "null");
    LRESULT r = SendMessageA(icnone, STM_SETICON, (WPARAM)icon2, 0);
    printf("icnone STM_SETICON = %s\n", r ? "some" : "null");
    describe(icnone);
    r = SendMessageA(icnone, STM_SETICON, (WPARAM)icon, 0);
    printf("icnone STM_SETICON again = %s\n", r == (LRESULT)icon2 ? "the old icon" : r ? "other" : "null");
    r = SendMessageA(icnone, STM_SETIMAGE, IMAGE_ICON, (LPARAM)icon2);
    printf("icnone STM_SETIMAGE icon = %s\n", r == (LRESULT)icon ? "the old icon" : r ? "other" : "null");
    r = SendMessageA(icnone, STM_SETIMAGE, IMAGE_BITMAP, (LPARAM)bmp2);
    printf("icnone STM_SETIMAGE bitmap = %s\n", r ? "some" : "null");
    r = SendMessageA(bmnone, STM_SETIMAGE, IMAGE_BITMAP, (LPARAM)bmp2);
    printf("bmnone STM_SETIMAGE bitmap = %s\n", r ? "some" : "null");
    describe(bmnone);
    r = SendMessageA(bmnone, STM_SETIMAGE, IMAGE_BITMAP, 0);
    printf("bmnone STM_SETIMAGE null = %s\n", r == (LRESULT)bmp2 ? "the old bitmap" : r ? "other" : "null");
    describe(bmnone);
    r = SendMessageA(left, STM_SETIMAGE, IMAGE_BITMAP, (LPARAM)bmp2);
    printf("left STM_SETIMAGE bitmap = %s\n", r ? "some" : "null");
    r = SendMessageA(ic, WM_SETTEXT, 0, (LPARAM) "#201");
    printf("ic WM_SETTEXT #201 = %lld, icon %s\n", (long long)r, SendMessageA(ic, STM_GETICON, 0, 0) == (LRESULT)icon2 ? "201's" : "other");
    describe(ic);

    printf("-- text\n");
    cl_text(left);
    SetWindowTextA(left, "Changed");
    cl_text(left);
    cl_text(ic);
    cl_text(bm);
    cl_send(center, "WM_SETTEXT", WM_SETTEXT, 0, (LPARAM) "x");

    printf("-- notifications\n");
    for (int i = 0; i < n; i++)
        cl_subclass(all[i]);
    cl_sub_on = 1;
    cl_sub_input = 1;
    cl_click(left, 3, 3);
    cl_click(center, 3, 3);
    SendMessageA(center, WM_LBUTTONDBLCLK, MK_LBUTTON, cl_pt(3, 3));
    SendMessageA(center, WM_LBUTTONUP, 0, cl_pt(3, 3));
    SendMessageA(center, WM_RBUTTONDOWN, MK_RBUTTON, cl_pt(3, 3));
    SendMessageA(center, WM_RBUTTONUP, 0, cl_pt(3, 3));
    cl_click(icnum, 3, 3);
    cl_click(owner, 3, 3);
    EnableWindow(center, FALSE);
    EnableWindow(center, TRUE);
    EnableWindow(left, FALSE);
    EnableWindow(left, TRUE);
    SetFocus(center);
    printf("focus %s\n", wl(GetFocus()));
    cl_key(center, VK_SPACE, ' ');
    SetFocus(NULL);
    cl_sub_input = 0;

    printf("-- painting\n");
    cl_print_colors = 1;
    ShowWindow(cl_parent, SW_SHOWNOACTIVATE);
    UpdateWindow(cl_parent);
    printf("(after UpdateWindow)\n");
    cl_sub_paint = 1;
    InvalidateRect(owner, NULL, TRUE);
    UpdateWindow(owner);
    SetWindowTextA(owner, "Owner 2");
    UpdateWindow(owner);
    EnableWindow(owner, FALSE);
    UpdateWindow(owner);
    EnableWindow(owner, TRUE);
    UpdateWindow(owner);
    SetWindowTextA(left, "Left again");
    UpdateWindow(left);
    InvalidateRect(ic, NULL, TRUE);
    UpdateWindow(ic);
    cl_sub_paint = 0;
    cl_sub_on = 0;
    cl_print_colors = 0;
    DestroyWindow(cl_parent);
    printf("DestroyIcon of a shared icon: %d\n", DestroyIcon(icon));
    printf("DeleteObject bitmap: %d\n", DeleteObject(bmp));
    printf("done\n");
    return 0;
}
