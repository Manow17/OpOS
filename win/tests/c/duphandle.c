/* DuplicateHandle's access rights: a process handle as the source or the
   target process needs PROCESS_DUP_HANDLE; a copy of a process handle has
   the access asked for (or the source's with DUPLICATE_SAME_ACCESS), and
   what the copy may do follows from it (waiting needs SYNCHRONIZE, the
   exit code a query right). */
#include <windows.h>
#include <stdio.h>

static void dup(const char *what, HANDLE sp, HANDLE h, HANDLE tp, DWORD access, DWORD options, HANDLE *out)
{
    HANDLE got = (HANDLE)(ULONG_PTR)0x1234;
    SetLastError(0xDEAD);
    BOOL ok = DuplicateHandle(sp, h, tp, &got, access, FALSE, options);
    DWORD e = GetLastError();
    printf("%s: %d, error %lu, handle %s\n", what, ok, e, got == NULL ? "NULL" : got == (HANDLE)(ULONG_PTR)0x1234 ? "untouched" : "made");
    if (out)
        *out = ok ? got : NULL;
    else if (ok)
        CloseHandle(got);
}

/* What process handle `h` may do: wait on it, read its exit code. */
static void use(const char *what, HANDLE h)
{
    SetLastError(0xDEAD);
    DWORD w = WaitForSingleObject(h, 0);
    DWORD e1 = GetLastError();
    DWORD code = 0;
    SetLastError(0xDEAD);
    BOOL ok = GetExitCodeProcess(h, &code);
    DWORD e2 = GetLastError();
    printf("  %s: wait %#lx (error %lu), exit code %d (error %lu)%s\n", what, w, w == WAIT_FAILED ? e1 : 0, ok, ok ? 0 : e2, ok && code == STILL_ACTIVE ? ", still active" : "");
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    DWORD pid = GetCurrentProcessId();
    HANDLE self = GetCurrentProcess();
    HANDLE ev = CreateEventA(NULL, TRUE, FALSE, NULL);
    HANDLE limited = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid);
    HANDLE dupper = OpenProcess(PROCESS_DUP_HANDLE, FALSE, pid);
    HANDLE all = OpenProcess(PROCESS_ALL_ACCESS, FALSE, pid);
    printf("opened: %d %d %d\n", limited != NULL, dupper != NULL, all != NULL);

    printf("== the processes' handles\n");
    dup("from a process handle without PROCESS_DUP_HANDLE", limited, ev, self, 0, DUPLICATE_SAME_ACCESS, NULL);
    dup("into a process handle without PROCESS_DUP_HANDLE", self, ev, limited, 0, DUPLICATE_SAME_ACCESS, NULL);
    dup("closing the source, without PROCESS_DUP_HANDLE", limited, ev, self, 0, DUPLICATE_SAME_ACCESS | DUPLICATE_CLOSE_SOURCE, NULL);
    printf("  the event after: %s\n", WaitForSingleObject(ev, 0) == WAIT_TIMEOUT ? "open" : "closed");
    dup("from a PROCESS_DUP_HANDLE handle", dupper, ev, self, 0, DUPLICATE_SAME_ACCESS, NULL);
    dup("into a PROCESS_DUP_HANDLE handle", self, ev, dupper, 0, DUPLICATE_SAME_ACCESS, NULL);
    dup("from and into PROCESS_ALL_ACCESS handles", all, ev, all, 0, DUPLICATE_SAME_ACCESS, NULL);
    dup("into nothing, without PROCESS_DUP_HANDLE", limited, ev, NULL, 0, DUPLICATE_SAME_ACCESS, NULL);
    dup("an event handle as the process", ev, ev, self, 0, DUPLICATE_SAME_ACCESS, NULL);

    printf("== a process handle's copies\n");
    HANDLE h;
    use("PROCESS_ALL_ACCESS", all);
    dup("SYNCHRONIZE only", self, all, self, SYNCHRONIZE, 0, &h);
    use("SYNCHRONIZE only", h);
    CloseHandle(h);
    dup("PROCESS_QUERY_LIMITED_INFORMATION only", self, all, self, PROCESS_QUERY_LIMITED_INFORMATION, 0, &h);
    use("PROCESS_QUERY_LIMITED_INFORMATION only", h);
    CloseHandle(h);
    dup("PROCESS_QUERY_INFORMATION only", self, all, self, PROCESS_QUERY_INFORMATION, 0, &h);
    use("PROCESS_QUERY_INFORMATION only", h);
    CloseHandle(h);
    dup("no access", self, all, self, 0, 0, &h);
    use("no access", h);
    CloseHandle(h);
    dup("GENERIC_READ", self, all, self, GENERIC_READ, 0, &h);
    use("GENERIC_READ", h);
    CloseHandle(h);
    dup("the same access as a limited handle", self, limited, self, 0, DUPLICATE_SAME_ACCESS, &h);
    use("the same access as a limited handle", h);
    CloseHandle(h);
    dup("more access than a limited handle's", self, limited, self, PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE, 0, &h);
    use("more access than a limited handle's", h);
    CloseHandle(h);
    dup("the current process, SYNCHRONIZE only", self, self, self, SYNCHRONIZE, 0, &h);
    use("the current process, SYNCHRONIZE only", h);
    CloseHandle(h);
    dup("the current process, the same access", self, self, self, 0, DUPLICATE_SAME_ACCESS, &h);
    use("the current process, the same access", h);
    CloseHandle(h);

    CloseHandle(limited);
    CloseHandle(dupper);
    CloseHandle(all);
    CloseHandle(ev);
    return 0;
}
