/* Lists and edit boxes of another process: this program starts itself as a
   child ("msglist child"), which makes hidden controls and runs a message
   loop. The parent fills them and reads them back: strings and rectangles
   travel with the message, in both character sets; a list that keeps no
   strings takes lParam as it is. Such messages cannot be posted. */
// libs: user32
#include <windows.h>
#include <stdio.h>
#include <string.h>

static int child(void)
{
    HWND h = CreateWindowExA(0, "Static", "ml child", WS_POPUP, 0, 0, 300, 300, NULL, NULL, NULL, NULL);
    CreateWindowExA(0, "ListBox", "", WS_CHILD | LBS_HASSTRINGS, 0, 0, 100, 100, h, (HMENU)1, NULL, NULL);
    CreateWindowExA(0, "ListBox", "", WS_CHILD | LBS_OWNERDRAWFIXED, 0, 0, 100, 100, h, (HMENU)2, NULL, NULL);
    CreateWindowExW(0, L"ComboBox", L"", WS_CHILD | CBS_DROPDOWNLIST, 0, 0, 100, 100, h, (HMENU)3, NULL, NULL);
    CreateWindowExA(0, "ComboBox", "", WS_CHILD | CBS_DROPDOWNLIST | CBS_OWNERDRAWFIXED, 0, 0, 100, 100, h, (HMENU)4, NULL, NULL);
    CreateWindowExA(0, "Edit", "abcdef", WS_CHILD | ES_MULTILINE, 0, 0, 100, 100, h, (HMENU)5, NULL, NULL);
    SetWindowTextA(h, "ml ready");
    MSG m;
    while (GetMessageA(&m, NULL, 0, 0) > 0)
        DispatchMessageA(&m);
    return (int)m.wParam;
}

/* The rectangle of an edit box of this process. */
static void own(const char *what, DWORD style)
{
    HWND edit = CreateWindowExA(0, "Edit", "abcdef", WS_POPUP | style, 0, 0, 100, 96, NULL, NULL, NULL, NULL);
    RECT r = {2, 3, 40, 50};
    int set = (int)SendMessageA(edit, EM_SETRECT, 0, (LPARAM)&r), none;
    SendMessageA(edit, EM_GETRECT, 0, (LPARAM)&r);
    printf("%s: %d, %ld %ld %ld", what, set, r.left, r.top, r.right);
    none = (int)SendMessageA(edit, EM_SETRECT, 0, 0);
    SendMessageA(edit, EM_GETRECT, 0, (LPARAM)&r);
    printf("; without one %d, %ld %ld %ld\n", none, r.left, r.top, r.right);
    DestroyWindow(edit);
}

static void check(const char *what, LRESULT v)
{
    DWORD e = GetLastError();
    printf("%s: %lld (error %lu)\n", what, (long long)v, e);
}

#define SAY(what, call) (SetLastError(0), check(what, (LRESULT)(call)))

static void text(HWND h, const char *what, UINT msg, WPARAM i)
{
    char a[64];
    WCHAR w[64];
    LRESULT r;
    memset(a, 'x', sizeof a);
    memset(w, 'x', sizeof w);
    SetLastError(0);
    r = SendMessageA(h, msg, i, (LPARAM)a);
    printf("%s %lld (A): %lld (error %lu)", what, (long long)i, (long long)r, GetLastError());
    if (r >= 0 && r < 60)
        printf(" [%.*s] then %02x %02x", (int)r, a, (unsigned char)a[r], (unsigned char)a[r + 1]);
    printf("\n");
    SetLastError(0);
    r = SendMessageW(h, msg, i, (LPARAM)w);
    printf("%s %lld (W): %lld (error %lu)", what, (long long)i, (long long)r, GetLastError());
    if (r >= 0 && r < 60)
        for (int k = 0; k <= r + 1; k++)
            printf(" %04x", w[k]);
    printf("\n");
}

/* (Windows copies the item's 8 bytes as if they were text, so only up to
   the first 0; OpOS copies them all: the low two are compared.) */
static void data(HWND h, const char *what, UINT msg, WPARAM i)
{
    ULONG_PTR v[2] = {0x1111111111111111, 0x2222222222222222};
    SetLastError(0);
    LRESULT r = SendMessageA(h, msg, i, (LPARAM)v);
    printf("%s %lld, data: %lld (error %lu) %llx %llx\n", what, (long long)i, (long long)r, GetLastError(), (unsigned long long)v[0] & 0xFFFF, (unsigned long long)v[1]);
}

int main(int argc, char **argv)
{
    if (argc > 1 && strcmp(argv[1], "child") == 0)
        return child();
    setvbuf(stdout, NULL, _IONBF, 0);
    char path[MAX_PATH], cmd[MAX_PATH + 16];
    GetModuleFileNameA(NULL, path, MAX_PATH);
    snprintf(cmd, sizeof cmd, "\"%s\" child", path);
    STARTUPINFOA si = {sizeof si};
    PROCESS_INFORMATION pi;
    if (!CreateProcessA(NULL, cmd, NULL, NULL, FALSE, 0, NULL, NULL, &si, &pi))
        return 1;
    HWND h = NULL;
    for (int i = 0; i < 1000 && !h; i++) {
        h = FindWindowA("Static", "ml ready");
        if (!h)
            Sleep(10);
    }
    if (!h)
        return 1;
    HWND list = GetDlgItem(h, 1), raw = GetDlgItem(h, 2), combo = GetDlgItem(h, 3), rawcombo = GetDlgItem(h, 4), edit = GetDlgItem(h, 5);
    RECT r;

    printf("-- a list box\n");
    SAY("LB_ADDSTRING (A)", SendMessageA(list, LB_ADDSTRING, 0, (LPARAM) "first"));
    SAY("LB_ADDSTRING (W)", SendMessageW(list, LB_ADDSTRING, 0, (LPARAM)L"second \x00e9"));
    SAY("LB_INSERTSTRING", SendMessageA(list, LB_INSERTSTRING, 0, (LPARAM) ""));
    SAY("LB_FINDSTRING", SendMessageA(list, LB_FINDSTRING, (WPARAM)-1, (LPARAM) "SEC"));
    SAY("LB_FINDSTRINGEXACT", SendMessageW(list, LB_FINDSTRINGEXACT, (WPARAM)-1, (LPARAM)L"first"));
    SAY("LB_SELECTSTRING", SendMessageA(list, LB_SELECTSTRING, (WPARAM)-1, (LPARAM) "fir"));
    SAY("LB_GETTEXTLEN", SendMessageA(list, LB_GETTEXTLEN, 2, 0));
    for (int i = 0; i < 4; i++)
        text(list, "LB_GETTEXT", LB_GETTEXT, i);
    text(list, "LB_GETTEXT", LB_GETTEXT, (WPARAM)-1);
    memset(&r, 0, sizeof r);
    SAY("LB_GETITEMRECT", SendMessageA(list, LB_GETITEMRECT, 0, (LPARAM)&r));
    printf("  %ld %ld %d %d\n", r.left, r.top, r.right > 0, r.bottom > 0);

    printf("-- a list box without strings\n");
    SAY("LB_ADDSTRING", SendMessageA(raw, LB_ADDSTRING, 0, 0x1234));
    SAY("LB_INSERTSTRING", SendMessageW(raw, LB_INSERTSTRING, 0, 0x123456789A));
    SAY("LB_FINDSTRING", SendMessageA(raw, LB_FINDSTRING, (WPARAM)-1, 0x1234));
    data(raw, "LB_GETTEXT", LB_GETTEXT, 0);
    data(raw, "LB_GETTEXT", LB_GETTEXT, 1);
    data(raw, "LB_GETTEXT", LB_GETTEXT, 2);

    printf("-- a combo box\n");
    SAY("CB_ADDSTRING (A)", SendMessageA(combo, CB_ADDSTRING, 0, (LPARAM) "one"));
    SAY("CB_INSERTSTRING (W)", SendMessageW(combo, CB_INSERTSTRING, (WPARAM)-1, (LPARAM)L"two \x00fc"));
    SAY("CB_FINDSTRING", SendMessageA(combo, CB_FINDSTRING, (WPARAM)-1, (LPARAM) "t"));
    SAY("CB_FINDSTRINGEXACT", SendMessageA(combo, CB_FINDSTRINGEXACT, (WPARAM)-1, (LPARAM) "t"));
    SAY("CB_SELECTSTRING", SendMessageA(combo, CB_SELECTSTRING, (WPARAM)-1, (LPARAM) "on"));
    SAY("CB_GETLBTEXTLEN", SendMessageA(combo, CB_GETLBTEXTLEN, 1, 0));
    for (int i = 0; i < 3; i++)
        text(combo, "CB_GETLBTEXT", CB_GETLBTEXT, i);
    memset(&r, 0, sizeof r);
    SAY("CB_GETDROPPEDCONTROLRECT", SendMessageA(combo, CB_GETDROPPEDCONTROLRECT, 0, (LPARAM)&r));
    printf("  filled in: %d\n", r.right > r.left);
    SAY("CB_ADDSTRING, no strings", SendMessageA(rawcombo, CB_ADDSTRING, 0, 0x4321));
    data(rawcombo, "CB_GETLBTEXT", CB_GETLBTEXT, 0);

    printf("-- an edit box\n");
    SAY("EM_SETSEL", SendMessageA(edit, EM_SETSEL, 1, 3));
    SAY("EM_REPLACESEL (A)", SendMessageA(edit, EM_REPLACESEL, 0, (LPARAM) "XYZ"));
    SAY("EM_REPLACESEL (W)", SendMessageW(edit, EM_REPLACESEL, 0, (LPARAM)L"\x00e4"));
    text(edit, "WM_GETTEXT", WM_GETTEXT, 20);
    SetRect(&r, 2, 3, 40, 50);
    SAY("EM_SETRECT", SendMessageA(edit, EM_SETRECT, 0, (LPARAM)&r));
    memset(&r, 0, sizeof r);
    SAY("EM_GETRECT", SendMessageA(edit, EM_GETRECT, 0, (LPARAM)&r));
    printf("  %ld %ld %ld %ld\n", r.left, r.top, r.right, r.bottom);
    SAY("EM_SETRECT, none", SendMessageA(edit, EM_SETRECT, 0, 0));
    SAY("EM_SETRECTNP, none", SendMessageA(edit, EM_SETRECTNP, 0, 0));
    memset(&r, 0, sizeof r);
    SAY("EM_GETRECT", SendMessageA(edit, EM_GETRECT, 0, (LPARAM)&r));
    printf("  %ld %ld %ld %ld\n", r.left, r.top, r.right, r.bottom);

    printf("-- of this process\n");
    own("many lines", ES_MULTILINE);
    own("one line", 0);

    printf("-- posts\n");
    SAY("LB_ADDSTRING", PostMessageA(list, LB_ADDSTRING, 0, (LPARAM) "x"));
    SAY("LB_ADDSTRING, no strings", PostMessageA(raw, LB_ADDSTRING, 0, 5));
    SAY("LB_GETTEXT", PostMessageA(list, LB_GETTEXT, 0, (LPARAM)path));
    SAY("LB_GETITEMRECT", PostMessageA(list, LB_GETITEMRECT, 0, (LPARAM)&r));
    SAY("CB_ADDSTRING", PostMessageA(combo, CB_ADDSTRING, 0, (LPARAM) "x"));
    SAY("CB_GETLBTEXT", PostMessageA(combo, CB_GETLBTEXT, 0, (LPARAM)path));
    SAY("EM_REPLACESEL", PostMessageA(edit, EM_REPLACESEL, 0, (LPARAM) "x"));
    SAY("LB_GETCOUNT", SendMessageA(list, LB_GETCOUNT, 0, 0));
    SAY("LB_GETCOUNT, no strings", SendMessageA(raw, LB_GETCOUNT, 0, 0));

    PostThreadMessageA(pi.dwThreadId, WM_QUIT, 3, 0);
    WaitForSingleObject(pi.hProcess, 10000);
    DWORD code = 99;
    GetExitCodeProcess(pi.hProcess, &code);
    printf("child exit code %lu\n", code);
    return 0;
}
