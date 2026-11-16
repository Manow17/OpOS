/* Named pipes between a parent and a child process (this program again,
   as "pipeproc child"): the parent's server waits for the child with an
   overlapped ConnectNamedPipe; they exchange messages both ways, the child
   asks a question with TransactNamedPipe and another with CallNamedPipe
   (the parent answers both), and writes its standard output into a byte
   pipe the parent reads. When the child ends, the parent's reads find the
   end of the pipes. Only the parent prints. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

#define MAIN "\\\\.\\pipe\\opos-pipeproc"
#define CALL "\\\\.\\pipe\\opos-pipeproc-call"
#define OUT "\\\\.\\pipe\\opos-pipeproc-out"

static int child(void)
{
    /* The child reports problems through its exit code. */
    if (!WaitNamedPipeA(MAIN, NMPWAIT_WAIT_FOREVER))
        return 10;
    HANDLE p = CreateFileA(MAIN, GENERIC_READ | GENERIC_WRITE, 0, NULL, OPEN_EXISTING, 0, NULL);
    if (p == INVALID_HANDLE_VALUE)
        return 11;
    DWORD mode = PIPE_READMODE_MESSAGE, n;
    if (!SetNamedPipeHandleState(p, &mode, NULL, NULL))
        return 12;
    char buf[128];
    WriteFile(p, "hello from the child", 20, &n, NULL);
    if (!ReadFile(p, buf, sizeof buf, &n, NULL))
        return 13;
    char echo[160];
    int len = snprintf(echo, sizeof echo, "the child read [%.*s]", (int)n, buf);
    WriteFile(p, echo, len, &n, NULL);
    /* A transaction: the question out, the answer back, in one call. */
    if (!TransactNamedPipe(p, "what is six times seven?", 24, buf, sizeof buf, &n, NULL))
        return 14;
    len = snprintf(echo, sizeof echo, "the transaction answered [%.*s]", (int)n, buf);
    WriteFile(p, echo, len, &n, NULL);
    /* CallNamedPipe on the other pipe. */
    if (!CallNamedPipeA(CALL, "ping", 4, buf, sizeof buf, &n, NMPWAIT_WAIT_FOREVER))
        return 15;
    len = snprintf(echo, sizeof echo, "CallNamedPipe answered [%.*s]", (int)n, buf);
    WriteFile(p, echo, len, &n, NULL);
    /* Standard output is the byte pipe. */
    for (int i = 0; i < 50; i++)
        printf("line %02d of the child's output\n", i);
    fflush(stdout);
    CloseHandle(p);
    return 7;
}

static void read_message(const char *what, HANDLE h, OVERLAPPED *ov)
{
    char buf[128];
    DWORD n = 0;
    BOOL ok = ReadFile(h, buf, sizeof buf, &n, ov);
    if (!ok && GetLastError() == ERROR_IO_PENDING)
        ok = GetOverlappedResult(h, ov, &n, TRUE);
    DWORD e = ok ? 0 : GetLastError();
    if (ok)
        printf("%s: [%.*s]\n", what, (int)n, buf);
    else
        printf("%s: error %lu\n", what, e);
}

int main(int argc, char **argv)
{
    if (argc > 2 && strcmp(argv[1], "child") == 0)
        return child();

    HANDLE s = CreateNamedPipeA(MAIN, PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED, PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE, 1, 512, 512, 0, NULL);
    HANDLE call = CreateNamedPipeA(CALL, PIPE_ACCESS_DUPLEX, PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE, 1, 512, 512, 0, NULL);
    HANDLE out = CreateNamedPipeA(OUT, PIPE_ACCESS_INBOUND, PIPE_TYPE_BYTE, 1, 256, 256, 0, NULL);
    printf("pipes: %d %d %d\n", s != INVALID_HANDLE_VALUE, call != INVALID_HANDLE_VALUE, out != INVALID_HANDLE_VALUE);
    OVERLAPPED ov;
    memset(&ov, 0, sizeof ov);
    ov.hEvent = CreateEventA(NULL, TRUE, FALSE, NULL);
    BOOL ok = ConnectNamedPipe(s, &ov);
    DWORD e = ok ? 0 : GetLastError();
    printf("ConnectNamedPipe: %d, error %lu\n", ok, e);

    /* The child's standard output: the client end of the byte pipe,
       inherited. */
    SECURITY_ATTRIBUTES sa = {sizeof sa, NULL, TRUE};
    HANDLE child_out = CreateFileA(OUT, GENERIC_WRITE, 0, &sa, OPEN_EXISTING, 0, NULL);
    char path[MAX_PATH], cmd[MAX_PATH + 32];
    GetModuleFileNameA(NULL, path, MAX_PATH);
    snprintf(cmd, sizeof cmd, "\"%s\" child pipes", path);
    STARTUPINFOA si;
    memset(&si, 0, sizeof si);
    si.cb = sizeof si;
    si.dwFlags = STARTF_USESTDHANDLES;
    si.hStdInput = GetStdHandle(STD_INPUT_HANDLE);
    si.hStdOutput = child_out;
    si.hStdError = GetStdHandle(STD_ERROR_HANDLE);
    PROCESS_INFORMATION pi;
    fflush(stdout);
    if (!CreateProcessA(path, cmd, NULL, NULL, TRUE, 0, NULL, NULL, &si, &pi)) {
        printf("CreateProcess: error %lu\n", GetLastError());
        return 1;
    }
    CloseHandle(pi.hThread);
    CloseHandle(child_out);

    /* The child connects. */
    DWORD n = 77;
    ok = GetOverlappedResult(s, &ov, &n, TRUE);
    printf("connected: %d, %lu bytes\n", ok, n);
    read_message("child", s, &ov);
    WriteFile(s, "greetings from the parent", 25, &n, &ov);
    GetOverlappedResult(s, &ov, &n, TRUE);
    read_message("child", s, &ov);
    read_message("question", s, &ov);
    WriteFile(s, "forty-two", 9, &n, &ov);
    GetOverlappedResult(s, &ov, &n, TRUE);
    read_message("child", s, &ov);

    /* CallNamedPipe's server (a handle for synchronous I/O). */
    ok = ConnectNamedPipe(call, NULL);
    e = ok ? 0 : GetLastError();
    printf("call pipe connected: %d, error %lu\n", ok || e == ERROR_PIPE_CONNECTED, ok ? 0 : e == ERROR_PIPE_CONNECTED ? 0 : e);
    char buf[256];
    ok = ReadFile(call, buf, sizeof buf, &n, NULL);
    printf("call: %d [%.*s]\n", ok, (int)n, buf);
    WriteFile(call, "pong", 4, &n, NULL);
    read_message("child", s, &ov);

    /* The child's output, until it ends. */
    long total = 0, lines = 0;
    char first[64] = "", last[64] = "";
    ok = ConnectNamedPipe(out, NULL);
    e = ok ? 0 : GetLastError();
    printf("output pipe connected: %d\n", ok || e == ERROR_PIPE_CONNECTED);
    char line[64];
    size_t len = 0;
    for (;;) {
        ok = ReadFile(out, buf, 37, &n, NULL);
        if (!ok)
            break;
        total += n;
        for (DWORD i = 0; i < n; i++) {
            if (buf[i] == '\n') {
                line[len] = 0;
                if (lines == 0)
                    strcpy(first, line);
                strcpy(last, line);
                lines++;
                len = 0;
            } else if (buf[i] != '\r' && len < sizeof line - 1) {
                line[len++] = buf[i];
            }
        }
    }
    e = GetLastError();
    printf("output: %ld bytes, %ld lines, first [%s], last [%s], then error %lu\n", total, lines, first, last, e);

    WaitForSingleObject(pi.hProcess, INFINITE);
    DWORD code = 0;
    GetExitCodeProcess(pi.hProcess, &code);
    printf("child exit code %lu\n", code);
    CloseHandle(pi.hProcess);
    read_message("after the child ended", s, &ov);
    ok = WriteFile(s, "x", 1, &n, &ov);
    e = ok ? 0 : GetLastError();
    printf("write: %d, error %lu\n", ok, e);
    ok = ReadFile(call, buf, sizeof buf, &n, NULL);
    e = ok ? 0 : GetLastError();
    printf("call pipe read: %d, error %lu\n", ok, e);
    CloseHandle(s);
    CloseHandle(call);
    CloseHandle(out);
    return 0;
}
