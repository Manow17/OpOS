/* Consoles and processes: AllocConsole and AttachConsole while attached,
   FreeConsole, AttachConsole by process id and to the parent,
   GetConsoleProcessList, and input records written with
   WriteConsoleInput and read back.

   Nothing touches the runner's console: the program starts itself again
   ("a") with CREATE_NO_WINDOW, a console of its own without a window, and
   "a" starts "b" with DETACHED_PROCESS (no console), which attaches to
   a's console, frees it and attaches again. Both write to the same
   standard output, one after the other (events order them). */
#include <windows.h>
#include <stdio.h>
#include <string.h>

static HANDLE start(const char *arg, DWORD flags, DWORD *pid)
{
    char path[MAX_PATH], cmd[MAX_PATH + 64];
    STARTUPINFOA si;
    PROCESS_INFORMATION pi;
    HANDLE out;
    GetModuleFileNameA(NULL, path, MAX_PATH);
    sprintf(cmd, "\"%s\" %s", path, arg);
    DuplicateHandle(GetCurrentProcess(), GetStdHandle(STD_OUTPUT_HANDLE), GetCurrentProcess(), &out, 0, TRUE, DUPLICATE_SAME_ACCESS);
    memset(&si, 0, sizeof si);
    si.cb = sizeof si;
    si.dwFlags = STARTF_USESTDHANDLES;
    si.hStdOutput = out;
    si.hStdError = out;
    if (!CreateProcessA(NULL, cmd, NULL, NULL, TRUE, flags, NULL, NULL, &si, &pi)) {
        printf("cannot start %s: %lu\n", arg, GetLastError());
        CloseHandle(out);
        return NULL;
    }
    CloseHandle(out);
    CloseHandle(pi.hThread);
    if (pid)
        *pid = pi.dwProcessId;
    return pi.hProcess;
}

/* The console's processes: how many, and whether `x` and `y` are among
   them (ids differ between systems). */
static void processes(const char *what, DWORD x, DWORD y)
{
    DWORD list[16], n, i;
    int has_x = 0, has_y = 0;
    SetLastError(0);
    n = GetConsoleProcessList(list, 16);
    if (n == 0) {
        printf("%s: none, err %lu\n", what, GetLastError());
        return;
    }
    for (i = 0; i < n && i < 16; i++) {
        has_x |= list[i] == x;
        has_y |= list[i] == y;
    }
    printf("%s: %lu, a %s, b %s\n", what, n, has_x ? "in" : "out", has_y ? "in" : "out");
}

static void result(const char *what, BOOL ok)
{
    printf("%s: %d err %lu\n", what, ok, ok ? 0 : GetLastError());
}

static void key(INPUT_RECORD *r, BOOL down, WORD vk, WORD scan, WCHAR ch, DWORD state)
{
    memset(r, 0, sizeof *r);
    r->EventType = KEY_EVENT;
    r->Event.KeyEvent.bKeyDown = down;
    r->Event.KeyEvent.wRepeatCount = 1;
    r->Event.KeyEvent.wVirtualKeyCode = vk;
    r->Event.KeyEvent.wVirtualScanCode = scan;
    r->Event.KeyEvent.uChar.UnicodeChar = ch;
    r->Event.KeyEvent.dwControlKeyState = state;
}

/* Input records into the console and back. */
static void input_round_trip(void)
{
    HANDLE in = CreateFileA("CONIN$", GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, NULL, OPEN_EXISTING, 0, NULL);
    INPUT_RECORD w[3], r[4];
    DWORD n = 0, i;
    BOOL ok;
    if (in == INVALID_HANDLE_VALUE) {
        printf("CONIN$: cannot open %lu\n", GetLastError());
        return;
    }
    FlushConsoleInputBuffer(in);
    key(&w[0], TRUE, 'Q', 0x10, L'q', 0);
    key(&w[1], FALSE, 'Q', 0x10, L'q', 0);
    key(&w[2], TRUE, VK_RIGHT, 0x4D, 0, ENHANCED_KEY | SHIFT_PRESSED);
    ok = WriteConsoleInputW(in, w, 3, &n);
    printf("write input: %d, %lu written\n", ok, n);
    n = 0;
    GetNumberOfConsoleInputEvents(in, &n);
    printf("waiting: %lu\n", n);
    n = 0;
    ok = PeekConsoleInputW(in, r, 4, &n);
    printf("peek: %d, %lu\n", ok, n);
    n = 0;
    ok = ReadConsoleInputW(in, r, 4, &n);
    printf("read: %d, %lu\n", ok, n);
    for (i = 0; i < n; i++) {
        KEY_EVENT_RECORD *k = &r[i].Event.KeyEvent;
        printf("  type %u down %d rep %u vk %02x scan %02x ch %04x state %04lx same %d\n", r[i].EventType, k->bKeyDown, k->wRepeatCount, k->wVirtualKeyCode,
               k->wVirtualScanCode, k->uChar.UnicodeChar, k->dwControlKeyState, memcmp(&r[i], &w[i], sizeof r[i]) == 0);
    }
    /* One record from ANSI. */
    key(&w[0], TRUE, 'E', 0x12, 0, 0);
    w[0].Event.KeyEvent.uChar.AsciiChar = 'e';
    n = 0;
    ok = WriteConsoleInputA(in, w, 1, &n);
    printf("write input A: %d, %lu written\n", ok, n);
    n = 0;
    ReadConsoleInputW(in, r, 1, &n);
    printf("  read W: vk %02x ch %04x\n", r[0].Event.KeyEvent.wVirtualKeyCode, r[0].Event.KeyEvent.uChar.UnicodeChar);
    SetLastError(0);
    n = 99;
    ok = WriteConsoleInputW(in, w, 0, &n);
    printf("write 0 records: %d, %lu written, err %lu\n", ok, n, ok ? 0 : GetLastError());
    n = 99;
    ok = WriteConsoleInputW(GetStdHandle(STD_OUTPUT_HANDLE), w, 1, &n);
    printf("write input to a pipe: %d err %lu\n", ok, ok ? 0 : GetLastError());
    CloseHandle(in);
}

static int b(DWORD a_pid)
{
    HANDLE attached = OpenEventA(EVENT_MODIFY_STATE, FALSE, "OpCtestConattachB");
    HANDLE go = OpenEventA(SYNCHRONIZE, FALSE, "OpCtestConattachGo");
    DWORD self = GetCurrentProcessId();
    setvbuf(stdout, NULL, _IONBF, 0);
    printf("b: console window %s\n", GetConsoleWindow() ? "yes" : "none");
    processes("b: processes before attaching", a_pid, self);
    SetLastError(0);
    result("b: free without a console", FreeConsole());
    SetLastError(0);
    result("b: attach to itself", AttachConsole(self));
    SetLastError(0);
    result("b: attach to no such process", AttachConsole(0x7FFFFFF0));
    SetLastError(0);
    result("b: attach to a", AttachConsole(a_pid));
    printf("b: console window %s\n", GetConsoleWindow() ? "yes" : "none");
    SetLastError(0);
    result("b: attach to a again", AttachConsole(a_pid));
    SetLastError(0);
    result("b: alloc while attached", AllocConsole());
    processes("b: processes", a_pid, self);
    SetEvent(attached);
    WaitForSingleObject(go, 5000);
    input_round_trip();
    SetLastError(0);
    result("b: free", FreeConsole());
    processes("b: processes after freeing", a_pid, self);
    SetLastError(0);
    result("b: attach to the parent", AttachConsole(ATTACH_PARENT_PROCESS));
    processes("b: processes again", a_pid, self);
    SetLastError(0);
    result("b: attach to the parent again", AttachConsole(ATTACH_PARENT_PROCESS));
    result("b: free again", FreeConsole());
    return 3;
}

static int a(void)
{
    HANDLE attached = CreateEventA(NULL, FALSE, FALSE, "OpCtestConattachB");
    HANDLE go = CreateEventA(NULL, FALSE, FALSE, "OpCtestConattachGo");
    DWORD self = GetCurrentProcessId(), bpid = 0, code = 0, list[4], n, err;
    char arg[32];
    HANDLE h;
    setvbuf(stdout, NULL, _IONBF, 0);
    printf("a: console window %s\n", GetConsoleWindow() ? "yes" : "none");
    SetLastError(0);
    result("a: alloc while attached", AllocConsole());
    SetLastError(0);
    result("a: attach to the parent while attached", AttachConsole(ATTACH_PARENT_PROCESS));
    processes("a: processes", self, 0);
    SetLastError(0);
    n = GetConsoleProcessList(list, 0);
    /* Not in printf's arguments: MSVC evaluates those right to left. */
    err = GetLastError();
    printf("a: list of 0: %lu err %lu\n", n, err);
    SetLastError(0);
    printf("a: list of 1: %lu\n", GetConsoleProcessList(list, 1));
    sprintf(arg, "b %lu", self);
    h = start(arg, DETACHED_PROCESS, &bpid);
    if (!h)
        return 1;
    if (WaitForSingleObject(attached, 5000) != WAIT_OBJECT_0)
        printf("a: b did not attach\n");
    processes("a: processes with b", self, bpid);
    SetLastError(0);
    printf("a: list of 1 with b: %lu\n", GetConsoleProcessList(list, 1));
    SetEvent(go);
    WaitForSingleObject(h, 10000);
    GetExitCodeProcess(h, &code);
    printf("a: b exited %lu\n", code);
    processes("a: processes after b", self, bpid);
    SetLastError(0);
    result("a: free", FreeConsole());
    processes("a: processes after freeing", self, bpid);
    return 2;
}

int main(int argc, char **argv)
{
    HANDLE h;
    DWORD code = 0;
    if (argc > 2 && strcmp(argv[1], "b") == 0)
        return b(strtoul(argv[2], NULL, 10));
    if (argc > 1 && strcmp(argv[1], "a") == 0)
        return a();
    setvbuf(stdout, NULL, _IONBF, 0);
    h = start("a", CREATE_NO_WINDOW, NULL);
    if (!h)
        return 1;
    WaitForSingleObject(h, 20000);
    GetExitCodeProcess(h, &code);
    printf("a exited %lu\n", code);
    return 0;
}
