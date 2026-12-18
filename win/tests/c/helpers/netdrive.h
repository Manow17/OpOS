/* Shared by the drivers of the Winsock programs of net/tests/apps
   (netecho.c, netchat.c, nethttp.c): each starts the programs (built by
   the harness with the driver's own toolchain and put beside it: a
   driver `netx-mt.exe` runs `x-mt.exe`) with their standard input and
   output on pipes, writes lines to them and reads what they say. The
   driver waits for the line each step must give before the next step,
   so what it prints is the same on every run whatever the timing. The
   programs themselves have nothing for the test in them. */
#include <winsock2.h>
#include <ws2tcpip.h>
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef struct {
    const char *tag;
    PROCESS_INFORMATION pi;
    HANDLE in, out;
    char buf[65536];
    int len;
    char line[4096];
} Prog;

/* How long one step may take (OpOS runs under emulation). */
#define ND_STEP_MS 60000

static void nd_fail(const char *what)
{
    printf("FAILED: %s\n", what);
    fflush(stdout);
    exit(1);
}

/* The directory of this program (with its backslash) and its
   toolchain's suffix ("-mt" of "netecho-mt.exe"). */
static void nd_where(char *dir, char *suffix)
{
    char me[MAX_PATH];
    char *base, *dash, *dot;
    GetModuleFileNameA(NULL, me, MAX_PATH);
    base = strrchr(me, '\\');
    base = base ? base + 1 : me;
    dash = strchr(base, '-');
    dot = strrchr(base, '.');
    if (dash && dot && dot > dash) {
        memcpy(suffix, dash, dot - dash);
        suffix[dot - dash] = 0;
    } else {
        suffix[0] = 0;
    }
    memcpy(dir, me, base - me);
    dir[base - me] = 0;
}

/* Starts program `name` with arguments `args`; its standard output and
   error into one pipe, its standard input from another (`with_input`) or
   the driver's own. */
static void nd_start(Prog *p, const char *tag, const char *name, const char *args, int with_input)
{
    char dir[MAX_PATH], suffix[32], exe[MAX_PATH], cmd[2048];
    SECURITY_ATTRIBUTES sa = {sizeof sa, NULL, TRUE};
    STARTUPINFOA si;
    HANDLE w, r = NULL;
    memset(p, 0, sizeof *p);
    p->tag = tag;
    nd_where(dir, suffix);
    snprintf(exe, sizeof exe, "%s%s%s.exe", dir, name, suffix);
    snprintf(cmd, sizeof cmd, "\"%s\" %s", exe, args);
    if (!CreatePipe(&p->out, &w, &sa, 0))
        nd_fail("CreatePipe");
    SetHandleInformation(p->out, HANDLE_FLAG_INHERIT, 0);
    if (with_input) {
        if (!CreatePipe(&r, &p->in, &sa, 0))
            nd_fail("CreatePipe");
        SetHandleInformation(p->in, HANDLE_FLAG_INHERIT, 0);
    }
    memset(&si, 0, sizeof si);
    si.cb = sizeof si;
    si.dwFlags = STARTF_USESTDHANDLES;
    si.hStdInput = with_input ? r : GetStdHandle(STD_INPUT_HANDLE);
    si.hStdOutput = w;
    si.hStdError = w;
    if (!CreateProcessA(exe, cmd, NULL, NULL, TRUE, 0, NULL, dir, &si, &p->pi)) {
        printf("FAILED: cannot start %s%s: error %lu\n", name, suffix, GetLastError());
        exit(1);
    }
    CloseHandle(w);
    if (r)
        CloseHandle(r);
}

/* The next line of the program's output (without its line break) within
   `ms`, or NULL at its end or when the time is up. */
static char *nd_next(Prog *p, DWORD ms)
{
    DWORD start = GetTickCount();
    for (;;) {
        char *nl = memchr(p->buf, '\n', p->len);
        DWORD avail = 0, got = 0;
        if (nl) {
            int n = (int)(nl - p->buf);
            int keep = n > 0 && p->buf[n - 1] == '\r' ? n - 1 : n;
            if (keep >= (int)sizeof p->line)
                keep = (int)sizeof p->line - 1;
            memcpy(p->line, p->buf, keep);
            p->line[keep] = 0;
            memmove(p->buf, nl + 1, p->len - n - 1);
            p->len -= n + 1;
            return p->line;
        }
        if (!PeekNamedPipe(p->out, NULL, 0, NULL, &avail, NULL))
            return NULL; /* the program has ended and its output too */
        if (avail == 0) {
            if (GetTickCount() - start > ms)
                return NULL;
            Sleep(2);
            continue;
        }
        if (avail > sizeof p->buf - p->len)
            avail = (DWORD)(sizeof p->buf - p->len);
        if (!ReadFile(p->out, p->buf + p->len, avail, &got, NULL))
            return NULL;
        p->len += got;
    }
}

/* Prints the program's lines, tagged, until one containing `want`
   (printed too). */
static void nd_expect(Prog *p, const char *want)
{
    char *l;
    while ((l = nd_next(p, ND_STEP_MS)) != NULL) {
        int found = strstr(l, want) != NULL;
        printf("%s: %s\n", p->tag, l);
        if (found) {
            fflush(stdout);
            return;
        }
    }
    {
        char why[300];
        snprintf(why, sizeof why, "%s: no line with \"%.200s\"", p->tag, want);
        nd_fail(why);
    }
}

/* The port a server says it listens on ("... on port N ..."); the line is
   printed with the number left out (it differs between runs). */
static unsigned short nd_port(Prog *p)
{
    char *l = nd_next(p, ND_STEP_MS), *at;
    if (!l || !(at = strstr(l, "on port ")))
        nd_fail("no port from the server");
    unsigned port = (unsigned)atoi(at + 8);
    char *rest = at + 8;
    while (*rest >= '0' && *rest <= '9')
        rest++;
    printf("%s: %.*son port N%s\n", p->tag, (int)(at - l), l, rest);
    return (unsigned short)port;
}

/* Writes `text` and a line break to the program's input. */
static void nd_say(Prog *p, const char *text)
{
    DWORD put;
    char line[4096];
    int n = snprintf(line, sizeof line, "%s\n", text);
    if (!WriteFile(p->in, line, (DWORD)n, &put, NULL) || put != (DWORD)n)
        nd_fail("writing to a program");
}

/* Ends the program's input. */
static void nd_close_input(Prog *p)
{
    CloseHandle(p->in);
    p->in = NULL;
}

/* Prints the rest of the program's output and its exit code. */
static void nd_finish(Prog *p)
{
    char *l;
    DWORD code = 0;
    while ((l = nd_next(p, ND_STEP_MS)) != NULL)
        printf("%s: %s\n", p->tag, l);
    if (WaitForSingleObject(p->pi.hProcess, ND_STEP_MS) != WAIT_OBJECT_0) {
        TerminateProcess(p->pi.hProcess, 99);
        nd_fail("a program did not end");
    }
    GetExitCodeProcess(p->pi.hProcess, &code);
    printf("%s: exit code %lu\n", p->tag, code);
    CloseHandle(p->pi.hProcess);
    CloseHandle(p->pi.hThread);
    CloseHandle(p->out);
    if (p->in)
        CloseHandle(p->in);
}

/* The host's services from netsvc.txt ("address tcp-port udp-port
   http-port http-name"). */
static void nd_services(char *addr, unsigned *tcp, unsigned *udp, unsigned *http, char *http_name)
{
    FILE *f = fopen("netsvc.txt", "r");
    if (!f || fscanf(f, "%63s %u %u %u %255s", addr, tcp, udp, http, http_name) != 5)
        nd_fail("no netsvc.txt");
    fclose(f);
}
