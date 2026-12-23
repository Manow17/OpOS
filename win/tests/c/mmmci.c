/* MCI without a device: which error codes have a text and how much of it
   fits, the ids of names and elements, creator tasks and yield procedures
   of devices that are not there, and what MCI's drivers call: the message
   that tells a window how a command ended, and no command tables.

   The texts are Windows's own and not compared: OpOS has its own words.
   Nor is what a size of 0 leaves in the buffer: Windows writes the whole
   text there, or the address of one, and OpOS nothing.
   Commands are in mmoposonly.c: on Windows they could play something. */
// libs: winmm user32
#include <windows.h>
#include <mmsystem.h>
#include <stdio.h>
#include <string.h>

#define NOBODY 9999
#define ALL ((MCIDEVICEID)-1)

#define SHOW(call) printf("  %-62s %x\n", #call, (unsigned)(UINT_PTR)(call))

/* ---------------------------------------------------------- errors */

static void codes(DWORD first, DWORD last)
{
    DWORD code;
    int inside = 0;
    printf("  texts from %lu to %lu:", first, last);
    for (code = first; code <= last + 1; code++) {
        char a[300] = "x";
        wchar_t w[300] = L"x";
        int there = 0;
        if (code <= last) {
            BOOL in_a = mciGetErrorStringA(code, a, 300), in_w = mciGetErrorStringW(code, w, 300);
            there = in_a && *a;
            if (in_a != in_w || !*a != !*w || !in_a != !*a)
                printf(" (%lu: %d %d)", code, in_a, in_w);
        }
        if (there && !inside)
            printf(" %lu", code);
        if (!there && inside)
            printf("-%lu", code - 1);
        inside = there;
    }
    printf("\n");
}

static void error_texts(void)
{
    static const DWORD sizes[] = {0, 1, 2, 5, 300};
    char a[300], whole[300];
    wchar_t w[300], whole_w[300];
    int i;

    printf("error texts:\n");
    codes(0, 530);
    for (i = 0; i < 5; i++) {
        BOOL r;
        memset(a, 'x', sizeof a);
        r = mciGetErrorStringA(MCIERR_INVALID_DEVICE_ID, a, sizes[i]);
        printf("  room for %lu: A %d", sizes[i], r);
        mciGetErrorStringA(MCIERR_INVALID_DEVICE_ID, whole, 300);
        if (sizes[i])
            printf(" cut %d", sizes[i] > strlen(whole) || (strlen(a) == sizes[i] - 1 && !memcmp(a, whole, sizes[i] - 1)));
        for (r = 0; r < 300; r++)
            w[r] = 'x';
        r = mciGetErrorStringW(MCIERR_INVALID_DEVICE_ID, w, sizes[i]);
        printf(", W %d", r);
        mciGetErrorStringW(MCIERR_INVALID_DEVICE_ID, whole_w, 300);
        if (sizes[i])
            printf(" cut %d\n", sizes[i] > wcslen(whole_w) || (wcslen(w) == sizes[i] - 1 && !memcmp(w, whole_w, (sizes[i] - 1) * sizeof *w)));
        else
            printf("\n");
    }
    a[0] = 'x';
    SHOW(mciGetErrorStringA(5000, a, 300));
    printf("  and the buffer is empty: %d\n", !a[0]);
    SHOW(mciGetErrorStringA(5000, a, 0));
    SHOW(mciGetErrorStringA(MCIERR_INVALID_DEVICE_ID, NULL, 300));
    SHOW(mciGetErrorStringW(MCIERR_INVALID_DEVICE_ID, NULL, 300));
    SHOW(mciGetErrorStringA(MCIERR_INVALID_DEVICE_ID | 0x10000, a, 300));
    SHOW(mciGetErrorStringA(0x80000000, a, 300));
    /* The one word of a device type, the same everywhere. */
    mciGetErrorStringA(MCI_DEVTYPE_VCR, a, 300);
    printf("  %d is \"%s\"\n", MCI_DEVTYPE_VCR, a);
}

/* --------------------------------------------------------- devices */

static void devices(void)
{
    DWORD data = 5;

    printf("devices:\n");
    SHOW(mciGetDeviceIDA("nosuchdevice"));
    SHOW(mciGetDeviceIDW(L"nosuchdevice"));
    SHOW(mciGetDeviceIDA("all"));
    SHOW(mciGetDeviceIDA("ALL"));
    SHOW(mciGetDeviceIDW(L"All"));
    SHOW(mciGetDeviceIDW(L"all "));
    SHOW(mciGetDeviceIDA(""));
    SHOW(mciGetDeviceIDW(NULL));
    SHOW(mciGetDeviceIDFromElementIDA(1, "nosuchtype"));
    SHOW(mciGetDeviceIDFromElementIDW(1, L"nosuchtype"));
    SHOW(mciGetDeviceIDFromElementIDA(1, "all"));
    SHOW(mciGetCreatorTask(0) != NULL);
    SHOW(mciGetCreatorTask(NOBODY) != NULL);
    SHOW(mciGetCreatorTask(ALL) != NULL);
    SHOW(mciSetYieldProc(NOBODY, NULL, 0));
    SHOW(mciSetYieldProc(ALL, NULL, 0));
    SHOW(mciGetYieldProc(NOBODY, &data) != NULL);
    SHOW(mciGetYieldProc(NOBODY, NULL) != NULL);
    printf("  data still %lu\n", data);
}

/* --------------------------------------------------------- drivers */

/* mmddk.h's, which not every compiler has. */
typedef BOOL(WINAPI *Notify)(HANDLE, MCIDEVICEID, UINT);
typedef UINT(WINAPI *Yield)(MCIDEVICEID);
typedef UINT(WINAPI *Load)(HANDLE, LPCWSTR, UINT);
typedef BOOL(WINAPI *Free)(UINT);
typedef DWORD_PTR(WINAPI *Get)(MCIDEVICEID);
typedef BOOL(WINAPI *Set)(MCIDEVICEID, DWORD_PTR);

static void drivers(void)
{
    HMODULE winmm = GetModuleHandleA("winmm"), me = GetModuleHandleA(NULL);
    Notify notify = (Notify)(void *)GetProcAddress(winmm, "mciDriverNotify");
    Yield yield = (Yield)(void *)GetProcAddress(winmm, "mciDriverYield");
    Load load = (Load)(void *)GetProcAddress(winmm, "mciLoadCommandResource");
    Free unload = (Free)(void *)GetProcAddress(winmm, "mciFreeCommandResource");
    Get get = (Get)(void *)GetProcAddress(winmm, "mciGetDriverData");
    Set set = (Set)(void *)GetProcAddress(winmm, "mciSetDriverData");
    HWND w;
    MSG m;
    BOOL r;

    printf("drivers:\n");
    if (!notify || !yield || !load || !unload || !get || !set) {
        printf("  a function is missing\n");
        return;
    }
    w = CreateWindowA("STATIC", "", 0, 0, 0, 1, 1, HWND_MESSAGE, NULL, me, NULL);
    r = notify(w, 7, MCI_NOTIFY_SUPERSEDED);
    printf("  told: %d\n", r);
    while (PeekMessageA(&m, w, MM_MCINOTIFY, MM_MCINOTIFY, PM_REMOVE))
        printf("  the window gets %x %x %x\n", m.message, (int)m.wParam, (int)m.lParam);
    DestroyWindow(w);
    SHOW(notify((HANDLE)0x1234, 7, MCI_NOTIFY_SUCCESSFUL));
    SHOW(yield(NOBODY));
    SHOW(load(me, L"nosuchtable", 0));
    SHOW(unload(NOBODY));
    SHOW(get(NOBODY));
    SHOW(set(NOBODY, 5));
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    error_texts();
    devices();
    drivers();
    return 0;
}
