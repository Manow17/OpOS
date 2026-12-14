/* Messages between processes: this program starts itself as a child
   ("msgproc child"), which makes a window and runs a message loop. The
   parent finds it with FindWindow and sends it messages whose lParam
   points at data (WM_SETTEXT, WM_GETTEXT in both character sets,
   WM_COPYDATA, WM_GETMINMAXINFO written back), a send the child answers by
   sending back to the parent, posted messages both ways, and what one
   process may not do to another's window. It also sends what the child
   must survive: WM_GETTEXT with a buffer size too large to copy, and
   WM_CREATE and WM_NCCREATE whose lParam points nowhere (Windows answers
   each with a failed send, error 0, and the child carries on); and it
   dispatches a posted WM_TIMER whose lParam is no timer's procedure, which
   Windows does not call. The child's dialog: its DWLP_DLGPROC can be
   neither read nor set from here, its DWLP_USER can. */
// libs: user32
#include <windows.h>
#include <stdio.h>
#include <string.h>

static void check(const char *what, long long v)
{
    DWORD e = GetLastError();
    printf("%s: %lld (error %lu)\n", what, v, e);
}

/* ------------------------------------------------------------ child */

static LRESULT CALLBACK child_proc(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    switch (m) {
    case WM_USER + 1:
        return (LRESULT)wp * 2;
    case WM_USER + 2:
        return SendMessageA((HWND)wp, WM_USER + 3, 0, 0) + 1;
    case WM_USER + 4:
        PostMessageA((HWND)lp, WM_USER + 5, wp + 1, 0);
        return 0;
    case WM_COPYDATA: {
        COPYDATASTRUCT *c = (COPYDATASTRUCT *)lp;
        LRESULT sum = (LRESULT)c->dwData;
        for (DWORD i = 0; i < c->cbData; i++)
            sum += ((unsigned char *)c->lpData)[i];
        return sum + (wp == (WPARAM)h ? 1000 : 0);
    }
    case WM_GETMINMAXINFO: {
        MINMAXINFO *i = (MINMAXINFO *)lp;
        LRESULT r = i->ptMaxSize.x + i->ptMaxSize.y;
        i->ptMaxSize.x = 11;
        i->ptMaxSize.y = 22;
        i->ptMinTrackSize.x = 33;
        return r;
    }
    case WM_USER + 6: {
        /* Checks that a string it sends back arrives. */
        char buf[32];
        LRESULT n = SendMessageA((HWND)wp, WM_GETTEXT, sizeof buf, (LPARAM)buf);
        return n == 6 && strcmp(buf, "parent") == 0 ? 66 : 0;
    }
    case WM_DESTROY:
        PostQuitMessage(7);
        return 0;
    }
    return DefWindowProcA(h, m, wp, lp);
}

static INT_PTR CALLBACK child_dlg(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    return m == WM_INITDIALOG;
}

static int child(void)
{
    WNDCLASSA c = {0};
    c.lpfnWndProc = child_proc;
    c.lpszClassName = "MpChild";
    RegisterClassA(&c);
    HWND h = CreateWindowExA(0, "MpChild", "mp child", WS_POPUP, 0, 0, 1, 1, NULL, NULL, NULL, NULL);
    if (!h)
        return 1;
    struct {
        DLGTEMPLATE t;
        WORD menu, cls, title[10];
    } tpl;
    memset(&tpl, 0, sizeof tpl);
    tpl.t.style = WS_POPUP;
    tpl.t.cx = 20;
    tpl.t.cy = 10;
    memcpy(tpl.title, L"mp dialog", 10 * sizeof(WORD));
    if (!CreateDialogIndirectParamW(NULL, &tpl.t, NULL, child_dlg, 0))
        return 2;
    MSG m;
    while (GetMessageA(&m, NULL, 0, 0) > 0)
        DispatchMessageA(&m);
    return (int)m.wParam;
}

/* ----------------------------------------------------------- parent */

static int fake_calls;

static VOID CALLBACK fake_timer(HWND h, UINT m, UINT_PTR id, DWORD t)
{
    fake_calls++;
}

/* A send whose data cannot travel: the result, what came back, and whether
   the child still answers. */
static void hostile(const char *what, HWND h, UINT msg, WPARAM wp, LPARAM lp, int wide)
{
    DWORD_PTR res = 12345;
    LRESULT r;
    DWORD e;
    SetLastError(0);
    if (wide)
        r = SendMessageTimeoutW(h, msg, wp, lp, SMTO_ABORTIFHUNG, 5000, &res);
    else
        r = SendMessageTimeoutA(h, msg, wp, lp, SMTO_ABORTIFHUNG, 5000, &res);
    e = GetLastError();
    printf("%s: %lld, result %llu (error %lu)\n", what, (long long)r, (unsigned long long)res, e);
    res = 0;
    r = SendMessageTimeoutA(h, WM_USER + 1, 4, 0, SMTO_ABORTIFHUNG, 5000, &res);
    printf("  the child still answers: %lld %llu\n", (long long)r, (unsigned long long)res);
}

static LRESULT CALLBACK parent_proc(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    if (m == WM_USER + 3) {
        DWORD e = GetLastError();
        printf("  parent got a send from the child, InSendMessageEx %lu\n", (unsigned long)InSendMessageEx(NULL));
        SetLastError(e);
        return 7;
    }
    return DefWindowProcA(h, m, wp, lp);
}

int main(int argc, char **argv)
{
    if (argc > 1 && strcmp(argv[1], "child") == 0)
        return child();
    setvbuf(stdout, NULL, _IONBF, 0);
    WNDCLASSA c = {0};
    c.lpfnWndProc = parent_proc;
    c.lpszClassName = "MpParent";
    RegisterClassA(&c);
    HWND me = CreateWindowExA(0, "MpParent", "parent", WS_POPUP, 0, 0, 1, 1, NULL, NULL, NULL, NULL);

    char path[MAX_PATH], cmd[MAX_PATH + 16];
    GetModuleFileNameA(NULL, path, MAX_PATH);
    snprintf(cmd, sizeof cmd, "\"%s\" child", path);
    STARTUPINFOA si = {sizeof si};
    PROCESS_INFORMATION pi;
    if (!CreateProcessA(NULL, cmd, NULL, NULL, FALSE, 0, NULL, NULL, &si, &pi)) {
        printf("CreateProcess failed: %lu\n", GetLastError());
        return 1;
    }
    HWND h = NULL;
    for (int i = 0; i < 1000 && !h; i++) {
        h = FindWindowA("MpChild", "mp child");
        if (!h)
            Sleep(10);
    }
    printf("found the child's window: %d\n", h != NULL);
    if (!h)
        return 1;
    DWORD pid = 0;
    DWORD tid = GetWindowThreadProcessId(h, &pid);
    printf("its process: %d, its thread: %d\n", pid == pi.dwProcessId, tid == pi.dwThreadId);
    printf("class name seen from here: ");
    char cls[32];
    GetClassNameA(h, cls, sizeof cls);
    printf("%s\n", cls);

    printf("-- sends\n");
    SetLastError(0);
    check("WM_USER+1 (21)", SendMessageA(h, WM_USER + 1, 21, 0));
    SetLastError(0);
    check("SetWindowTextA", SetWindowTextA(h, "from the parent"));
    char buf[64];
    WCHAR wbuf[64];
    memset(buf, 'x', sizeof buf);
    SetLastError(0);
    check("GetWindowTextA", GetWindowTextA(h, buf, sizeof buf));
    printf("  [%s]\n", buf);
    memset(buf, 'x', sizeof buf);
    SetLastError(0);
    check("WM_GETTEXT (A, 64)", SendMessageA(h, WM_GETTEXT, sizeof buf, (LPARAM)buf));
    printf("  [%s]\n", buf);
    memset(buf, 'x', sizeof buf);
    SetLastError(0);
    check("WM_GETTEXT (A, 5)", SendMessageA(h, WM_GETTEXT, 5, (LPARAM)buf));
    printf("  [%.6s]\n", buf);
    SetLastError(0);
    check("WM_GETTEXT (W, 64)", SendMessageW(h, WM_GETTEXT, 64, (LPARAM)wbuf));
    printf("  [%ls]\n", wbuf);
    SetLastError(0);
    check("WM_SETTEXT (W)", SendMessageW(h, WM_SETTEXT, 0, (LPARAM)L"wide \x00e9"));
    SetLastError(0);
    check("GetWindowTextW", GetWindowTextW(h, wbuf, 64));
    printf("  last unit %04x\n", wbuf[5]);
    SetLastError(0);
    check("WM_GETTEXTLENGTH", SendMessageA(h, WM_GETTEXTLENGTH, 0, 0));
    unsigned char data[5] = {1, 2, 3, 4, 5};
    COPYDATASTRUCT cd = {100, sizeof data, data};
    SetLastError(0);
    check("WM_COPYDATA", SendMessageA(h, WM_COPYDATA, (WPARAM)h, (LPARAM)&cd));
    COPYDATASTRUCT empty = {5, 0, NULL};
    SetLastError(0);
    check("WM_COPYDATA, no data", SendMessageA(h, WM_COPYDATA, 0, (LPARAM)&empty));
    MINMAXINFO mmi;
    memset(&mmi, 0, sizeof mmi);
    mmi.ptMaxSize.x = 3;
    mmi.ptMaxSize.y = 4;
    SetLastError(0);
    check("WM_GETMINMAXINFO", SendMessageA(h, WM_GETMINMAXINFO, 0, (LPARAM)&mmi));
    printf("  written back: %ld %ld %ld\n", mmi.ptMaxSize.x, mmi.ptMaxSize.y, mmi.ptMinTrackSize.x);
    SetLastError(0);
    check("a send the child answers by sending back", SendMessageA(h, WM_USER + 2, (WPARAM)me, 0));
    SetWindowTextA(me, "parent");
    SetLastError(0);
    check("the child reads this window's text", SendMessageA(h, WM_USER + 6, (WPARAM)me, 0));
    DWORD_PTR res = 0;
    SetLastError(0);
    check("SendMessageTimeout", SendMessageTimeoutA(h, WM_USER + 1, 5, 0, SMTO_ABORTIFHUNG, 5000, &res));
    printf("  result %llu\n", (unsigned long long)res);

    printf("-- sends the child must survive\n");
    {
        WCHAR *big = (WCHAR *)VirtualAlloc(NULL, 1 << 20, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
        hostile("WM_GETTEXT (W, 1 << 63)", h, WM_GETTEXT, (WPARAM)1 << 63, (LPARAM)big, 1);
        printf("  first unit %04x\n", big[0]);
        hostile("WM_GETTEXT (A, -1)", h, WM_GETTEXT, (WPARAM)-1, (LPARAM)big, 0);
        hostile("WM_GETTEXT (W, 0x40000000)", h, WM_GETTEXT, 0x40000000, (LPARAM)big, 1);
        printf("  first unit %04x\n", big[0]);
        hostile("WM_NCCREATE, lParam 0x10", h, WM_NCCREATE, 0, 0x10, 1);
        hostile("WM_CREATE (A), lParam 0x10", h, WM_CREATE, 0, 0x10, 0);
        VirtualFree(big, 0, MEM_RELEASE);
    }

    printf("-- a posted WM_TIMER with no timer behind it\n");
    {
        MSG t;
        PostMessageA(me, WM_TIMER, 7, (LPARAM)fake_timer);
        PostThreadMessageA(GetCurrentThreadId(), WM_TIMER, 8, (LPARAM)fake_timer);
        while (PeekMessageA(&t, NULL, WM_TIMER, WM_TIMER, PM_REMOVE))
            printf("  dispatched timer %llu: %lld\n", (unsigned long long)t.wParam, (long long)DispatchMessageA(&t));
        printf("  the procedure was called %d times\n", fake_calls);
        SetTimer(me, 3, 1000000, fake_timer);
        KillTimer(me, 3);
        PostMessageA(me, WM_TIMER, 3, (LPARAM)fake_timer);
        while (PeekMessageA(&t, NULL, WM_TIMER, WM_TIMER, PM_REMOVE))
            printf("  dispatched timer %llu after KillTimer: %lld\n", (unsigned long long)t.wParam, (long long)DispatchMessageA(&t));
        printf("  the procedure was called %d times\n", fake_calls);
    }

    printf("-- posts\n");
    SetLastError(0);
    check("PostMessage", PostMessageA(h, WM_USER + 4, 9, (LPARAM)me));
    MSG m;
    BOOL got = GetMessageA(&m, me, WM_USER + 5, WM_USER + 5);
    printf("  the child posted back: %d %llu\n", got, (unsigned long long)m.wParam);
    SetLastError(0);
    check("PostMessage WM_SETTEXT", PostMessageA(h, WM_SETTEXT, 0, (LPARAM) "x"));
    SetLastError(0);
    check("PostThreadMessage to the child's thread", PostThreadMessageA(tid, WM_USER + 9, 0, 0));

    printf("-- what another process may not do\n");
    SetLastError(0);
    check("SetWindowLongPtr GWLP_WNDPROC", SetWindowLongPtrA(h, GWLP_WNDPROC, (LONG_PTR)parent_proc));
    SetLastError(0);
    check("DestroyWindow", DestroyWindow(h));
    SetLastError(0);
    check("SetWindowLongPtr GWLP_USERDATA", SetWindowLongPtrA(h, GWLP_USERDATA, 5));
    SetLastError(0);
    check("GetWindowLongPtr GWLP_USERDATA", GetWindowLongPtrA(h, GWLP_USERDATA));

    printf("-- the child's dialog\n");
    {
        HWND d = FindWindowA("#32770", "mp dialog");
        LONG_PTR r;
        DWORD e;
        printf("  found: %d\n", d != NULL);
        SetLastError(0);
        r = GetWindowLongPtrA(d, DWLP_DLGPROC);
        e = GetLastError();
        printf("  get DWLP_DLGPROC: nonzero %d (error %lu)\n", r != 0, e);
        SetLastError(0);
        r = SetWindowLongPtrA(d, DWLP_DLGPROC, (LONG_PTR)parent_proc);
        e = GetLastError();
        printf("  set DWLP_DLGPROC: nonzero %d (error %lu)\n", r != 0, e);
        SetLastError(0);
        r = SetWindowLongPtrA(d, DWLP_USER, 0x5678);
        e = GetLastError();
        printf("  set DWLP_USER: %lld (error %lu), now %llx\n", (long long)r, e, (unsigned long long)GetWindowLongPtrA(d, DWLP_USER));
    }

    printf("-- closing\n");
    SetLastError(0);
    check("WM_CLOSE", SendMessageA(h, WM_CLOSE, 0, 0));
    WaitForSingleObject(pi.hProcess, 10000);
    DWORD code = 99;
    GetExitCodeProcess(pi.hProcess, &code);
    printf("child exit code %lu, window gone %d\n", code, !IsWindow(h));
    CloseHandle(pi.hProcess);
    CloseHandle(pi.hThread);
    DestroyWindow(me);
    return 0;
}
