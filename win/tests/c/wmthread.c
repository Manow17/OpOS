/* Which threads are the window manager's, and which windows are being
   destroyed. All windows are message-only. */
// libs: user32
#include <windows.h>
#include <stdio.h>

static BOOL(WINAPI *dying)(HWND);
static HWND parent, child;

static LRESULT CALLBACK procedure(HWND h, UINT m, WPARAM w, LPARAM l)
{
    if (m == WM_DESTROY || m == WM_NCDESTROY) {
        BOOL own = dying(h), other = dying(h == parent ? child : parent);
        printf("%s, %s: %d, the other %d\n", h == parent ? "parent" : "child", m == WM_DESTROY ? "WM_DESTROY" : "WM_NCDESTROY", own, other);
    }
    return DefWindowProcA(h, m, w, l);
}

static void shown(const char *what, BOOL r)
{
    DWORD e = GetLastError();
    printf("%s: %d, last error %lu\n", what, r, e);
    SetLastError(77);
}

static DWORD WINAPI asks(void *unused)
{
    SetLastError(77);
    shown("a new thread", IsGUIThread(FALSE));
    shown("made one", IsGUIThread(TRUE));
    shown("it stays one", IsGUIThread(FALSE));
    return 0;
}

static DWORD WINAPI looks(void *unused)
{
    MSG m;
    BOOL before = IsGUIThread(FALSE);
    PeekMessageA(&m, NULL, 0, 0, PM_NOREMOVE);
    printf("looks for messages: %d, then %d\n", before, IsGUIThread(FALSE));
    return 0;
}

static void run(LPTHREAD_START_ROUTINE f)
{
    HANDLE t = CreateThread(NULL, 0, f, NULL, 0, NULL);
    WaitForSingleObject(t, 5000);
    CloseHandle(t);
}

int main(void)
{
    WNDCLASSA c = {0};
    run(asks);
    run(looks);
    dying = (BOOL(WINAPI *)(HWND))(void *)GetProcAddress(GetModuleHandleA("user32"), "IsWindowInDestroy");
    c.lpfnWndProc = procedure;
    c.lpszClassName = "dying";
    RegisterClassA(&c);
    parent = CreateWindowExA(0, "dying", "", 0, 0, 0, 0, 0, HWND_MESSAGE, NULL, NULL, NULL);
    child = CreateWindowExA(0, "dying", "", WS_CHILD, 0, 0, 0, 0, parent, NULL, NULL, NULL);
    SetLastError(77);
    shown("living", dying(parent));
    DestroyWindow(parent);
    SetLastError(77);
    shown("gone", dying(parent));
    shown("none", dying(NULL));
    return 0;
}
