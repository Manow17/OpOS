/* MessageBeep, without a sound on Windows: there it is never called.

   Compared with Windows: that user32 exports it, and that a program's
   import is that export. Not measured on Windows: the calls' results. The
   lines printed there are what Microsoft documents (not 0 for success)
   and what OpOS promises besides: TRUE for every kind, unknown ones too,
   the last error left as it was, and no waiting for the sound. In OpOS
   the calls are made and their results printed, so the outputs match only
   if it keeps that. Whether anything is heard is not tested here.

   OpOS is known by an export of its win32u.dll that no Windows has
   (OpOpenDisplay, its compositor's); without it nothing is called. The
   OPOS-METRIC line says how many calls were made: 8 in OpOS, 0 on
   Windows. */
// libs: user32
#include <windows.h>
#include <stdio.h>

typedef BOOL(WINAPI *Beeper)(UINT);

static int in_opos(void)
{
    HMODULE m = GetModuleHandleA("win32u.dll");
    return m && GetProcAddress(m, "OpOpenDisplay");
}

int main(void)
{
    static const UINT kinds[] = {0, MB_ICONHAND, MB_ICONQUESTION, MB_ICONEXCLAMATION, MB_ICONASTERISK, 0xFFFFFFFF, 0x50, 0x12345678};
    Beeper imported = MessageBeep;
    Beeper found = (Beeper)(void *)GetProcAddress(GetModuleHandleA("user32.dll"), "MessageBeep");
    printf("MessageBeep: exported %d, the import is the export %d\n", found != NULL, imported == found);

    int opos = found && in_opos(), calls = 0;
    LARGE_INTEGER f, t0, t1;
    double ms = 0;
    QueryPerformanceFrequency(&f);
    for (int i = 0; i < (int)(sizeof kinds / sizeof *kinds); i++) {
        BOOL r = TRUE;
        DWORD e = 1234;
        if (opos) {
            SetLastError(1234);
            QueryPerformanceCounter(&t0);
            r = found(kinds[i]);
            QueryPerformanceCounter(&t1);
            e = GetLastError();
            ms += (double)(t1.QuadPart - t0.QuadPart) * 1000 / (double)f.QuadPart;
            calls++;
        }
        printf("kind %08x: %d, last error %lu\n", kinds[i], r, e);
    }
    /* (Played one after another, the sounds would take seconds.) */
    printf("returned at once: %d\n", ms < 1000);
    printf("OPOS-METRIC msgbeep calls=%d ms=%.3f\n", calls, ms);
    return 0;
}
