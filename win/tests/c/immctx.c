/* Input contexts with no input method: which window has which, what a
   context remembers, and what is empty. The windows are never shown. */
// libs: imm32 user32
#include <windows.h>
#include <imm.h>
#include <stdio.h>
#include <string.h>

/* The last error a call that failed left; 77 for none. */
#define TRY(result, call) (SetLastError(77), result = (call), result ? 0 : GetLastError())

static HWND make(HWND parent)
{
    return CreateWindowExW(0, L"immctx", L"", parent ? WS_CHILD : WS_OVERLAPPED, 0, 0, 50, 50, parent, NULL, NULL, NULL);
}

static void strings(HIMC c)
{
    static const DWORD PARTS[] = {1, 2, 4, 8, 0x10, 0x20, 0x40, 0x80, 0x100, 0x200, 0x400, 0x800, 0x1000, 0x1800, 0};
    wchar_t text[20];
    LONG n;
    DWORD e;
    int i, r;
    for (i = 0; i < 15; i++) {
        lstrcpyW(text, L"kept");
        n = ImmGetCompositionStringW(c, PARTS[i], text, sizeof text);
        printf("%lx: %ld %d  ", PARTS[i], n, lstrcmpW(text, L"kept") == 0);
    }
    printf("\n");
    e = TRY(r, ImmSetCompositionStringW(c, SCS_SETSTR, (LPVOID)L"ab", 4, NULL, 0));
    printf("compose: %d %lu, there: %ld, ANSI: %ld\n", r, e, ImmGetCompositionStringW(c, GCS_COMPSTR, NULL, 0), ImmGetCompositionStringA(c, GCS_COMPSTR, NULL, 0));
    e = TRY(r, ImmGetCandidateListW(c, 0, NULL, 0));
    printf("candidates: %d", r);
    r = ImmGetGuideLineW(c, GGL_STRING, NULL, 0);
    printf(", guide: %d, notify:", r);
    for (i = 0x10; i < 0x18; i++)
        printf(" %d", ImmNotifyIME(c, i, 4, 0));
    for (i = 0; i < 5; i++)
        printf(" %d", ImmNotifyIME(c, NI_COMPOSITIONSTR, i, 0));
    printf("\n");
}

static void state(const char *what, HIMC c)
{
    COMPOSITIONFORM f;
    CANDIDATEFORM d;
    LOGFONTW font;
    LOGFONTA narrow;
    POINT p = {3, 4};
    DWORD a = 5, b = 5, e;
    int r;
    printf("-- %s\n", what);
    e = TRY(r, ImmGetOpenStatus(c));
    printf("open: %d", r);
    if (!c)
        printf(" %lu", e);
    e = TRY(r, ImmSetOpenStatus(c, TRUE));
    printf(", set: %d %lu, now %d", r, e, ImmGetOpenStatus(c));
    ImmSetOpenStatus(c, FALSE);
    printf(", closed: %d\n", ImmGetOpenStatus(c));
    e = TRY(r, ImmGetConversionStatus(c, &a, &b));
    printf("mode: %d %lu %lx %lx", r, e, a, b);
    e = TRY(r, ImmSetConversionStatus(c, 0, 2));
    printf(", set: %d %lu", r, e);
    a = b = 5;
    r = ImmGetConversionStatus(c, &a, &b);
    printf(", now %d %lx %lx, no pointers: %d\n", r, a, b, ImmGetConversionStatus(c, NULL, NULL));
    memset(&f, 0x55, sizeof f);
    r = ImmGetCompositionWindow(c, &f);
    printf("place: %d %lx", r, f.dwStyle);
    f.dwStyle = CFS_POINT;
    f.ptCurrentPos = p;
    SetRect(&f.rcArea, 1, 2, 3, 4);
    e = TRY(r, ImmSetCompositionWindow(c, &f));
    printf(", set: %d %lu", r, e);
    memset(&f, 0, sizeof f);
    r = ImmGetCompositionWindow(c, &f);
    printf(", now %d %lx %ld %ld %ld %ld\n", r, f.dwStyle, f.ptCurrentPos.x, f.ptCurrentPos.y, f.rcArea.left, f.rcArea.bottom);
    memset(&d, 0x55, sizeof d);
    r = ImmGetCandidateWindow(c, 1, &d);
    printf("candidates' place: %d %lx", r, d.dwStyle);
    d.dwIndex = 1;
    d.dwStyle = CFS_CANDIDATEPOS;
    d.ptCurrentPos = p;
    e = TRY(r, ImmSetCandidateWindow(c, &d));
    printf(", set: %d %lu", r, e);
    memset(&d, 0, sizeof d);
    r = ImmGetCandidateWindow(c, 1, &d);
    printf(", now %d %lx %lx %ld", r, d.dwIndex, d.dwStyle, d.ptCurrentPos.y);
    d.dwIndex = 4;
    printf(", a fifth: %d\n", ImmSetCandidateWindow(c, &d));
    memset(&font, 0, sizeof font);
    r = ImmGetCompositionFontW(c, &font);
    printf("font: %d %d", r, font.lfHeight != 0);
    memset(&font, 0, sizeof font);
    font.lfHeight = -13;
    lstrcpyW(font.lfFaceName, L"Arial");
    e = TRY(r, ImmSetCompositionFontW(c, &font));
    memset(&narrow, 0, sizeof narrow);
    printf(", set: %d %lu", r, e);
    r = ImmGetCompositionFontA(c, &narrow);
    printf(", now %d %ld [%s]", r, narrow.lfHeight, narrow.lfFaceName);
    lstrcpyA(narrow.lfFaceName, "Courier");
    ImmSetCompositionFontA(c, &narrow);
    memset(&font, 0, sizeof font);
    ImmGetCompositionFontW(c, &font);
    printf(" [%ls]\n", font.lfFaceName);
    r = ImmSetStatusWindowPos(c, &p);
    p.x = 0;
    printf("status: %d", r);
    r = ImmGetStatusWindowPos(c, &p);
    printf(" %d %ld\n", r, p.x);
    strings(c);
}

static HWND their_window;
static HIMC their_context;
static HANDLE ready, done;

static DWORD WINAPI other_thread(void *unused)
{
    MSG m;
    (void)unused;
    their_window = make(NULL);
    their_context = ImmGetContext(their_window);
    SetEvent(ready);
    while (MsgWaitForMultipleObjects(1, &done, FALSE, 20000, QS_ALLINPUT) == WAIT_OBJECT_0 + 1)
        while (PeekMessageW(&m, NULL, 0, 0, PM_REMOVE))
            DispatchMessageW(&m);
    return 0;
}

static void windows(HWND w, HIMC own)
{
    HWND second = make(NULL), child = make(w);
    HIMC made = ImmCreateContext(), old;
    HANDLE thread;
    DWORD e;
    int r;
    printf("all the same: %d %d\n", ImmGetContext(second) == own, ImmGetContext(child) == own);
    old = ImmAssociateContext(w, made);
    printf("another: %d %d\n", old == own, ImmGetContext(w) == made);
    old = ImmAssociateContext(w, NULL);
    printf("none: %d %d\n", old == made, ImmGetContext(w) == NULL);
    r = ImmAssociateContextEx(w, made, IACE_IGNORENOCONTEXT);
    printf("not where none is: %d %d\n", r, ImmGetContext(w) == NULL);
    old = ImmAssociateContext(w, own);
    printf("back: %d %d\n", old == NULL, ImmGetContext(w) == own);
    e = TRY(old, ImmAssociateContext((HWND)(ULONG_PTR)0x1234, made));
    printf("no window: %d %lu", old == NULL, e);
    e = TRY(old, ImmAssociateContext(w, (HIMC)(ULONG_PTR)0x1234));
    printf(", no context: %d %lu, still %d\n", old == NULL, e, ImmGetContext(w) == own);
    r = ImmAssociateContextEx(w, made, IACE_CHILDREN);
    printf("children too: %d %d %d", r, ImmGetContext(w) == made, ImmGetContext(child) == made);
    r = ImmAssociateContextEx(w, NULL, IACE_DEFAULT);
    printf(", its own again: %d %d %d\n", r, ImmGetContext(w) == own, ImmGetContext(child) == made);
    printf("bad ones: %d %d\n", ImmAssociateContextEx(w, (HIMC)(ULONG_PTR)0x1234, 0), ImmAssociateContextEx(NULL, NULL, 0));

    ready = CreateEventW(NULL, FALSE, FALSE, NULL);
    done = CreateEventW(NULL, FALSE, FALSE, NULL);
    thread = CreateThread(NULL, 0, other_thread, NULL, 0, NULL);
    WaitForSingleObject(ready, 20000);
    printf("another thread's: %d %d\n", their_context != NULL, their_context != own);
    printf("seen from here: %d\n", ImmGetContext(their_window) == their_context);
    e = TRY(old, ImmAssociateContext(their_window, made));
    printf("into its window: %d %lu", old == NULL, e);
    old = ImmAssociateContext(w, their_context);
    printf(", its context: %d %d", old == NULL, ImmGetContext(w) == own);
    printf(", set: %d, destroy: %d\n", ImmSetOpenStatus(their_context, TRUE), ImmDestroyContext(their_context));
    SetEvent(done);
    WaitForSingleObject(thread, 20000);

    ImmAssociateContext(second, made);
    r = ImmDestroyContext(made);
    printf("destroyed: %d, the window has its own: %d\n", r, ImmGetContext(second) == own);
    e = TRY(r, ImmDestroyContext(made));
    printf("again: %d %lu", r, e);
    r = ImmDestroyContext(own);
    printf(", the thread's: %d", r);
    e = TRY(r, ImmDestroyContext(NULL));
    printf(", null: %d %lu\n", r, e);
    printf("release: %d %d\n", ImmReleaseContext(w, own), ImmReleaseContext(w, NULL));
}

static void layout(HWND w)
{
    HKL k = GetKeyboardLayout(0);
    wchar_t text[50] = L"kept";
    UINT m;
    int r = ImmGetIMEFileNameW(k, text, 50);
    printf("file: %d, name: %d, conversions: %lu\n", r, (int)ImmGetDescriptionW(k, NULL, 0), ImmGetConversionListW(k, NULL, L"a", NULL, 0, GCL_CONVERSION));
    printf("properties:");
    for (m = 4; m <= 0x18; m += 4)
        printf(" %lx", ImmGetProperty(k, m));
    printf(", is one: %d, key: %u\nfor its window:", ImmIsIME(k), ImmGetVirtualKey(w));
    for (m = 0; m < 0x400; m++)
        if (ImmIsUIMessageW(NULL, m, 0, 0))
            printf(" %x", m);
    printf("\nescape: %d, hot key: %d, word: %d\n", (int)ImmEscapeW(k, NULL, IME_ESC_QUERY_SUPPORT, text), ImmSimulateHotKey(w, 0x10), ImmRegisterWordW(k, L"a", 0x80000000, L"b"));
    r = ImmDisableIME(0);
    printf("disabled: %d, its window: %d, contexts: %d\n", r, ImmGetDefaultIMEWnd(w) != NULL, ImmGetContext(w) != NULL);
}

int main(void)
{
    WNDCLASSW c = {0};
    HWND w;
    HIMC own, made;
    DWORD e;
    c.lpfnWndProc = DefWindowProcW;
    c.lpszClassName = L"immctx";
    RegisterClassW(&c);
    w = make(NULL);
    e = TRY(own, ImmGetContext(NULL));
    printf("no window: %d %lu", own == NULL, e);
    e = TRY(own, ImmGetContext((HWND)(ULONG_PTR)0x1234));
    printf(", a bad one: %d %lu", own == NULL, e);
    printf(", the desktop: %d\n", ImmGetContext(GetDesktopWindow()) == NULL);
    own = ImmGetContext(w);
    printf("a window: %d\n", own != NULL);
    windows(w, own);
    made = ImmCreateContext();
    state("made", made);
    ImmDestroyContext(made);
    state("null", NULL);
    layout(w);
    return 0;
}
