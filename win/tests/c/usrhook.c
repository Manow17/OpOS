/* Hooks of a program's own threads (SetWindowsHookEx): what WH_CBT,
   WH_CALLWNDPROC, WH_CALLWNDPROCRET, WH_GETMESSAGE, WH_KEYBOARD and
   WH_MSGFILTER are told and in which order, CallNextHookEx, and the wrong
   ways to call them. The windows stay hidden. */
// libs: user32
#include <windows.h>
#include <stdio.h>
#include <string.h>

#define SAY(what, call) do { long long v_; DWORD e_; SetLastError(77); v_ = (long long)(call); e_ = GetLastError(); printf("%s: %lld (error %lu)\n", what, v_, e_); } while (0)

static HHOOK hooks[8];
static int on, refuse;

static LRESULT CALLBACK cbt(int code, WPARAM wp, LPARAM lp)
{
    LRESULT r;
    char name[32] = "";
    /* (Windows makes another window with the first, for its input methods.) */
    if (code == HCBT_CREATEWND || code == HCBT_DESTROYWND) {
        GetClassNameA((HWND)wp, name, 32);
        if (strcmp(name, "hooked"))
            return CallNextHookEx(NULL, code, wp, lp);
    }
    if (on && code != HCBT_SETFOCUS) {
        if (code == HCBT_CREATEWND) {
            CREATESTRUCTA *c = ((CBT_CREATEWNDA *)lp)->lpcs;
            printf("  cbt create, class %s, %dx%d, style %08lx, above %d\n", HIWORD((ULONG_PTR)c->lpszClass) ? c->lpszClass : "#", c->cx, c->cy, (unsigned long)c->style, ((CBT_CREATEWNDA *)lp)->hwndInsertAfter == NULL);
        } else if (code == HCBT_MOVESIZE) {
            printf("  cbt move %ld %ld %ld %ld\n", ((RECT *)lp)->left, ((RECT *)lp)->top, ((RECT *)lp)->right, ((RECT *)lp)->bottom);
        } else {
            printf("  cbt %d %s\n", code, name);
        }
    }
    r = CallNextHookEx(NULL, code, wp, lp);
    return on && code == refuse ? 1 : r;
}

static LRESULT CALLBACK cbt2(int code, WPARAM wp, LPARAM lp)
{
    if (on && code == HCBT_DESTROYWND)
        printf("  the later one first\n");
    return CallNextHookEx(hooks[1], code, wp, lp);
}

static LRESULT CALLBACK sent(int code, WPARAM wp, LPARAM lp)
{
    CWPSTRUCT *c = (CWPSTRUCT *)lp;
    if (on && c->message >= WM_USER)
        printf("  about to be sent: code %d, own thread %d, %x %d %d\n", code, (int)wp, c->message, (int)c->wParam, (int)c->lParam);
    return CallNextHookEx(NULL, code, wp, lp);
}

static LRESULT CALLBACK answered(int code, WPARAM wp, LPARAM lp)
{
    CWPRETSTRUCT *c = (CWPRETSTRUCT *)lp;
    if (on && c->message >= WM_USER)
        printf("  answered: code %d, own thread %d, %x = %d\n", code, (int)wp, c->message, (int)c->lResult);
    return CallNextHookEx(NULL, code, wp, lp);
}

static LRESULT CALLBACK got(int code, WPARAM wp, LPARAM lp)
{
    MSG *m = (MSG *)lp;
    if (on && m->message >= WM_USER) {
        printf("  taken: code %d, removed %d, %x %d\n", code, (int)wp, m->message, (int)m->wParam);
        if (m->wParam == 7)
            m->wParam = 70;
    }
    return CallNextHookEx(NULL, code, wp, lp);
}

static LRESULT CALLBACK key(int code, WPARAM wp, LPARAM lp)
{
    printf("  a key: %d %d %lx\n", code, (int)wp, (unsigned long)lp);
    return CallNextHookEx(NULL, code, wp, lp);
}

static LRESULT CALLBACK filter(int code, WPARAM wp, LPARAM lp)
{
    printf("  filter: %d, %x\n", code, ((MSG *)lp)->message);
    return code == 5;
}

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    if (on && (m == WM_NCCREATE || m == WM_DESTROY))
        printf("  proc %x\n", m);
    if (m >= WM_USER) {
        printf("  proc %x %d\n", m, (int)wp);
        return 5;
    }
    return DefWindowProcA(h, m, wp, lp);
}

static DWORD WINAPI sender(void *h)
{
    SendMessageA((HWND)h, WM_USER + 9, 1, 2);
    PostThreadMessageA(GetWindowThreadProcessId((HWND)h, NULL), WM_NULL, 0, 0);
    return 0;
}

static HWND make(void)
{
    return CreateWindowExA(0, "hooked", "", WS_POPUP, 10, 20, 30, 40, NULL, NULL, GetModuleHandleA(NULL), NULL);
}

int main(void)
{
    WNDCLASSA wc = {0};
    DWORD me = GetCurrentThreadId();
    HWND h;
    HANDLE t;
    MSG m;
    int i;

    setvbuf(stdout, NULL, _IONBF, 0);
    wc.lpfnWndProc = proc;
    wc.lpszClassName = "hooked";
    wc.hInstance = GetModuleHandleA(NULL);
    RegisterClassA(&wc);

    printf("-- wrong\n");
    SAY("no procedure", SetWindowsHookExA(WH_CBT, NULL, NULL, me) != NULL);
    SAY("no such hook", SetWindowsHookExA(77, cbt, NULL, me) != NULL);
    SAY("no such thread", SetWindowsHookExA(WH_CBT, cbt, NULL, 3) != NULL);
    SAY("every thread without a module", SetWindowsHookExA(WH_CBT, cbt, NULL, 0) != NULL);
    SAY("a low-level one for one thread", SetWindowsHookExA(WH_KEYBOARD_LL, cbt, NULL, me) != NULL);
    SAY("unhook nothing", UnhookWindowsHookEx(NULL));
    SAY("unhook a wrong one", UnhookWindowsHookEx((HHOOK)0x1234));
    SAY("next without a hook", CallNextHookEx(NULL, 0, 0, 0));

    refuse = -1;
    hooks[0] = SetWindowsHookExA(WH_CBT, cbt, NULL, me);
    hooks[1] = SetWindowsHookExA(WH_CBT, cbt2, NULL, me);
    hooks[2] = SetWindowsHookExA(WH_CALLWNDPROC, sent, NULL, me);
    hooks[3] = SetWindowsHookExA(WH_CALLWNDPROCRET, answered, NULL, me);
    hooks[4] = SetWindowsHookExA(WH_GETMESSAGE, got, NULL, me);
    hooks[5] = SetWindowsHookExA(WH_KEYBOARD, key, NULL, me);
    hooks[6] = SetWindowsHookExA(WH_MSGFILTER, filter, NULL, me);
    for (i = 0; i < 7; i++)
        printf("%d", hooks[i] != NULL);
    printf("\n-- a window\n");
    on = 1;
    h = make();
    printf("-- moved\n");
    SetWindowPos(h, NULL, 1, 2, 50, 60, SWP_NOZORDER | SWP_NOACTIVATE);
    ShowWindow(h, SW_HIDE);
    printf("-- sent\n");
    printf("= %d\n", (int)SendMessageA(h, WM_USER + 1, 3, 4));
    t = CreateThread(NULL, 0, sender, h, 0, NULL);
    while (GetMessageA(&m, NULL, 0, 0) && m.message != WM_NULL)
        ;
    WaitForSingleObject(t, INFINITE);
    printf("-- posted\n");
    PostMessageA(h, WM_USER + 2, 7, 0);
    printf("looked at: %d", PeekMessageA(&m, h, WM_USER, WM_USER + 5, PM_NOREMOVE));
    printf(", %d\n", (int)m.wParam);
    printf("taken: %d", GetMessageA(&m, h, WM_USER, WM_USER + 5));
    printf(", %d\n", (int)m.wParam);
    DispatchMessageA(&m);
    printf("-- a key, posted\n");
    PostMessageA(h, WM_KEYDOWN, 'A', 0x1E0001);
    while (PeekMessageA(&m, h, 0, 0, PM_REMOVE))
        ;
    printf("-- filters\n");
    memset(&m, 0, sizeof m);
    m.message = WM_USER;
    SAY("5", CallMsgFilterA(&m, 5));
    SAY("6", CallMsgFilterA(&m, 6));
    printf("-- refused\n");
    refuse = HCBT_DESTROYWND;
    SAY("DestroyWindow", DestroyWindow(h));
    printf("still there: %d\n", IsWindow(h));
    refuse = HCBT_CREATEWND;
    SAY("CreateWindow", make() != NULL);
    refuse = HCBT_MOVESIZE;
    SAY("SetWindowPos", SetWindowPos(h, NULL, 3, 4, 50, 60, SWP_NOZORDER | SWP_NOACTIVATE));
    refuse = -1;
    printf("-- unhooked\n");
    SAY("one", UnhookWindowsHookEx(hooks[1]));
    SAY("again", UnhookWindowsHookEx(hooks[1]));
    DestroyWindow(h);
    for (i = 0; i < 7; i++)
        if (i != 1)
            printf("%d", UnhookWindowsHookEx(hooks[i]));
    printf("\n-- nobody listens\n");
    DestroyWindow(make());
    return 0;
}
