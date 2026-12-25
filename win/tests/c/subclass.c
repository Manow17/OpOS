/* comctl32: window subclasses, the order they are called in and what may be
   changed while they are; icons by size. All windows are message-only. The
   functions are of version 6, which a manifest asks for. */
// libs: user32 gdi32
#include <windows.h>
#include <stdio.h>
#include <string.h>

typedef LRESULT(CALLBACK *Subclass)(HWND, UINT, WPARAM, LPARAM, UINT_PTR, DWORD_PTR);
static BOOL(WINAPI *set)(HWND, Subclass, UINT_PTR, DWORD_PTR);
static BOOL(WINAPI *get)(HWND, Subclass, UINT_PTR, DWORD_PTR *);
static BOOL(WINAPI *take)(HWND, Subclass, UINT_PTR);
static LRESULT(WINAPI *next)(HWND, UINT, WPARAM, LPARAM);
static HRESULT(WINAPI *metric)(HINSTANCE, PCWSTR, int, HICON *);
static HRESULT(WINAPI *scaled)(HINSTANCE, PCWSTR, int, int, HICON *);
static HRESULT(WINAPI *ask)(const void *, int *, int *, BOOL *);

enum { PLAIN = WM_USER, TAKE_OWN, TAKE_OTHER, ADD, NESTED, TWICE, RENEW, DESTROY };

static void load(void)
{
    static const char manifest[] =
        "<assembly xmlns=\"urn:schemas-microsoft-com:asm.v1\" manifestVersion=\"1.0\"><dependency><dependentAssembly>"
        "<assemblyIdentity type=\"win32\" name=\"Microsoft.Windows.Common-Controls\" version=\"6.0.0.0\" processorArchitecture=\"*\" "
        "publicKeyToken=\"6595b64144ccf1df\" language=\"*\"/></dependentAssembly></dependency></assembly>";
    WCHAR path[MAX_PATH + 32];
    ACTCTXW c;
    HANDLE f, context;
    ULONG_PTR cookie;
    HMODULE m;
    DWORD n;
    GetTempPathW(MAX_PATH, path);
    wcscat(path, L"subclass-test.manifest");
    f = CreateFileW(path, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    WriteFile(f, manifest, sizeof manifest - 1, &n, NULL);
    CloseHandle(f);
    memset(&c, 0, sizeof c);
    c.cbSize = sizeof c;
    c.lpSource = path;
    context = CreateActCtxW(&c);
    DeleteFileW(path);
    ActivateActCtx(context, &cookie);
    m = LoadLibraryA("comctl32.dll");
    DeactivateActCtx(0, cookie);
    set = (void *)GetProcAddress(m, "SetWindowSubclass");
    get = (void *)GetProcAddress(m, "GetWindowSubclass");
    take = (void *)GetProcAddress(m, "RemoveWindowSubclass");
    next = (void *)GetProcAddress(m, "DefSubclassProc");
    metric = (void *)GetProcAddress(m, "LoadIconMetric");
    scaled = (void *)GetProcAddress(m, "LoadIconWithScaleDown");
    ask = (void *)GetProcAddress(m, "TaskDialogIndirect");
    printf("by number: %d %d %d %d %d %d %d\n", (void *)set == (void *)GetProcAddress(m, (char *)410), (void *)get == (void *)GetProcAddress(m, (char *)411),
           (void *)take == (void *)GetProcAddress(m, (char *)412), (void *)next == (void *)GetProcAddress(m, (char *)413),
           (void *)metric == (void *)GetProcAddress(m, (char *)380), (void *)scaled == (void *)GetProcAddress(m, (char *)381),
           (void *)ask == (void *)GetProcAddress(m, (char *)345));
}

/* A message's name, if it is one to print. */
static const char *name(UINT m)
{
    static const char *const names[] = {"plain", "take own", "take other", "add", "nested", "twice", "renew", "destroy"};
    return m == WM_DESTROY ? "WM_DESTROY" : m == WM_NCDESTROY ? "WM_NCDESTROY" : m >= PLAIN && m <= DESTROY ? names[m - PLAIN] : NULL;
}

static LRESULT CALLBACK own(HWND h, UINT m, WPARAM w, LPARAM l)
{
    if (name(m))
        printf("  own: %s\n", name(m));
    return m == PLAIN ? 9 : DefWindowProcW(h, m, w, l);
}

static LRESULT CALLBACK cover(HWND h, UINT m, WPARAM w, LPARAM l)
{
    return DefWindowProcW(h, m, w, l);
}

static LRESULT CALLBACK second(HWND h, UINT m, WPARAM w, LPARAM l, UINT_PTR id, DWORD_PTR data)
{
    LRESULT r;
    if (name(m))
        printf("  second %d (%d): %s\n", (int)id, (int)data, name(m));
    r = next(h, m, w, l);
    if (name(m))
        printf("  second %d gets %d\n", (int)id, (int)r);
    return r;
}

static LRESULT CALLBACK first(HWND h, UINT m, WPARAM w, LPARAM l, UINT_PTR id, DWORD_PTR data)
{
    LRESULT r;
    if (name(m))
        printf("  first %d (%d): %s\n", (int)id, (int)data, name(m));
    if (id == 1 && m == TAKE_OWN)
        printf("  taken %d\n", take(h, first, 1));
    if (id == 1 && m == TAKE_OTHER)
        printf("  taken %d\n", take(h, second, 2));
    if (id == 1 && m == ADD)
        printf("  added %d\n", set(h, second, 7, 70));
    if (id == 1 && m == NESTED)
        SendMessageW(h, PLAIN, 0, 0);
    if (id == 1 && m == TWICE)
        next(h, PLAIN, 0, 0);
    if (id == 1 && m == RENEW) {
        BOOL taken = take(h, first, 1), added = set(h, first, 1, 11);
        printf("  renewed %d %d\n", taken, added);
    }
    if (id == 1 && m == DESTROY) {
        BOOL gone = DestroyWindow(h);
        printf("  destroyed %d, a window %d\n", gone, IsWindow(h));
    }
    r = next(h, m, w, l);
    if (name(m))
        printf("  first %d gets %d\n", (int)id, (int)r);
    if (m == WM_NCDESTROY)
        printf("  still there %d\n", get(h, first, id, &data));
    return r;
}

static HWND window(void)
{
    return CreateWindowExW(0, L"subclassed", L"", 0, 0, 0, 0, 0, HWND_MESSAGE, NULL, NULL, NULL);
}

static void shown(const char *what, LRESULT r)
{
    DWORD e = GetLastError();
    printf("%s: %d, last error %lu\n", what, (int)r, e);
    SetLastError(77);
}

static void refused(void)
{
    HWND h = window();
    DWORD_PTR data = 5;
    SetLastError(77);
    shown("get none", get(h, first, 1, &data));
    printf("data %d\n", (int)data);
    shown("get to null", get(h, first, 1, NULL));
    shown("take none", take(h, first, 1));
    shown("set on null", set(NULL, first, 1, 1));
    shown("set null", set(h, NULL, 1, 1));
    shown("set on no window", set((HWND)0x1234560, first, 1, 1));
    shown("get of null", get(NULL, first, 1, &data));
    shown("get null", get(h, NULL, 1, &data));
    shown("take of null", take(NULL, first, 1));
    shown("take null", take(h, NULL, 1));
    shown("next without any", next(h, PLAIN, 0, 0));
    shown("next of null", next(NULL, PLAIN, 0, 0));
    DestroyWindow(h);
}

static void order(void)
{
    static const UINT messages[] = {PLAIN, NESTED, TWICE, RENEW, PLAIN, ADD, PLAIN, TAKE_OTHER, TAKE_OWN, PLAIN};
    HWND h = window();
    LONG_PTR before = GetWindowLongPtrW(h, GWLP_WNDPROC);
    DWORD_PTR data = 5;
    int i;
    SetLastError(77);
    shown("set first 1", set(h, first, 1, 10));
    printf("the same procedure %d, Unicode %d\n", GetWindowLongPtrW(h, GWLP_WNDPROC) == before, IsWindowUnicode(h));
    shown("next outside", next(h, PLAIN, 0, 0));
    shown("set second 2", set(h, second, 2, 20));
    shown("set first 3", set(h, first, 3, 30));
    shown("set first 1 again", set(h, first, 1, 12));
    shown("get", get(h, first, 1, &data));
    printf("data %d\n", (int)data);
    shown("get to null", get(h, first, 1, NULL));
    shown("get another number", get(h, first, 2, &data));
    for (i = 0; i < 10; i++) {
        LRESULT r;
        printf("send %s\n", name(messages[i]));
        r = SendMessageW(h, messages[i], 0, 0);
        printf("sent: %d\n", (int)r);
    }
    printf("take the rest: %d", take(h, first, 3));
    printf(" %d\n", take(h, second, 7));
    printf("the same procedure %d\n", GetWindowLongPtrW(h, GWLP_WNDPROC) == before);
    set(h, first, 1, 10);
    set(h, second, 2, 20);
    printf("destroy\n");
    DestroyWindow(h);
    h = window();
    set(h, first, 1, 10);
    set(h, second, 2, 20);
    printf("destroy inside\n");
    SendMessageW(h, DESTROY, 0, 0);
}

static void covered(void)
{
    HWND h = window();
    LONG_PTR ours;
    LRESULT r;
    set(h, first, 1, 10);
    ours = SetWindowLongPtrW(h, GWLP_WNDPROC, (LONG_PTR)cover);
    printf("covered: taken %d", take(h, first, 1));
    printf(", still covered %d\n", GetWindowLongPtrW(h, GWLP_WNDPROC) == (LONG_PTR)cover);
    r = CallWindowProcW((WNDPROC)ours, h, PLAIN, 0, 0);
    printf("what was there passes on: %d\n", (int)r);
    printf("set again %d\n", set(h, second, 1, 10));
    SendMessageW(h, PLAIN, 0, 0);
    SetWindowLongPtrW(h, GWLP_WNDPROC, ours);
    r = SendMessageW(h, PLAIN, 0, 0);
    printf("uncovered: %d\n", (int)r);
    DestroyWindow(h);
}

static DWORD WINAPI other(void *h)
{
    DWORD_PTR data = 5;
    SetLastError(77);
    shown("other thread: set", set(h, first, 1, 1));
    shown("next", next(h, PLAIN, 0, 0));
    shown("get", get(h, first, 3, &data));
    printf("data %d\n", (int)data);
    shown("take", take(h, first, 3));
    return 0;
}

static void threads(void)
{
    HWND h = window();
    HANDLE t;
    MSG m;
    set(h, first, 3, 30);
    t = CreateThread(NULL, 0, other, h, 0, NULL);
    while (MsgWaitForMultipleObjects(1, &t, FALSE, 5000, QS_ALLINPUT) == WAIT_OBJECT_0 + 1)
        while (PeekMessageW(&m, NULL, 0, 0, PM_REMOVE))
            DispatchMessageW(&m);
    CloseHandle(t);
    SendMessageW(h, PLAIN, 0, 0);
    DestroyWindow(h);
}

static void narrow(void)
{
    WNDCLASSA c;
    HWND h;
    memset(&c, 0, sizeof c);
    c.lpfnWndProc = DefWindowProcA;
    c.lpszClassName = "narrow";
    RegisterClassA(&c);
    h = CreateWindowExA(0, "narrow", "", 0, 0, 0, 0, 0, HWND_MESSAGE, NULL, NULL, NULL);
    printf("ANSI window: %d", IsWindowUnicode(h));
    set(h, second, 1, 1);
    printf(", subclassed %d", IsWindowUnicode(h));
    take(h, second, 1);
    printf(", again %d\n", IsWindowUnicode(h));
    DestroyWindow(h);
}

static void icon(const char *what, HRESULT h, HICON i)
{
    ICONINFO info;
    BITMAP b;
    printf("%s: %08lx", what, h);
    if (i) {
        GetIconInfo(i, &info);
        GetObjectW(info.hbmColor, sizeof b, &b);
        printf(", %ld by %ld", b.bmWidth, b.bmHeight);
        DeleteObject(info.hbmColor);
        DeleteObject(info.hbmMask);
        printf(", destroyed %d", DestroyIcon(i));
    }
    printf("\n");
}

static void icons(void)
{
    static const WCHAR *const any = (const WCHAR *)IDI_APPLICATION;
    HMODULE none = GetModuleHandleW(NULL);
    HICON i = NULL;
    HRESULT h = metric(NULL, any, 0, &i);
    icon("small", h, i);
    h = metric(NULL, any, 1, &i);
    icon("large", h, i);
    h = metric(NULL, any, 2, &i);
    icon("no such size", h, i);
    h = metric(NULL, NULL, 0, &i);
    icon("no name", h, i);
    h = metric(none, MAKEINTRESOURCEW(5), 0, &i);
    /* A linker may put other resources into the program. */
    printf("a program without icons: %d\n",
           !i && (h == HRESULT_FROM_WIN32(ERROR_RESOURCE_DATA_NOT_FOUND) || h == HRESULT_FROM_WIN32(ERROR_RESOURCE_TYPE_NOT_FOUND)));
    h = metric(NULL, L"C:\\nosuch.ico", 0, &i);
    icon("no such file", h, i);
    h = scaled(NULL, any, 24, 24, &i);
    icon("24", h, i);
    h = scaled(NULL, any, 20, 10, &i);
    icon("20 by 10", h, i);
    h = scaled(NULL, any, -1, 16, &i);
    icon("less than nothing", h, i);
}

int main(void)
{
    WNDCLASSW c;
    int button = 5;
    HRESULT h;
    load();
    memset(&c, 0, sizeof c);
    c.lpfnWndProc = own;
    c.lpszClassName = L"subclassed";
    RegisterClassW(&c);
    refused();
    order();
    covered();
    threads();
    narrow();
    icons();
    h = ask(NULL, &button, NULL, NULL);
    printf("ask nothing: %08lx, button %d\n", h, button);
    return 0;
}
