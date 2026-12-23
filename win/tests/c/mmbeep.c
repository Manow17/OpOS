/* kernel32's Beep: which frequencies it takes, and that it returns once
   the tone has been played. It prints what is wrong, or "ok". */
// opos only: on Windows it would be heard
#include <windows.h>
#include <stdio.h>

static int wrong;

static void check(DWORD frequency, DWORD ms, BOOL good)
{
    LARGE_INTEGER a, b, f;
    double took;
    DWORD error;
    BOOL ok;
    SetLastError(0);
    QueryPerformanceFrequency(&f);
    QueryPerformanceCounter(&a);
    ok = Beep(frequency, ms);
    error = GetLastError();
    QueryPerformanceCounter(&b);
    took = (b.QuadPart - a.QuadPart) * 1000.0 / f.QuadPart;
    if (!ok != !good || (!good && error != ERROR_INVALID_PARAMETER) || (good && (took < ms || took > ms + 2000.0))) {
        printf("Beep(%lu, %lu): %d, error %lu, %.0f ms\n", frequency, ms, ok, error, took);
        wrong++;
    }
}

int main(void)
{
    check(0, 10, FALSE);
    check(36, 10, FALSE);
    check(32768, 10, FALSE);
    check(37, 50, TRUE);
    check(32767, 50, TRUE);
    check(1000, 0, TRUE);
    check(1000, 300, TRUE);
    if (!wrong)
        printf("ok\n");
    return wrong != 0;
}
