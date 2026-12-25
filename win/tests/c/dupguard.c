/* The processes that do for the kernel what no program may, the compositor
   and the audio mixer: DuplicateHandle takes nothing out of them, puts
   nothing into them and closes nothing there. It checks itself: a line for
   each thing that is not so, or else "ok". */
// opos only: Windows has other processes for this
// toolchains: md
#include <windows.h>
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

int main(void)
{
    PROCESSENTRY32 e = {sizeof e};
    HANDLE all = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
    int found = 0;
    for (BOOL more = Process32First(all, &e); more; more = Process32Next(all, &e))
        if (!_stricmp(e.szExeFile, "compositor.exe") || !_stricmp(e.szExeFile, "audiodg.exe")) {
            check(e.szExeFile, e.th32ProcessID);
            found++;
        }
    if (found != 2) {
        printf("%d of the two are there\n", found);
        failed++;
    }
    if (!failed)
        printf("ok\n");
    return failed != 0;
}
