/* The processes that do for the kernel what no program may, the compositor
   and the audio mixer: DuplicateHandle takes nothing out of them, puts
   nothing into them and closes nothing there. It checks itself: a line for
   each thing that is not so, or else "ok". */
// opos only: Windows has other processes for this
// libs: winmm
// toolchains: md
#include <windows.h>
#include <mmsystem.h>
#include <tlhelp32.h>
#include <stdio.h>
#include <string.h>

static int failed;

static void refused(const char *who, const char *what, BOOL ok)
{
    DWORD e = GetLastError();
    if (ok || e != ERROR_ACCESS_DENIED) {
        printf("%s, %s: %d, error %lu\n", who, what, ok, ok ? 0 : e);
        failed++;
    }
}

static void check(const char *who, DWORD pid)
{
    HANDLE self = GetCurrentProcess(), event = CreateEventA(NULL, TRUE, FALSE, NULL), got;
    HANDLE p = OpenProcess(PROCESS_DUP_HANDLE, FALSE, pid);
    if (!p) {
        refused(who, "open", FALSE);
        return;
    }
    for (ULONG_PTR h = 4; h <= 64; h += 4)
        refused(who, "out", DuplicateHandle(p, (HANDLE)h, self, &got, 0, FALSE, DUPLICATE_SAME_ACCESS));
    refused(who, "in", DuplicateHandle(self, event, p, &got, 0, FALSE, DUPLICATE_SAME_ACCESS));
    refused(who, "close", DuplicateHandle(p, (HANDLE)(ULONG_PTR)4, NULL, NULL, 0, FALSE, DUPLICATE_CLOSE_SOURCE));
    CloseHandle(p);
    CloseHandle(event);
}

/* Looks at the helpers that run. Returns whether the mixer is one of them.
   (The compositor is there only with a desktop.) */
static BOOL look(void)
{
    PROCESSENTRY32 e = {sizeof e};
    HANDLE all = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
    BOOL mixer = FALSE;
    for (BOOL more = Process32First(all, &e); more; more = Process32Next(all, &e)) {
        BOOL sound = !_stricmp(e.szExeFile, "audiodg.exe");
        if (sound || !_stricmp(e.szExeFile, "compositor.exe"))
            check(e.szExeFile, e.th32ProcessID);
        mixer |= sound;
    }
    CloseHandle(all);
    return mixer;
}

int main(void)
{
    static WAVEFORMATEX format = {WAVE_FORMAT_PCM, 2, 44100, 176400, 4, 16, 0};
    static char silence[176400];
    WAVEHDR quiet = {silence, sizeof silence, 0, 0, WHDR_BEGINLOOP | WHDR_ENDLOOP, 20};
    HWAVEOUT sound;
    int looks = 0;
    /* The mixer runs while something plays. It is silence. */
    if (waveOutOpen(&sound, 0, &format, 0, 0, 0) != MMSYSERR_NOERROR || waveOutPrepareHeader(sound, &quiet, sizeof quiet) != MMSYSERR_NOERROR ||
        waveOutWrite(sound, &quiet, sizeof quiet) != MMSYSERR_NOERROR) {
        printf("no sound device\n");
        return 1;
    }
    while (!look() && ++looks < 100)
        Sleep(100);
    if (looks == 100) {
        printf("the mixer is not there\n");
        failed++;
    }
    waveOutReset(sound);
    waveOutUnprepareHeader(sound, &quiet, sizeof quiet);
    waveOutClose(sound);
    if (!failed)
        printf("ok\n");
    return failed != 0;
}
