/* Shared by the clipboard tests (clipbrd.c, ctlclip.c), which run on the
   host's own desktop on Windows: what the user had copied (its Unicode
   text) is kept at the start and put back at the end, what a test puts on
   the clipboard is marked as not for the clipboard history, the cloud
   clipboard or clipboard monitors (the same formats on both systems), and
   OpenClipboard is retried a while (another program may have the
   clipboard open for a moment). When something else changes the
   clipboard during a test, the test says so on its standard error
   (OPOS-CTEST-NOT-COMPARED) instead of printing something different. */
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static UINT ch_exclude, ch_history, ch_cloud;
static WCHAR *ch_saved;
static SIZE_T ch_saved_len;
static int ch_foreign_said;

/* OpenClipboard, tried for about two seconds. */
static int ch_open(HWND h)
{
    for (int i = 0; i < 200; i++) {
        if (OpenClipboard(h))
            return 1;
        Sleep(10);
    }
    return 0;
}

/* Something not the test's own changed the clipboard: the output cannot
   be compared. */
static void ch_foreign(const char *why)
{
    if (!ch_foreign_said) {
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: %s\n", why);
        ch_foreign_said = 1;
    }
}

/* Whether window `h` is another process's (the clipboard's owner, say). */
static int ch_not_ours(HWND h)
{
    DWORD pid = 0;
    if (h == NULL)
        return 0;
    GetWindowThreadProcessId(h, &pid);
    return pid != GetCurrentProcessId();
}

/* Marks what is on the open clipboard as private (each format a DWORD 0). */
static void ch_mark(void)
{
    UINT f[3] = {ch_exclude, ch_history, ch_cloud};
    for (int i = 0; i < 3; i++) {
        HGLOBAL g = GlobalAlloc(GMEM_MOVEABLE, 4);
        *(DWORD *)GlobalLock(g) = 0;
        GlobalUnlock(g);
        SetClipboardData(f[i], g);
    }
}

/* Opens the clipboard, marks it private and closes it (after a control
   copied something). */
static void ch_mark_now(void)
{
    if (ch_open(NULL)) {
        ch_mark();
        CloseClipboard();
    }
}

static void ch_restore(void)
{
    if (!ch_open(NULL))
        return;
    EmptyClipboard();
    if (ch_saved) {
        HGLOBAL g = GlobalAlloc(GMEM_MOVEABLE, ch_saved_len);
        if (g) {
            memcpy(GlobalLock(g), ch_saved, ch_saved_len);
            GlobalUnlock(g);
            SetClipboardData(CF_UNICODETEXT, g);
        }
    }
    CloseClipboard();
}

/* Keeps the host's text (put back at exit) and registers the formats. */
static void ch_save(void)
{
    ch_exclude = RegisterClipboardFormatA("ExcludeClipboardContentFromMonitorProcessing");
    ch_history = RegisterClipboardFormatA("CanIncludeInClipboardHistory");
    ch_cloud = RegisterClipboardFormatA("CanUploadToCloudClipboard");
    if (ch_open(NULL)) {
        HANDLE h = GetClipboardData(CF_UNICODETEXT);
        if (h) {
            WCHAR *p = GlobalLock(h);
            if (p) {
                SIZE_T n = (wcslen(p) + 1) * sizeof(WCHAR);
                ch_saved = malloc(n);
                if (ch_saved) {
                    memcpy(ch_saved, p, n);
                    ch_saved_len = n;
                }
                GlobalUnlock(h);
            }
        }
        CloseClipboard();
    }
    atexit(ch_restore);
}

/* A registered format's name, a predefined one's number. */
static const char *ch_format(UINT f)
{
    static char buf[8][80];
    static int next;
    char *b = buf[next++ & 7];
    if (f == ch_exclude)
        return "exclude";
    if (f == ch_history)
        return "history";
    if (f == ch_cloud)
        return "cloud";
    if (f >= 0xC000) {
        char name[64];
        if (GetClipboardFormatNameA(f, name, sizeof name))
            sprintf(b, "'%s'", name);
        else
            sprintf(b, "%#x", f);
        return b;
    }
    sprintf(b, "%u", f);
    return b;
}

/* Prints `n` units of text, escaped (stopping at a NUL if `to_nul`). */
static void ch_text_w(const WCHAR *p, SIZE_T n, int to_nul)
{
    putchar('"');
    for (SIZE_T i = 0; i < n; i++) {
        WCHAR c = p[i];
        if (c == 0 && to_nul)
            break;
        if (c == '\r')
            printf("\\r");
        else if (c == '\n')
            printf("\\n");
        else if (c == '"' || c == '\\')
            printf("\\%c", (char)c);
        else if (c >= 0x20 && c < 0x7F)
            putchar((char)c);
        else
            printf("\\u%04x", c);
    }
    putchar('"');
}

static void ch_text_a(const unsigned char *p, SIZE_T n, int to_nul)
{
    putchar('"');
    for (SIZE_T i = 0; i < n; i++) {
        unsigned char c = p[i];
        if (c == 0 && to_nul)
            break;
        if (c == '\r')
            printf("\\r");
        else if (c == '\n')
            printf("\\n");
        else if (c == '"' || c == '\\')
            printf("\\%c", (char)c);
        else if (c >= 0x20 && c < 0x7F)
            putchar((char)c);
        else
            printf("\\x%02x", c);
    }
    putchar('"');
}

/* Puts text on the clipboard as format `f` (CF_UNICODETEXT: `w`, else
   `a`), `bytes` long, owned by `owner`; marks it private. */
static int ch_put(HWND owner, UINT f, const void *data, SIZE_T bytes)
{
    if (!ch_open(owner))
        return 0;
    EmptyClipboard();
    HGLOBAL g = GlobalAlloc(GMEM_MOVEABLE, bytes);
    memcpy(GlobalLock(g), data, bytes);
    GlobalUnlock(g);
    SetClipboardData(f, g);
    ch_mark();
    CloseClipboard();
    return 1;
}

static int ch_put_w(const WCHAR *s)
{
    return ch_put(NULL, CF_UNICODETEXT, s, (wcslen(s) + 1) * sizeof(WCHAR));
}

static int ch_put_a(const char *s)
{
    return ch_put(NULL, CF_TEXT, s, strlen(s) + 1);
}

/* Empties the clipboard (owned by no window). */
static void ch_empty(void)
{
    if (ch_open(NULL)) {
        EmptyClipboard();
        CloseClipboard();
    }
}
