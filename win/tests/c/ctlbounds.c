/* Controls at the edges of their contents: a list box's caret and anchor
   when the item under the caret goes (LB_DELETESTRING, and LB_SETCOUNT
   shrinking a no-data list), then Space and the arrows on it; no-data
   list boxes of ten and a hundred million items (LB_SETCOUNT keeps no
   data for them, and its count is a 32-bit number); an edit
   control whose parent empties it in EN_MAXTEXT while EM_REPLACESEL
   waits to insert what fits. */
// libs: user32
#include <windows.h>
#include <stdio.h>

static HWND g_edit;
static int g_clear;

static LRESULT CALLBACK parent_proc(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    if (m == WM_COMMAND && g_edit && (HWND)lp == g_edit) {
        int code = HIWORD(wp);
        printf("  notify %x\n", code);
        if (code == EN_MAXTEXT && g_clear) {
            g_clear = 0;
            SetWindowTextA(g_edit, "");
            printf("  (emptied in EN_MAXTEXT)\n");
        }
    }
    return DefWindowProcA(h, m, wp, lp);
}

static void lbstate(HWND lb, const char *what)
{
    int n = (int)SendMessageA(lb, LB_GETCOUNT, 0, 0);
    printf("%s: count %d caret %lld anchor %lld cur %lld top %lld sel:", what, n, (long long)SendMessageA(lb, LB_GETCARETINDEX, 0, 0),
           (long long)SendMessageA(lb, LB_GETANCHORINDEX, 0, 0), (long long)SendMessageA(lb, LB_GETCURSEL, 0, 0),
           (long long)SendMessageA(lb, LB_GETTOPINDEX, 0, 0));
    for (int i = 0; i < n && i < 12; i++)
        printf(" %lld", (long long)SendMessageA(lb, LB_GETSEL, i, 0));
    printf("\n");
}

static void edstate(HWND e, const char *what, LRESULT r)
{
    char buf[256] = "";
    DWORD a = 0, b = 0;
    GetWindowTextA(e, buf, sizeof buf);
    SendMessageA(e, EM_GETSEL, (WPARAM)&a, (LPARAM)&b);
    printf("%s: ret %lld text \"%s\" sel %lu-%lu\n", what, (long long)r, buf, a, b);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    WNDCLASSA wc = {0};
    wc.lpfnWndProc = parent_proc;
    wc.hInstance = GetModuleHandleA(NULL);
    wc.lpszClassName = "CtlBounds";
    RegisterClassA(&wc);
    HWND p = CreateWindowExA(0, "CtlBounds", "p", WS_OVERLAPPEDWINDOW, 0, 0, 400, 400, 0, 0, wc.hInstance, 0);

    printf("-- the caret's item goes\n");
    HWND lb = CreateWindowExA(0, "ListBox", "", WS_CHILD | WS_VISIBLE | LBS_MULTIPLESEL | LBS_NOINTEGRALHEIGHT, 0, 0, 100, 200, p, (HMENU)5, 0, 0);
    SendMessageA(lb, LB_ADDSTRING, 0, (LPARAM) "A");
    SendMessageA(lb, LB_ADDSTRING, 0, (LPARAM) "B");
    SendMessageA(lb, LB_ADDSTRING, 0, (LPARAM) "C");
    SendMessageA(lb, LB_SETCARETINDEX, 2, 0);
    lbstate(lb, "multiple before");
    printf("LB_DELETESTRING 2 -> %lld\n", (long long)SendMessageA(lb, LB_DELETESTRING, 2, 0));
    lbstate(lb, "multiple after the last goes");
    SendMessageA(lb, WM_KEYDOWN, VK_SPACE, 0);
    lbstate(lb, "multiple after Space");
    DestroyWindow(lb);

    lb = CreateWindowExA(0, "ListBox", "", WS_CHILD | WS_VISIBLE | LBS_NOINTEGRALHEIGHT, 0, 0, 100, 200, p, (HMENU)5, 0, 0);
    for (int i = 0; i < 6; i++) {
        char t[2] = {(char)('A' + i), 0};
        SendMessageA(lb, LB_ADDSTRING, 0, (LPARAM)t);
    }
    SendMessageA(lb, LB_SETCURSEL, 5, 0);
    lbstate(lb, "single before");
    SendMessageA(lb, LB_DELETESTRING, 5, 0);
    lbstate(lb, "single after the selected last goes");
    SendMessageA(lb, WM_KEYDOWN, VK_UP, 0);
    lbstate(lb, "single after Up");
    DestroyWindow(lb);

    lb = CreateWindowExA(0, "ListBox", "", WS_CHILD | WS_VISIBLE | LBS_NODATA | LBS_OWNERDRAWFIXED | LBS_MULTIPLESEL | LBS_NOINTEGRALHEIGHT, 0, 0,
                         100, 200, p, (HMENU)5, 0, 0);
    printf("LB_SETCOUNT 10 -> %lld\n", (long long)SendMessageA(lb, LB_SETCOUNT, 10, 0));
    SendMessageA(lb, LB_SETCARETINDEX, 9, 0);
    lbstate(lb, "no data before");
    printf("LB_SETCOUNT 5 -> %lld\n", (long long)SendMessageA(lb, LB_SETCOUNT, 5, 0));
    lbstate(lb, "no data after it shrinks");
    SendMessageA(lb, WM_KEYDOWN, VK_SPACE, 0);
    lbstate(lb, "no data after Space");
    DestroyWindow(lb);

    printf("-- no-data list boxes of many items\n");
    for (int m = 0; m < 2; m++) {
        const char *kind = m ? "extended" : "single";
        lb = CreateWindowExA(0, "ListBox", "", WS_CHILD | WS_VISIBLE | WS_VSCROLL | LBS_NODATA | LBS_OWNERDRAWFIXED | LBS_NOINTEGRALHEIGHT |
                             (m ? LBS_EXTENDEDSEL : 0), 0, 0, 100, 200, p, (HMENU)6, 0, 0);
        WPARAM counts[] = {10000000, 100000000, (WPARAM)0x100000005ULL, 3};
        for (int i = 0; i < 4; i++) {
            LRESULT r = SendMessageA(lb, LB_SETCOUNT, counts[i], 0);
            printf("%s LB_SETCOUNT %llx -> %lld:", kind, (unsigned long long)counts[i], (long long)r);
            printf(" count %lld", (long long)SendMessageA(lb, LB_GETCOUNT, 0, 0));
            if (m) {
                int items[4] = {-1, -1, -1, -1};
                printf(" setsel %lld", (long long)SendMessageA(lb, LB_SETSEL, TRUE, 9999999));
                printf(" setsel %lld", (long long)SendMessageA(lb, LB_SETSEL, TRUE, 2));
                printf(" selcount %lld", (long long)SendMessageA(lb, LB_GETSELCOUNT, 0, 0));
                printf(" items %lld", (long long)SendMessageA(lb, LB_GETSELITEMS, 4, (LPARAM)items));
                printf(": %d %d %d", items[0], items[1], items[2]);
                printf(" getsel %lld", (long long)SendMessageA(lb, LB_GETSEL, 9999999, 0));
                printf(" %lld", (long long)SendMessageA(lb, LB_GETSEL, 6, 0));
            } else {
                printf(" setcursel %lld", (long long)SendMessageA(lb, LB_SETCURSEL, 9999999, 0));
                printf(" cur %lld", (long long)SendMessageA(lb, LB_GETCURSEL, 0, 0));
                printf(" getsel %lld", (long long)SendMessageA(lb, LB_GETSEL, 9999999, 0));
            }
            printf(" caret %lld", (long long)SendMessageA(lb, LB_GETCARETINDEX, 0, 0));
            printf(" top %lld\n", (long long)SendMessageA(lb, LB_GETTOPINDEX, 0, 0));
        }
        DestroyWindow(lb);
    }

    printf("-- emptied in EN_MAXTEXT\n");
    for (int ml = 0; ml < 2; ml++) {
        HWND e = CreateWindowExA(0, "Edit", "", WS_CHILD | WS_VISIBLE | ES_AUTOHSCROLL | (ml ? ES_MULTILINE : 0), 0, 0, 200, 60, p, (HMENU)7, 0, 0);
        SendMessageA(e, EM_LIMITTEXT, 10, 0);
        SetWindowTextA(e, "0123456789");
        SendMessageA(e, EM_SETSEL, 10, 10);
        g_edit = e;
        g_clear = 1;
        printf("%s: EM_REPLACESEL \"xyz\" at the end of a full edit\n", ml ? "multi-line" : "single-line");
        LRESULT r = SendMessageA(e, EM_REPLACESEL, TRUE, (LPARAM) "xyz");
        g_edit = NULL;
        edstate(e, "  after", r);
        DestroyWindow(e);
    }
    DestroyWindow(p);
    return 0;
}
