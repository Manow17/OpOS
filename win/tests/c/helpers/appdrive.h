/* Shared by the drivers of the real GUI programs (appswatches.c,
   apporder.c, apporbits.c): each starts one of the programs of
   desktop/tests/apps (built by the harness with the driver's own
   toolchain and put beside it: a driver `appx-mt.exe` runs `x-mt.exe`)
   and works it from outside, as another program can on Windows, with
   messages to its windows: WM_COMMAND for its menu commands and buttons,
   WM_SETTEXT for what is typed into an edit control, the list and combo
   box messages, WM_CLOSE. The programs themselves have nothing for the
   test in them.

   The program's standard output is a pipe the driver reads: each line
   it says ("swatches: added Teal (7 swatches)") is printed by the driver
   as it comes, and the driver waits for the line an action must give
   before the next action, so what it prints is the same on every run
   whatever the timing (lines that tell times, such as a frame rate, are
   printed with the varying part replaced). Message boxes and dialogs the
   program opens are found among its windows and answered as their
   buttons would answer (WM_COMMAND with the button's id).

   On Windows the program runs on the host's desktop: nothing here needs
   the foreground or the keyboard, so someone using the host does not
   change what is printed. */
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef struct {
    PROCESS_INFORMATION pi;
    HANDLE out;
    char buf[16384];
    int len;
    char line[1024];
    /* Called on each line before it is printed: may rewrite it, or
       return 0 to leave it out. */
    int (*filter)(char *line);
} App;

/* How long one step may take (OpOS runs under emulation). */
#define AD_STEP_MS 60000

static void ad_fail(App *a, const char *what)
{
    printf("FAILED: %s\n", what);
    fflush(stdout);
    if (a->pi.hProcess) {
        TerminateProcess(a->pi.hProcess, 99);
        WaitForSingleObject(a->pi.hProcess, 5000);
    }
    exit(1);
}

/* The directory of this program (with its backslash) and its
   toolchain's suffix ("-mt" of "appswatches-mt.exe"). */
static void ad_where(char *dir, char *suffix)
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

/* Starts program `name` (with this driver's toolchain) with the arguments
   `args` in this program's directory, its standard output and error into a
   pipe. */
static void ad_run(App *a, const char *name, const char *args)
{
    char dir[MAX_PATH], suffix[32], exe[MAX_PATH], cmd[2 * MAX_PATH + 1024];
    SECURITY_ATTRIBUTES sa = {sizeof sa, NULL, TRUE};
    STARTUPINFOA si;
    HANDLE w;
    memset(a, 0, sizeof *a);
    ad_where(dir, suffix);
    sprintf(exe, "%s%s%s.exe", dir, name, suffix);
    sprintf(cmd, "\"%s\"%s%.1000s", exe, *args ? " " : "", args);
    if (!CreatePipe(&a->out, &w, &sa, 0))
        ad_fail(a, "CreatePipe");
    SetHandleInformation(a->out, HANDLE_FLAG_INHERIT, 0);
    memset(&si, 0, sizeof si);
    si.cb = sizeof si;
    si.dwFlags = STARTF_USESTDHANDLES;
    si.hStdInput = GetStdHandle(STD_INPUT_HANDLE);
    si.hStdOutput = w;
    si.hStdError = w;
    if (!CreateProcessA(exe, cmd, NULL, NULL, TRUE, 0, NULL, dir, &si, &a->pi)) {
        printf("FAILED: cannot start %s%s: error %lu\n", name, suffix, GetLastError());
        exit(1);
    }
    CloseHandle(w);
}

static void ad_start(App *a, const char *name)
{
    ad_run(a, name, "");
    printf("started %s\n", name);
}

/* The next line of the program's output (without its line break) within
   `ms`, or NULL at its end or when the time is up. */
static char *ad_next(App *a, DWORD ms)
{
    DWORD start = GetTickCount();
    for (;;) {
        char *nl = memchr(a->buf, '\n', a->len);
        DWORD avail = 0, got = 0;
        if (nl) {
            int n = (int)(nl - a->buf);
            int keep = n > 0 && a->buf[n - 1] == '\r' ? n - 1 : n;
            if (keep >= (int)sizeof a->line)
                keep = (int)sizeof a->line - 1;
            memcpy(a->line, a->buf, keep);
            a->line[keep] = 0;
            memmove(a->buf, nl + 1, a->len - n - 1);
            a->len -= n + 1;
            return a->line;
        }
        if (!PeekNamedPipe(a->out, NULL, 0, NULL, &avail, NULL))
            return NULL; /* the program has ended and its output too */
        if (avail == 0) {
            if (GetTickCount() - start > ms)
                return NULL;
            Sleep(5);
            continue;
        }
        if (avail > sizeof a->buf - a->len)
            avail = (DWORD)(sizeof a->buf - a->len);
        if (!ReadFile(a->out, a->buf + a->len, avail, &got, NULL))
            return NULL;
        a->len += got;
    }
}

/* Prints the program's lines until one containing `want` (printed too). */
static void ad_expect(App *a, const char *want)
{
    char *l;
    while ((l = ad_next(a, AD_STEP_MS)) != NULL) {
        int found = strstr(l, want) != NULL;
        if (!a->filter || a->filter(l))
            printf("%s\n", l);
        if (found) {
            fflush(stdout);
            return;
        }
    }
    {
        char why[300];
        sprintf(why, "no line with \"%.200s\"", want);
        ad_fail(a, why);
    }
}

typedef struct {
    DWORD pid;
    const char *cls, *title;
    HWND owner, found;
} AdFind;

static BOOL CALLBACK ad_each(HWND h, LPARAM lp)
{
    AdFind *f = (AdFind *)lp;
    DWORD pid = 0;
    char text[256];
    GetWindowThreadProcessId(h, &pid);
    if (pid != f->pid || !IsWindowVisible(h))
        return TRUE;
    if (f->cls) {
        GetClassNameA(h, text, sizeof text);
        if (strcmp(text, f->cls) != 0)
            return TRUE;
    }
    if (f->title) {
        GetWindowTextA(h, text, sizeof text);
        if (strcmp(text, f->title) != 0)
            return TRUE;
    }
    if (f->owner && GetWindow(h, GW_OWNER) != f->owner)
        return TRUE;
    f->found = h;
    return FALSE;
}

/* The program's visible top-level window of class `cls` (NULL: any) and
   title `title` (NULL: any), owned by `owner` (NULL: any), waited for. */
static HWND ad_window(App *a, const char *cls, const char *title, HWND owner)
{
    DWORD start = GetTickCount();
    AdFind f;
    f.pid = a->pi.dwProcessId;
    f.cls = cls;
    f.title = title;
    f.owner = owner;
    do {
        f.found = NULL;
        EnumWindows(ad_each, (LPARAM)&f);
        if (f.found)
            return f.found;
        Sleep(10);
    } while (GetTickCount() - start < AD_STEP_MS);
    {
        char why[300];
        sprintf(why, "no window \"%.100s\" of class %.100s", title ? title : "(any)", cls ? cls : "(any)");
        ad_fail(a, why);
    }
    return NULL;
}

/* Waits for window `h` to go. */
static void ad_gone(App *a, HWND h)
{
    DWORD start = GetTickCount();
    while (IsWindow(h) && IsWindowVisible(h)) {
        if (GetTickCount() - start > AD_STEP_MS)
            ad_fail(a, "a window did not close");
        Sleep(10);
    }
}

/* What a click on button `id` of dialog `d` sends: WM_COMMAND, posted (it
   may open a modal loop of its own). */
static void ad_press(HWND d, int id)
{
    PostMessageA(d, WM_COMMAND, MAKEWPARAM(id, BN_CLICKED), (LPARAM)GetDlgItem(d, id));
}

/* Answers message box `box` with its button `id` (IDOK, IDYES...): the
   button's command is posted to the box. A box whose only button is OK
   has it as IDCANCEL on some systems: the first button is pressed when
   the box has no `id`. */
static void ad_answer(HWND box, int id)
{
    HWND b = GetDlgItem(box, id);
    if (b == NULL) {
        b = FindWindowExA(box, NULL, "Button", NULL);
        id = b ? GetDlgCtrlID(b) : id;
    }
    PostMessageA(box, WM_COMMAND, MAKEWPARAM(id, BN_CLICKED), (LPARAM)b);
}

/* Waits for the program to end; prints its exit code. */
static void ad_finish(App *a)
{
    char *l;
    DWORD code = 0;
    while ((l = ad_next(a, AD_STEP_MS)) != NULL) {
        if (!a->filter || a->filter(l))
            printf("%s\n", l);
    }
    if (WaitForSingleObject(a->pi.hProcess, AD_STEP_MS) != WAIT_OBJECT_0)
        ad_fail(a, "the program did not end");
    GetExitCodeProcess(a->pi.hProcess, &code);
    printf("exit code %lu\n", code);
    CloseHandle(a->pi.hProcess);
    CloseHandle(a->pi.hThread);
    CloseHandle(a->out);
}

/* FNV-1a, 32 bits. */
static unsigned ad_hash(const unsigned char *p, size_t n, unsigned h)
{
    while (n--)
        h = (h ^ *p++) * 16777619u;
    return h;
}
