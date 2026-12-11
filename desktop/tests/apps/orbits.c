/* Orbits: a GDI animation, written the way an ordinary Win32 program is
   written (one of the real programs of the desktop's exit tests; nothing
   of OpOS in it).

   A timer (SetTimer, 16 ms) moves the picture on by a frame; each frame
   is drawn whole into a back buffer (a 32-bit DIB section selected into a
   memory DC, made again when the window's size changes) and copied to the
   window with one BitBlt in WM_PAINT (WM_ERASEBKGND does nothing, so
   nothing flickers). A frame is a sky of FillRect bands, stars of
   SetPixel, a grid of 1-pixel lines, a sun of ellipses with no pen, three
   orbits (ellipses with no brush) and their planets (ellipses with a pen
   and a brush), a moon, a turning star (Polygon with a hatched brush), a
   wave (Polyline), a comet blitted through a monochrome mask (SRCAND,
   then SRCPAINT) and blown up in a magnifier (StretchBlt, two sizes), and
   labels in two fonts (DrawText, TextOut). Everything in a frame follows
   from the frame's number and the window's size, never from the time.

   The menu and keys pause the animation (Space), step it a frame (Right),
   start it again from frame 0 (Home), turn the labels off and on (L) and
   save the frame as a BMP file next to the program (Ctrl+S).

   It measures itself: every 120 frames it says how many frames a second
   it showed, how long apart the timer's frames came, and how long drawing
   a frame and copying it to the window took, and puts the frame rate in
   its title. It says that, and what it does, on its standard output
   ("orbits: ..."), when it has one. */
// libs: user32 gdi32
// subsystem: windows
#define _CRT_SECURE_NO_WARNINGS
#include <windows.h>
#include <stdarg.h>
#include <stdio.h>
#include <string.h>
#include "orbits.h"

#define CLASS_NAME L"OrbitsWindow"
#define TIMER_ID 1
#define TIMER_MS 16
#define STATS_FRAMES 120
#define SPRITE 24

/* sin(i/256 of a turn) * 4096 for the first quarter turn. */
static const short QUARTER[65] = {0,    101,  201,  301,  401,  501,  601,  700,  799,  897,  995,  1092, 1189, 1285, 1380, 1474, 1567,
                                  1660, 1751, 1842, 1931, 2019, 2106, 2191, 2276, 2359, 2440, 2520, 2598, 2675, 2751, 2824, 2896, 2967,
                                  3035, 3102, 3166, 3229, 3290, 3349, 3406, 3461, 3513, 3564, 3612, 3659, 3703, 3745, 3784, 3822, 3857,
                                  3889, 3920, 3948, 3973, 3996, 4017, 4036, 4052, 4065, 4076, 4085, 4091, 4095, 4096};

static int sin4096(int a)
{
    a &= 255;
    if (a < 64)
        return QUARTER[a];
    if (a < 128)
        return QUARTER[128 - a];
    if (a < 192)
        return -QUARTER[a - 128];
    return -QUARTER[256 - a];
}

static int cos4096(int a)
{
    return sin4096(a + 64);
}

static const struct {
    int rx, ry, speed, phase, size;
    COLORREF color;
    const WCHAR *name;
} PLANETS[3] = {
    {96, 58, 3, 0, 9, RGB(0xE8, 0x8A, 0x5A), L"Ember"},
    {158, 94, 2, 90, 15, RGB(0x4C, 0x9D, 0xF0), L"Tide"},
    {222, 132, 1, 170, 11, RGB(0x8F, 0xD1, 0x6E), L"Fern"},
};

static HINSTANCE inst;
static HWND win;
static HDC mem, sprite_dc, mask_dc;
static HBITMAP back, old_back, sprite, old_sprite, mask, old_mask;
static int bw, bh;
static HFONT title_font, label_font;
static int frame, paused, labels = 1, dirty = 1, counted;
static LARGE_INTEGER freq;
/* The statistics of the frames since the last report. */
static LONGLONG first_tick, last_tick, interval_sum, interval_max, draw_sum, draw_max, copy_sum, copy_max;
static int stat_frames, stat_first;

static void say(const char *fmt, ...)
{
    char line[600];
    DWORD done;
    int n;
    va_list a;
    HANDLE out = GetStdHandle(STD_OUTPUT_HANDLE);
    if (out == NULL || out == INVALID_HANDLE_VALUE)
        return;
    strcpy(line, "orbits: ");
    va_start(a, fmt);
    n = vsnprintf(line + 8, sizeof line - 11, fmt, a);
    va_end(a);
    if (n < 0 || n > (int)sizeof line - 11)
        n = (int)sizeof line - 11;
    n += 8;
    line[n++] = '\r';
    line[n++] = '\n';
    WriteFile(out, line, n, &done, NULL);
}

static LONGLONG now(void)
{
    LARGE_INTEGER t;
    QueryPerformanceCounter(&t);
    return t.QuadPart;
}

/* Ticks of the performance counter as "12.34" milliseconds. */
static const char *ms(LONGLONG ticks, char *buf)
{
    LONGLONG us = ticks * 1000000 / freq.QuadPart;
    wsprintfA(buf, "%d.%02d", (int)(us / 1000), (int)(us % 1000 / 10));
    return buf;
}

static void set_title(void)
{
    WCHAR t[64];
    if (paused)
        lstrcpyW(t, L"Orbits - paused");
    else
        lstrcpyW(t, L"Orbits");
    SetWindowTextW(win, t);
}

static void reset_stats(void)
{
    stat_frames = 0;
    interval_sum = interval_max = draw_sum = draw_max = copy_sum = copy_max = 0;
}

static void report(void)
{
    char a[16], b[16], c[16], d[16], e[16], f[16];
    WCHAR t[64];
    LONGLONG span = last_tick - first_tick;
    int fps10 = span > 0 ? (int)((LONGLONG)(STATS_FRAMES - 1) * freq.QuadPart * 10 / span) : 0;
    say("frames %d to %d: %d.%d fps; timer every %s ms (longest %s); drawing %s ms (longest %s); copying %s ms (longest %s)", stat_first,
        stat_first + STATS_FRAMES - 1, fps10 / 10, fps10 % 10, ms(interval_sum / (STATS_FRAMES - 1), a), ms(interval_max, b),
        ms(draw_sum / STATS_FRAMES, c), ms(draw_max, d), ms(copy_sum / STATS_FRAMES, e), ms(copy_max, f));
    wsprintfW(t, L"Orbits - %d.%d fps", fps10 / 10, fps10 % 10);
    SetWindowTextW(win, t);
    reset_stats();
}

/* The comet: a round head fading into a tail, on black, and its mask
   (1 where the background shows through). */
static void make_sprite(void)
{
    BITMAPINFO bi;
    DWORD *px;
    BYTE mbits[SPRITE * 4];
    int x, y;
    memset(&bi, 0, sizeof bi);
    bi.bmiHeader.biSize = sizeof bi.bmiHeader;
    bi.bmiHeader.biWidth = SPRITE;
    bi.bmiHeader.biHeight = -SPRITE;
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    bi.bmiHeader.biCompression = BI_RGB;
    sprite = CreateDIBSection(NULL, &bi, DIB_RGB_COLORS, (void **)&px, NULL, 0);
    memset(mbits, 0, sizeof mbits);
    for (y = 0; y < SPRITE; y++) {
        for (x = 0; x < SPRITE; x++) {
            int dx = x - 16, dy = y - 12, d2 = dx * dx + dy * dy;
            DWORD c = 0;
            if (d2 <= 36) {
                /* A DIB's pixel is 0x00RRGGBB. */
                int k = 255 - d2 * 3;
                c = (DWORD)((k << 16) | (k << 8) | 255);
            } else if (x < 16 && dy * dy * 16 <= (16 - x) * (16 - x) / 2 + 4) {
                int k = 40 + x * 10;
                c = (DWORD)((k / 2 << 16) | (k << 8) | k);
            }
            px[y * SPRITE + x] = c;
            if (c == 0)
                mbits[y * 4 + x / 8] |= (BYTE)(0x80 >> (x % 8));
        }
    }
    mask = CreateBitmap(SPRITE, SPRITE, 1, 1, mbits);
    sprite_dc = CreateCompatibleDC(NULL);
    mask_dc = CreateCompatibleDC(NULL);
    old_sprite = SelectObject(sprite_dc, sprite);
    old_mask = SelectObject(mask_dc, mask);
}

/* A back buffer of w by h (none for an empty size). */
static void make_back(int w, int h)
{
    BITMAPINFO bi;
    void *bits;
    if (back) {
        SelectObject(mem, old_back);
        DeleteObject(back);
        back = NULL;
    }
    bw = bh = 0;
    if (w <= 0 || h <= 0)
        return;
    memset(&bi, 0, sizeof bi);
    bi.bmiHeader.biSize = sizeof bi.bmiHeader;
    bi.bmiHeader.biWidth = w;
    bi.bmiHeader.biHeight = -h;
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    bi.bmiHeader.biCompression = BI_RGB;
    back = CreateDIBSection(mem, &bi, DIB_RGB_COLORS, &bits, NULL, 0);
    if (back == NULL) {
        say("CreateDIBSection %dx%d failed: error %lu", w, h, GetLastError());
        return;
    }
    old_back = SelectObject(mem, back);
    bw = w;
    bh = h;
    dirty = 1;
}

static void render(void)
{
    RECT r;
    POINT star[10], wave[64];
    int i, y, n, cx = bw / 2, cy = bh / 2 - 6;
    unsigned seed = 12345;
    HPEN grid = CreatePen(PS_SOLID, 1, RGB(0x2A, 0x4A, 0x78));
    HPEN ring = CreatePen(PS_SOLID, 1, RGB(0x5A, 0x68, 0x90));
    HPEN dark = CreatePen(PS_SOLID, 1, RGB(0x10, 0x14, 0x24));
    HPEN gold = CreatePen(PS_SOLID, 1, RGB(0xF7, 0xC9, 0x4A));
    HPEN aqua = CreatePen(PS_SOLID, 1, RGB(0x5C, 0xE0, 0xD0));
    HPEN frame_pen = CreatePen(PS_SOLID, 3, RGB(0xC8, 0xD0, 0xE8));
    HBRUSH hatch = CreateHatchBrush(HS_DIAGCROSS, RGB(0xF7, 0xC9, 0x4A));
    HGDIOBJ old_pen = SelectObject(mem, GetStockObject(NULL_PEN));
    HGDIOBJ old_brush = SelectObject(mem, GetStockObject(NULL_BRUSH));
    HGDIOBJ old_font;

    /* The sky, darker at the top. */
    for (y = 0; y < bh; y += 4) {
        int t = bh > 1 ? y * 255 / (bh - 1) : 0;
        HBRUSH b = CreateSolidBrush(RGB(8 + t * 22 / 255, 12 + t * 34 / 255, 36 + t * 56 / 255));
        SetRect(&r, 0, y, bw, y + 4);
        FillRect(mem, &r, b);
        DeleteObject(b);
    }
    /* Stars that twinkle. */
    for (i = 0; i < 90; i++) {
        int x, sy, k;
        seed = seed * 1103515245u + 12345u;
        x = (int)((seed >> 8) % (unsigned)bw);
        seed = seed * 1103515245u + 12345u;
        sy = (int)((seed >> 8) % (unsigned)(bh * 3 / 4 + 1));
        k = 110 + (i * 37 + frame * 5) % 146;
        SetPixel(mem, x, sy, RGB(k, k, k < 200 ? k + 40 : 255));
    }
    /* A grid on the ground, moving towards the viewer. */
    SelectObject(mem, grid);
    for (y = bh * 3 / 4 + (frame % 12); y < bh; y += 12) {
        MoveToEx(mem, 0, y, NULL);
        LineTo(mem, bw, y);
    }
    for (i = -(frame % 40); i < bw; i += 40) {
        MoveToEx(mem, i, bh * 3 / 4, NULL);
        LineTo(mem, i, bh);
    }
    /* The sun: three glows and the disc, without a pen. */
    SelectObject(mem, GetStockObject(NULL_PEN));
    for (i = 0; i < 4; i++) {
        static const COLORREF glow[4] = {RGB(0x3A, 0x2A, 0x30), RGB(0x6A, 0x46, 0x30), RGB(0xC0, 0x7A, 0x28), RGB(0xFF, 0xD0, 0x50)};
        int rr = 44 - i * 9 + (i == 0 ? sin4096(frame * 4) * 4 / 4096 : 0);
        HBRUSH b = CreateSolidBrush(glow[i]);
        SelectObject(mem, b);
        Ellipse(mem, cx - rr, cy - rr, cx + rr + 1, cy + rr + 1);
        SelectObject(mem, GetStockObject(NULL_BRUSH));
        DeleteObject(b);
    }
    /* The orbits. */
    SelectObject(mem, ring);
    SelectObject(mem, GetStockObject(NULL_BRUSH));
    for (i = 0; i < 3; i++)
        Ellipse(mem, cx - PLANETS[i].rx, cy - PLANETS[i].ry, cx + PLANETS[i].rx, cy + PLANETS[i].ry);
    /* The planets, and a moon going round the second. */
    SelectObject(mem, dark);
    for (i = 0; i < 3; i++) {
        int a = frame * PLANETS[i].speed + PLANETS[i].phase, s = PLANETS[i].size;
        int x = cx + PLANETS[i].rx * cos4096(a) / 4096, py = cy + PLANETS[i].ry * sin4096(a) / 4096;
        HBRUSH b = CreateSolidBrush(PLANETS[i].color);
        SelectObject(mem, b);
        Ellipse(mem, x - s, py - s, x + s, py + s);
        if (i == 1) {
            int mx = x + 26 * cos4096(frame * 7) / 4096, my = py + 26 * sin4096(frame * 7) / 4096;
            SelectObject(mem, GetStockObject(LTGRAY_BRUSH));
            Ellipse(mem, mx - 4, my - 4, mx + 4, my + 4);
        }
        SelectObject(mem, GetStockObject(NULL_BRUSH));
        DeleteObject(b);
        if (labels) {
            old_font = SelectObject(mem, label_font);
            SetBkMode(mem, TRANSPARENT);
            SetTextColor(mem, RGB(0xD8, 0xE0, 0xF0));
            TextOutW(mem, x + s + 4, py - 8, PLANETS[i].name, lstrlenW(PLANETS[i].name));
            SelectObject(mem, old_font);
        }
    }
    /* A turning star with a hatched brush. */
    for (i = 0; i < 10; i++) {
        int a = frame * 2 + i * 128 / 5, rr = i % 2 ? 15 : 36;
        star[i].x = 64 + rr * cos4096(a) / 4096;
        star[i].y = 70 + rr * sin4096(a) / 4096;
    }
    SelectObject(mem, gold);
    SelectObject(mem, hatch);
    SetBkMode(mem, OPAQUE);
    SetBkColor(mem, RGB(0x30, 0x24, 0x40));
    Polygon(mem, star, 10);
    SelectObject(mem, GetStockObject(NULL_BRUSH));
    /* A wave along the bottom. */
    n = bw / 10 + 1;
    if (n > 64)
        n = 64;
    for (i = 0; i < n; i++) {
        wave[i].x = i * 10;
        wave[i].y = bh - 24 + 10 * sin4096(i * 9 + frame * 6) / 4096;
    }
    SelectObject(mem, aqua);
    Polyline(mem, wave, n);
    /* The comet: its mask ANDed, then the comet ORed in. A monochrome
       source's 0 bits take the text colour and its 1 bits the background
       colour: black and white here. */
    {
        int span = bw + SPRITE * 2, x = (frame * 3) % span - SPRITE, cy2 = bh / 5 + 20 * sin4096(frame * 2) / 4096;
        SetTextColor(mem, RGB(0, 0, 0));
        SetBkColor(mem, RGB(0xFF, 0xFF, 0xFF));
        BitBlt(mem, x, cy2, SPRITE, SPRITE, mask_dc, 0, 0, SRCAND);
        BitBlt(mem, x, cy2, SPRITE, SPRITE, sprite_dc, 0, 0, SRCPAINT);
    }
    /* The magnifier: the comet three times and five thirds as big. */
    {
        int zx = bw - 96, zy = 12;
        SelectObject(mem, frame_pen);
        SelectObject(mem, GetStockObject(BLACK_BRUSH));
        Rectangle(mem, zx - 4, zy - 4, zx + 76, zy + 120);
        SetStretchBltMode(mem, COLORONCOLOR);
        StretchBlt(mem, zx, zy, SPRITE * 3, SPRITE * 3, sprite_dc, 0, 0, SPRITE, SPRITE, SRCCOPY);
        StretchBlt(mem, zx + 16, zy + 74, 40, 40, sprite_dc, 0, 0, SPRITE, SPRITE, SRCCOPY);
    }
    if (labels) {
        WCHAR text[32];
        SetBkMode(mem, TRANSPARENT);
        SetTextColor(mem, RGB(0xF0, 0xF3, 0xF8));
        old_font = SelectObject(mem, title_font);
        SetRect(&r, 0, 4, bw, 36);
        DrawTextW(mem, L"Orbits", -1, &r, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        SelectObject(mem, label_font);
        wsprintfW(text, L"Frame %d", frame);
        TextOutW(mem, 10, bh - 52, text, lstrlenW(text));
        SelectObject(mem, old_font);
    }
    SelectObject(mem, old_pen);
    SelectObject(mem, old_brush);
    DeleteObject(grid);
    DeleteObject(ring);
    DeleteObject(dark);
    DeleteObject(gold);
    DeleteObject(aqua);
    DeleteObject(frame_pen);
    DeleteObject(hatch);
}

static void paint(HWND h)
{
    PAINTSTRUCT ps;
    HDC dc = BeginPaint(h, &ps);
    LONGLONG t0, t1, t2;
    if (bw > 0 && bh > 0) {
        t0 = now();
        if (dirty) {
            render();
            dirty = 0;
        }
        t1 = now();
        BitBlt(dc, 0, 0, bw, bh, mem, 0, 0, SRCCOPY);
        t2 = now();
        if (counted) {
            counted = 0;
            draw_sum += t1 - t0;
            copy_sum += t2 - t1;
            if (t1 - t0 > draw_max)
                draw_max = t1 - t0;
            if (t2 - t1 > copy_max)
                copy_max = t2 - t1;
            if (++stat_frames == STATS_FRAMES)
                report();
        }
    }
    EndPaint(h, &ps);
}

/* The frame as a 32-bit BMP file next to the program. */
static void save_frame(void)
{
    WCHAR path[MAX_PATH], *slash;
    char name[32];
    BITMAPFILEHEADER fh;
    BITMAPINFOHEADER ih;
    DIBSECTION ds;
    DWORD done;
    HANDLE f;
    int y;
    if (bw == 0 || GetObjectW(back, sizeof ds, &ds) != sizeof ds)
        return;
    GdiFlush();
    wsprintfA(name, "orbits-%04d.bmp", frame);
    GetModuleFileNameW(NULL, path, MAX_PATH);
    slash = wcsrchr(path, L'\\');
    MultiByteToWideChar(CP_ACP, 0, name, -1, slash ? slash + 1 : path, 32);
    f = CreateFileW(path, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, NULL);
    if (f == INVALID_HANDLE_VALUE) {
        say("cannot save %s: error %lu", name, GetLastError());
        return;
    }
    memset(&fh, 0, sizeof fh);
    memset(&ih, 0, sizeof ih);
    ih.biSize = sizeof ih;
    ih.biWidth = bw;
    ih.biHeight = bh;
    ih.biPlanes = 1;
    ih.biBitCount = 32;
    ih.biCompression = BI_RGB;
    ih.biSizeImage = (DWORD)bw * bh * 4;
    fh.bfType = 0x4D42;
    fh.bfOffBits = sizeof fh + sizeof ih;
    fh.bfSize = fh.bfOffBits + ih.biSizeImage;
    WriteFile(f, &fh, sizeof fh, &done, NULL);
    WriteFile(f, &ih, sizeof ih, &done, NULL);
    for (y = bh - 1; y >= 0; y--)
        WriteFile(f, (BYTE *)ds.dsBm.bmBits + (size_t)y * ds.dsBm.bmWidthBytes, bw * 4, &done, NULL);
    CloseHandle(f);
    say("saved frame %d as %s (%dx%d)", frame, name, bw, bh);
}

static void command(HWND h, int id)
{
    switch (id) {
    case IDM_SAVE:
        save_frame();
        break;
    case IDM_EXIT:
        DestroyWindow(h);
        break;
    case IDM_PAUSE:
        paused = !paused;
        say("%s at frame %d", paused ? "paused" : "resumed", frame);
        CheckMenuItem(GetMenu(h), IDM_PAUSE, MF_BYCOMMAND | (paused ? MF_CHECKED : MF_UNCHECKED));
        reset_stats();
        set_title();
        break;
    case IDM_STEP:
        if (!paused) {
            paused = 1;
            CheckMenuItem(GetMenu(h), IDM_PAUSE, MF_BYCOMMAND | MF_CHECKED);
            set_title();
        }
        frame++;
        dirty = 1;
        say("frame %d", frame);
        InvalidateRect(h, NULL, FALSE);
        break;
    case IDM_RESTART:
        frame = 0;
        dirty = 1;
        reset_stats();
        set_title();
        say("restarted");
        InvalidateRect(h, NULL, FALSE);
        break;
    case IDM_LABELS:
        labels = !labels;
        dirty = 1;
        CheckMenuItem(GetMenu(h), IDM_LABELS, MF_BYCOMMAND | (labels ? MF_CHECKED : MF_UNCHECKED));
        say("labels %s", labels ? "on" : "off");
        InvalidateRect(h, NULL, FALSE);
        break;
    case IDM_ABOUT:
        MessageBoxW(h, L"Orbits 1.0\n\nA GDI animation drawn into a back buffer and copied to the window each frame.", L"About Orbits",
                    MB_OK | MB_ICONINFORMATION);
        break;
    }
}

static LRESULT CALLBACK window_proc(HWND h, UINT msg, WPARAM wp, LPARAM lp)
{
    switch (msg) {
    case WM_CREATE:
        mem = CreateCompatibleDC(NULL);
        make_sprite();
        title_font = CreateFontW(-20, 0, 0, 0, FW_BOLD, FALSE, FALSE, FALSE, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS,
                                 DEFAULT_QUALITY, DEFAULT_PITCH | FF_SWISS, L"Segoe UI");
        label_font = CreateFontW(-13, 0, 0, 0, FW_NORMAL, FALSE, FALSE, FALSE, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS,
                                 DEFAULT_QUALITY, DEFAULT_PITCH | FF_SWISS, L"Segoe UI");
        if (!SetTimer(h, TIMER_ID, TIMER_MS, NULL))
            say("SetTimer failed: error %lu", GetLastError());
        say("WM_CREATE");
        return 0;
    case WM_GETMINMAXINFO: {
        MINMAXINFO *m = (MINMAXINFO *)lp;
        m->ptMinTrackSize.x = 360;
        m->ptMinTrackSize.y = 300;
        return 0;
    }
    case WM_SIZE:
        say("WM_SIZE %d %dx%d", (int)wp, LOWORD(lp), HIWORD(lp));
        if (wp != SIZE_MINIMIZED)
            make_back(LOWORD(lp), HIWORD(lp));
        return 0;
    case WM_ERASEBKGND:
        return 1;
    case WM_PAINT:
        paint(h);
        return 0;
    case WM_TIMER:
        if (wp == TIMER_ID && !paused) {
            LONGLONG t = now();
            if (stat_frames == 0) {
                first_tick = t;
                stat_first = frame + 1;
            } else {
                interval_sum += t - last_tick;
                if (t - last_tick > interval_max)
                    interval_max = t - last_tick;
            }
            last_tick = t;
            frame++;
            dirty = 1;
            counted = 1;
            InvalidateRect(h, NULL, FALSE);
        }
        return 0;
    case WM_COMMAND:
        if (lp == 0)
            command(h, LOWORD(wp));
        return 0;
    case WM_DESTROY:
        KillTimer(h, TIMER_ID);
        make_back(0, 0);
        SelectObject(sprite_dc, old_sprite);
        SelectObject(mask_dc, old_mask);
        DeleteDC(sprite_dc);
        DeleteDC(mask_dc);
        DeleteDC(mem);
        DeleteObject(sprite);
        DeleteObject(mask);
        DeleteObject(title_font);
        DeleteObject(label_font);
        say("WM_DESTROY at frame %d", frame);
        PostQuitMessage(0);
        return 0;
    }
    return DefWindowProcW(h, msg, wp, lp);
}

int WINAPI WinMain(HINSTANCE instance, HINSTANCE prev, LPSTR cmdline, int show)
{
    WNDCLASSEXW wc;
    HACCEL accel;
    MSG m;
    (void)prev;
    (void)cmdline;
    inst = instance;
    QueryPerformanceFrequency(&freq);
    memset(&wc, 0, sizeof wc);
    wc.cbSize = sizeof wc;
    wc.lpfnWndProc = window_proc;
    wc.hInstance = instance;
    wc.hIcon = LoadIconW(instance, MAKEINTRESOURCEW(IDI_APP));
    wc.hIconSm = (HICON)LoadImageW(instance, MAKEINTRESOURCEW(IDI_APP), IMAGE_ICON, GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON), 0);
    wc.hCursor = LoadCursorW(NULL, (LPCWSTR)IDC_ARROW);
    wc.hbrBackground = NULL;
    wc.lpszMenuName = MAKEINTRESOURCEW(IDR_MENU);
    wc.lpszClassName = CLASS_NAME;
    if (!RegisterClassExW(&wc)) {
        say("RegisterClassEx failed: error %lu", GetLastError());
        return 1;
    }
    accel = LoadAcceleratorsW(instance, MAKEINTRESOURCEW(IDR_ACCEL));
    win = CreateWindowExW(0, CLASS_NAME, L"Orbits", WS_OVERLAPPEDWINDOW, CW_USEDEFAULT, CW_USEDEFAULT, 680, 500, NULL, NULL, instance, NULL);
    if (win == NULL) {
        say("CreateWindowEx failed: error %lu", GetLastError());
        return 1;
    }
    ShowWindow(win, show);
    UpdateWindow(win);
    say("shown");
    while (GetMessageW(&m, NULL, 0, 0) > 0) {
        if (!TranslateAcceleratorW(win, accel, &m)) {
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
    say("exit %d", (int)m.wParam);
    return (int)m.wParam;
}
