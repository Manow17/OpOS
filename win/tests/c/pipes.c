/* Anonymous pipes: in one process (data, peeking, the end of the data,
   writing without a reader), and between processes through inherited
   handles: a parent reading a child's output, and a child reading what the
   parent writes into its standard input. The child is this program again
   ("pipes child echo" / "pipes child upper"). */
#include <windows.h>
#include <ctype.h>
#include <stdio.h>
#include <string.h>

static void last(const char *what)
{
    printf("%s: error %lu\n", what, GetLastError());
}

static int child(const char *mode)
{
    if (strcmp(mode, "echo") == 0) {
        printf("child line 1\n");
        printf("child line 2\n");
        fflush(stdout);
        fprintf(stderr, "child error line\n");
        for (int i = 0; i < 400; i++)
            printf("%04d-abcdefghijklmnopqrstuvwxyz-0123456789\n", i);
        return 5;
    }
    if (strcmp(mode, "upper") == 0) {
        int c, n = 0;
        printf("child reads: [");
        while ((c = getchar()) != EOF) {
            n++;
            if (n <= 40)
                putchar(c == '\n' ? '|' : toupper(c));
        }
        printf("...] %d characters, then the end\n", n);
        return 6;
    }
    return 1;
}

/* Starts this program with `args`, its standard handles as given. */
static HANDLE start(const char *args, HANDLE in, HANDLE out, HANDLE err)
{
    char path[MAX_PATH], cmd[MAX_PATH + 64];
    GetModuleFileNameA(NULL, path, MAX_PATH);
    snprintf(cmd, sizeof cmd, "\"%s\" %s", path, args);
    STARTUPINFOA si;
    memset(&si, 0, sizeof si);
    si.cb = sizeof si;
    si.dwFlags = STARTF_USESTDHANDLES;
    si.hStdInput = in;
    si.hStdOutput = out;
    si.hStdError = err;
    PROCESS_INFORMATION pi;
    if (!CreateProcessA(path, cmd, NULL, NULL, TRUE, 0, NULL, NULL, &si, &pi)) {
        last("CreateProcess");
        return NULL;
    }
    CloseHandle(pi.hThread);
    return pi.hProcess;
}

int main(int argc, char **argv)
{
    if (argc > 2 && strcmp(argv[1], "child") == 0)
        return child(argv[2]);

    /* In one process. */
    HANDLE r, w;
    printf("CreatePipe: %d\n", CreatePipe(&r, &w, NULL, 0));
    printf("types: read end %lu, write end %lu\n", GetFileType(r), GetFileType(w));
    DWORD n = 0, avail = 77, left = 77;
    char buf[1024];
    BOOL ok = PeekNamedPipe(r, buf, sizeof buf, &n, &avail, &left);
    printf("peek an empty pipe: %d, read %lu, available %lu, left %lu\n", ok, n, avail, left);
    ok = WriteFile(w, "hello pipe", 10, &n, NULL);
    printf("write: %d, %lu bytes\n", ok, n);
    memset(buf, 0, sizeof buf);
    ok = PeekNamedPipe(r, buf, 4, &n, &avail, &left);
    printf("peek 4: %d, read %lu [%s], available %lu, left %lu\n", ok, n, buf, avail, left);
    /* A read into memory that cannot be written fails and leaves the data
       in the pipe. */
    char *ro = (char *)VirtualAlloc(NULL, 4096, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
    DWORD old;
    VirtualProtect(ro, 4096, PAGE_READONLY, &old);
    n = 77;
    SetLastError(0xDEAD);
    ok = ReadFile(r, ro, 6, &n, NULL);
    DWORD e = GetLastError();
    printf("read into a read-only page: %d, %lu bytes, error %lu\n", ok, n, e);
    VirtualFree(ro, 0, MEM_RELEASE);
    memset(buf, 0, sizeof buf);
    ok = ReadFile(r, buf, 6, &n, NULL);
    printf("read 6: %d, %lu [%s]\n", ok, n, buf);
    memset(buf, 0, sizeof buf);
    ok = ReadFile(r, buf, sizeof buf, &n, NULL);
    printf("read the rest: %d, %lu [%s]\n", ok, n, buf);
    SetLastError(0);
    ok = ReadFile(w, buf, 1, &n, NULL);
    printf("read from the write end: %d, ", ok);
    last("");
    SetLastError(0);
    ok = WriteFile(r, "x", 1, &n, NULL);
    printf("write to the read end: %d, ", ok);
    last("");
    WriteFile(w, "abc", 3, &n, NULL);
    CloseHandle(w);
    memset(buf, 0, sizeof buf);
    ok = ReadFile(r, buf, sizeof buf, &n, NULL);
    printf("data written before the write end closed: %d, %lu [%s]\n", ok, n, buf);
    SetLastError(0);
    n = 77;
    ok = ReadFile(r, buf, sizeof buf, &n, NULL);
    printf("then: %d, %lu bytes, ", ok, n);
    last("");
    SetLastError(0);
    ok = PeekNamedPipe(r, NULL, 0, NULL, &avail, NULL);
    printf("peek: %d, ", ok);
    last("");
    CloseHandle(r);
    CreatePipe(&r, &w, NULL, 0);
    CloseHandle(r);
    SetLastError(0);
    n = 77;
    ok = WriteFile(w, "x", 1, &n, NULL);
    printf("write without a reader: %d, %lu bytes, ", ok, n);
    last("");
    CloseHandle(w);
    SetLastError(0);
    ok = PeekNamedPipe(GetStdHandle(STD_OUTPUT_HANDLE), NULL, 0, NULL, &avail, NULL);
    printf("PeekNamedPipe on a file: %d, ", ok);
    last("");

    /* A child's output through a pipe. */
    SECURITY_ATTRIBUTES sa = {sizeof sa, NULL, TRUE};
    CreatePipe(&r, &w, &sa, 0);
    SetHandleInformation(r, HANDLE_FLAG_INHERIT, 0);
    DWORD flags = 9;
    GetHandleInformation(w, &flags);
    printf("write end inheritable: %lu\n", flags);
    fflush(stdout);
    HANDLE p = start("child echo", GetStdHandle(STD_INPUT_HANDLE), w, w);
    /* Only the child holds the write end now: its exit ends the data. */
    CloseHandle(w);
    long total = 0, lines = 0;
    char first[64] = "";
    size_t first_len = 0;
    for (;;) {
        ok = ReadFile(r, buf, 777, &n, NULL);
        if (!ok || n == 0)
            break;
        for (DWORD i = 0; i < n; i++) {
            if (buf[i] == '\n')
                lines++;
            if (lines == 0 && first_len < sizeof first - 1 && buf[i] != '\r')
                first[first_len++] = buf[i];
        }
        total += n;
    }
    printf("read the child's output: %ld bytes, %ld lines, first [%s], ", total, lines, first);
    last("then");
    DWORD code = 0;
    WaitForSingleObject(p, INFINITE);
    GetExitCodeProcess(p, &code);
    printf("child exit %lu\n", code);
    CloseHandle(p);
    CloseHandle(r);

    /* The parent writes the child's input. The child prints to our own
       standard output, after what we printed so far. */
    CreatePipe(&r, &w, &sa, 0);
    SetHandleInformation(w, HANDLE_FLAG_INHERIT, 0);
    printf("input for the child:\n");
    fflush(stdout);
    p = start("child upper", r, GetStdHandle(STD_OUTPUT_HANDLE), GetStdHandle(STD_ERROR_HANDLE));
    CloseHandle(r);
    long sent = 0;
    for (int i = 0; i < 300; i++) {
        char text[64];
        int len = snprintf(text, sizeof text, "line %03d of the input\n", i);
        if (WriteFile(w, text, (DWORD)len, &n, NULL))
            sent += (long)n;
    }
    CloseHandle(w);
    WaitForSingleObject(p, INFINITE);
    GetExitCodeProcess(p, &code);
    CloseHandle(p);
    printf("sent %ld bytes, child exit %lu\n", sent, code);
    return 0;
}
