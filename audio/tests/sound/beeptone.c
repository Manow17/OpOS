/* beeptone HERTZ MS: one Beep, which must take as long as it sounds. The
   harness measures its pitch, length and level in the WAV. */
// libs: winmm user32
#include "mmsound.h"

int main(int argc, char **argv)
{
    DWORD hertz, ms, start, took;
    if (argc != 3)
        fail("beeptone HERTZ MS", argc);
    hertz = strtoul(argv[1], NULL, 10);
    ms = strtoul(argv[2], NULL, 10);
    SetLastError(0);
    if (Beep(36, 1) || GetLastError() != ERROR_INVALID_PARAMETER)
        fail("Beep(36) gives", (long)GetLastError());
    SetLastError(0);
    if (Beep(32768, 1) || GetLastError() != ERROR_INVALID_PARAMETER)
        fail("Beep(32768) gives", (long)GetLastError());
    wait_for_sound();
    start = GetTickCount();
    if (!Beep(hertz, ms))
        fail("Beep", (long)GetLastError());
    took = GetTickCount() - start;
    if (took + 20 < ms)
        fail("Beep came back early, after ms", (long)took);
    printf("beeptone: done\n");
    return 0;
}
