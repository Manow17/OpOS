/* Drives Orbits (desktop/tests/apps/orbits.c), the real GDI program, from
   outside (helpers/appdrive.h) with its menu commands (WM_COMMAND):
   paused, started again from frame 0, stepped to frames 5 and 40 with
   its labels off, each saved as a BMP file (File, Save Frame) whose
   pixels are printed as hashes of bands of rows; everything GDI drew in
   them (fills, pixels, lines, a polygon with a hatched brush, a polyline,
   the sun, the orbits and the planets, all ellipses, masked blits,
   stretched blits) must be the same as on Windows, every pixel. Text is
   left out: OpOS draws its own fonts (the frames are saved with the
   labels off). Then the animation
   runs again until the program reports its frame rate (the figures vary
   and are not printed) and it is closed from its menu.

   Frame numbers while it runs freely vary; they are printed as N. */
// app: orbits
// libs: user32
#include "helpers/appdrive.h"
#include "../../../desktop/tests/apps/orbits.h"

static int restarted;

/* What varies: frame numbers before the restart and at the end, and the
   frame rate's figures. */
static int filter(char *l)
{
    char *p;
    if ((p = strstr(l, " fps;")) != NULL) {
        char *colon = strchr(l, ':');
        colon = colon ? strchr(colon + 1, ':') : NULL;
        if (colon)
            strcpy(colon + 1, " (a frame rate and times)");
    } else if ((p = strstr(l, "at frame ")) != NULL && (!restarted || strstr(l, "WM_DESTROY"))) {
        strcpy(p + 9, "N");
    }
    return 1;
}

static void menu(HWND w, int id)
{
    PostMessageA(w, WM_COMMAND, MAKEWPARAM(id, 0), 0);
}

/* Prints file `name` (beside this program) as a BMP's size and the
   hashes of its pixels, 16 rows at a time, top first. */
static void print_bmp(App *a, const char *name)
{
    char dir[MAX_PATH], suffix[32], path[MAX_PATH];
    BITMAPFILEHEADER fh;
    BITMAPINFOHEADER ih;
    unsigned char *px;
    DWORD got;
    HANDLE f;
    int y, w, h, stride;
    ad_where(dir, suffix);
    sprintf(path, "%s%s", dir, name);
    f = CreateFileA(path, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    if (f == INVALID_HANDLE_VALUE)
        ad_fail(a, "the saved frame cannot be opened");
    ReadFile(f, &fh, sizeof fh, &got, NULL);
    ReadFile(f, &ih, sizeof ih, &got, NULL);
    w = ih.biWidth;
    h = ih.biHeight;
    stride = w * 4;
    printf("%s: %dx%d, %d bits, %lu bytes\n", name, w, h, ih.biBitCount, fh.bfSize);
    px = malloc((size_t)stride * h);
    SetFilePointer(f, fh.bfOffBits, NULL, FILE_BEGIN);
    ReadFile(f, px, stride * h, &got, NULL);
    CloseHandle(f);
    for (y = 0; y < h; y += 16) {
        unsigned hash = 2166136261u;
        int r, end = y + 16 < h ? y + 16 : h;
        /* Rows are stored bottom up. */
        for (r = y; r < end; r++)
            hash = ad_hash(px + (size_t)(h - 1 - r) * stride, stride, hash);
        printf("  rows %3d-%3d %08x\n", y, end - 1, hash);
    }
    free(px);
}

int main(void)
{
    App a;
    HWND w;
    char line[64];
    int i;
    ad_start(&a, "orbits");
    a.filter = filter;
    ad_expect(&a, "shown");
    w = ad_window(&a, "OrbitsWindow", NULL, NULL);

    printf("-- paused, started again, stepped to frame 5 without labels\n");
    menu(w, IDM_PAUSE);
    ad_expect(&a, "paused");
    menu(w, IDM_RESTART);
    ad_expect(&a, "restarted");
    restarted = 1;
    for (i = 1; i <= 5; i++) {
        menu(w, IDM_STEP);
        sprintf(line, "frame %d", i);
        ad_expect(&a, line);
    }
    menu(w, IDM_LABELS);
    ad_expect(&a, "labels off");
    menu(w, IDM_SAVE);
    ad_expect(&a, "saved");
    print_bmp(&a, "orbits-0005.bmp");

    printf("-- stepped to frame 40\n");
    for (i = 6; i <= 40; i++)
        menu(w, IDM_STEP);
    ad_expect(&a, "frame 40");
    menu(w, IDM_SAVE);
    ad_expect(&a, "saved");
    print_bmp(&a, "orbits-0040.bmp");

    printf("-- the labels back, running until it reports its frame rate\n");
    menu(w, IDM_LABELS);
    ad_expect(&a, "labels on");
    menu(w, IDM_PAUSE);
    ad_expect(&a, "resumed");
    ad_expect(&a, " fps;");
    GetWindowTextA(w, line, sizeof line);
    printf("the title %s the frame rate\n", strstr(line, " fps") ? "shows" : "does not show");

    printf("-- File, Exit\n");
    menu(w, IDM_EXIT);
    ad_finish(&a);
    return 0;
}
