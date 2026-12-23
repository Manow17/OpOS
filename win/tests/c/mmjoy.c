/* The joystick functions with no controller connected: every function's
   errors for ids that could name a joystick (0 to 15) and that could not,
   NULL pointers, sizes and flags, and what the calls write all the same.
   joyGetDevCaps with the id -1 gives the registry key without one. With a
   joystick on the PC nothing can be compared. */
// libs: winmm user32
#include <windows.h>
#include <mmsystem.h>
#include <stddef.h>
#include <stdio.h>
#include <string.h>

static const UINT ids[] = {0, 1, 2, 7, 8, 15, 16, 17, 255, 65535, 0x7FFFFFFF, 0xFFFFFFFF};
#define IDS ((int)(sizeof ids / sizeof ids[0]))

static unsigned char buf[1024];

/* Which bytes a call changed, and how many of them are not 0. */
static void written(void)
{
    int from = -1, set = 0;
    for (int i = 0; i <= (int)sizeof buf; i++) {
        int changed = i < (int)sizeof buf && buf[i] != 0xCC;
        if (changed && from < 0)
            from = i;
        if (!changed && from >= 0) {
            printf(", wrote %d to %d", from, i - 1);
            from = -1;
        }
        set += changed && buf[i] != 0;
    }
    if (set)
        printf(" (%d not 0)", set);
    printf("\n");
}

static void sizes(void)
{
    printf("JOYINFO %d, JOYINFOEX %d, JOYCAPSW %d, JOYCAPSA %d, JOYCAPS2W %d, JOYCAPS2A %d\n", (int)sizeof(JOYINFO), (int)sizeof(JOYINFOEX),
           (int)sizeof(JOYCAPSW), (int)sizeof(JOYCAPSA), (int)sizeof(JOYCAPS2W), (int)sizeof(JOYCAPS2A));
    printf("JOYCAPSW: wXmin %d, wNumButtons %d, wRmin %d, wCaps %d, szRegKey %d, szOEMVxD %d\n", (int)offsetof(JOYCAPSW, wXmin),
           (int)offsetof(JOYCAPSW, wNumButtons), (int)offsetof(JOYCAPSW, wRmin), (int)offsetof(JOYCAPSW, wCaps), (int)offsetof(JOYCAPSW, szRegKey),
           (int)offsetof(JOYCAPSW, szOEMVxD));
    printf("joyGetNumDevs: %u\n", joyGetNumDevs());
}

static void positions(void)
{
    for (int i = 0; i < IDS; i++) {
        memset(buf, 0xCC, sizeof buf);
        printf("joyGetPos(%u): NULL %u", ids[i], joyGetPos(ids[i], NULL));
        printf(", %u", joyGetPos(ids[i], (JOYINFO *)buf));
        written();
        JOYINFOEX *x = (JOYINFOEX *)buf;
        memset(buf, 0xCC, sizeof buf);
        x->dwSize = sizeof *x;
        x->dwFlags = JOY_RETURNALL;
        UINT null = joyGetPosEx(ids[i], NULL), r = joyGetPosEx(ids[i], x);
        printf("joyGetPosEx(%u): NULL %u, %u, size and flags kept %d", ids[i], null, r, x->dwSize == sizeof *x && x->dwFlags == JOY_RETURNALL);
        x->dwSize = x->dwFlags = 0xCCCCCCCC;
        written();
    }
    int other = 0;
    for (DWORD size = 0; size <= 100; size++) {
        JOYINFOEX *x = (JOYINFOEX *)buf;
        x->dwSize = size;
        x->dwFlags = JOY_RETURNALL;
        other += joyGetPosEx(JOYSTICKID1, x) != JOYERR_PARMS;
    }
    for (int bit = 0; bit < 32; bit++) {
        JOYINFOEX *x = (JOYINFOEX *)buf;
        x->dwSize = sizeof *x;
        x->dwFlags = 1u << bit;
        other += joyGetPosEx(JOYSTICKID1, x) != JOYERR_PARMS;
    }
    printf("joyGetPosEx with other sizes and flags: %d not JOYERR_PARMS\n", other);
}

static void caps(void)
{
    static const UINT_PTR big[] = {0, 1, 15, 16, 65535, 0xFFFFFFFF, (UINT_PTR)0x100000000ULL, (UINT_PTR)-2, (UINT_PTR)-1};
    static const UINT wide[] = {0, 100, 404, 727, 728, 729, 776, 777}, narrow[] = {0, 100, 403, 404, 405, 452, 453, 728};
    for (int i = 0; i < (int)(sizeof big / sizeof big[0]); i++) {
        for (int k = 0; k < 8; k++) {
            memset(buf, 0xCC, sizeof buf);
            printf("joyGetDevCapsW(%llx, %u): %u", (unsigned long long)big[i], wide[k], joyGetDevCapsW(big[i], (JOYCAPSW *)buf, wide[k]));
            written();
        }
        for (int k = 0; k < 8; k++) {
            memset(buf, 0xCC, sizeof buf);
            printf("joyGetDevCapsA(%llx, %u): %u", (unsigned long long)big[i], narrow[k], joyGetDevCapsA(big[i], (JOYCAPSA *)buf, narrow[k]));
            written();
        }
        UINT w = joyGetDevCapsW(big[i], NULL, sizeof(JOYCAPSW)), w0 = joyGetDevCapsW(big[i], NULL, 0);
        UINT a = joyGetDevCapsA(big[i], NULL, sizeof(JOYCAPSA)), a0 = joyGetDevCapsA(big[i], NULL, 0);
        printf("  NULL: %u %u %u %u\n", w, w0, a, a0);
    }
    JOYCAPSW w;
    JOYCAPSA a;
    joyGetDevCapsW((UINT_PTR)-1, &w, sizeof w);
    joyGetDevCapsA((UINT_PTR)-1, &a, sizeof a);
    printf("the registry key: \"%ls\", \"%s\"\n", w.szRegKey, a.szRegKey);
}

static void thresholds(void)
{
    static const UINT values[] = {0, 1, 65535, 65536, 0xFFFFFFFF};
    for (int i = 0; i < IDS; i++) {
        UINT t = 0xCCCCCCCC;
        UINT null = joyGetThreshold(ids[i], NULL), r = joyGetThreshold(ids[i], &t);
        printf("joyGetThreshold(%u): NULL %u, %u, kept %d; joySetThreshold:", ids[i], null, r, t == 0xCCCCCCCC);
        for (int k = 0; k < 5; k++)
            printf(" %u", joySetThreshold(ids[i], values[k]));
        printf("\n");
    }
}

static void captures(void)
{
    static const UINT periods[] = {0, 1, 9, 10, 100, 1000, 1001, 0xFFFFFFFF};
    HWND window = CreateWindowA("STATIC", "joystick", 0, 0, 0, 10, 10, NULL, NULL, NULL, NULL), gone;
    printf("window made: %d\n", window != NULL);
    for (int i = 0; i < IDS; i++) {
        printf("joySetCapture(%u):", ids[i]);
        for (int k = 0; k < 8; k++)
            printf(" %u", joySetCapture(window, ids[i], periods[k], k % 2));
        printf(", no window %u", joySetCapture(NULL, ids[i], 100, FALSE));
        printf(", no handle %u", joySetCapture((HWND)(ULONG_PTR)0x7654321, ids[i], 100, FALSE));
        printf("; joyReleaseCapture: %u\n", joyReleaseCapture(ids[i]));
    }
    gone = window;
    DestroyWindow(window);
    printf("a window that is gone: %u\n", joySetCapture(gone, JOYSTICKID1, 100, FALSE));
    printf("joyConfigChanged:");
    static const DWORD flags[] = {0, 1, 2, 0x80000000, 0xFFFFFFFF};
    for (int k = 0; k < 5; k++)
        printf(" %u", joyConfigChanged(flags[k]));
    printf("\n");
}

int main(void)
{
    for (UINT id = 0; id < 16; id++) {
        JOYINFOEX x;
        memset(&x, 0, sizeof x);
        x.dwSize = sizeof x;
        x.dwFlags = JOY_RETURNALL;
        UINT r = joyGetPosEx(id, &x);
        if (r == JOYERR_NOERROR || r == JOYERR_UNPLUGGED) {
            fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: this PC has or had a joystick (id %u)\n", id);
            break;
        }
    }
    sizes();
    positions();
    caps();
    thresholds();
    captures();
    return 0;
}
