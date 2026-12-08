/* Messages between processes: this program starts itself as a child
   ("msgproc child"), which makes a window and runs a message loop. The
   parent finds it with FindWindow and sends it messages whose lParam
   points at data (WM_SETTEXT, WM_GETTEXT in both character sets,
   WM_COPYDATA, WM_GETMINMAXINFO written back), a send the child answers by
   sending back to the parent, posted messages both ways, and what one
   process may not do to another's window. */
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

static int child(void)
{
    WNDCLASSA c = {0};
    c.lpfnWndProc = child_proc;
    c.lpszClassName = "MpChild";
    RegisterClassA(&c);
    HWND h = CreateWindowExA(0, "MpChild", "mp child", WS_POPUP, 0, 0, 1, 1, NULL, NULL, NULL, NULL);
    if (!h)
        return 1;
    MSG m;
    while (GetMessageA(&m, NULL, 0, 0) > 0)
        DispatchMessageA(&m);
    return (int)m.wParam;
}

/* ----------------------------------------------------------- parent */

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
