/* A no-data list box (LBS_NODATA) whose style loses LBS_NODATA after
   LB_SETCOUNT (SetWindowLong), then gets the messages of a list box with
   data: adding and inserting items, their data, counts, deleting,
   LB_SETCOUNT again, and the other way round (LBS_NODATA set on a list
   box made without it). The list box keeps what it was made as. */
// libs: user32
#include <windows.h>
#include <stdio.h>

static HWND parent;

static HWND make(DWORD style)
{
    return CreateWindowExW(0, L"LISTBOX", L"", WS_CHILD | WS_VISIBLE | style, 0, 0, 100, 100, parent, NULL, NULL, NULL);
}

static void show(const char *what, LRESULT r)
{
    printf("%-40s %ld\n", what, (long)r);
}

int main(void)
{
    parent = CreateWindowExW(0, L"STATIC", L"", WS_POPUP, 0, 0, 120, 120, NULL, NULL, NULL, NULL);
    HWND lb = make(LBS_NODATA | LBS_OWNERDRAWFIXED | LBS_MULTIPLESEL);
    printf("made: %s\n", lb ? "yes" : "no");
    show("LB_SETCOUNT 5:", SendMessageW(lb, LB_SETCOUNT, 5, 0));
    show("LB_SETSEL 3:", SendMessageW(lb, LB_SETSEL, TRUE, 3));
    LONG st = GetWindowLongW(lb, GWL_STYLE);
    SetWindowLongW(lb, GWL_STYLE, st & ~LBS_NODATA);
    printf("style has LBS_NODATA: %s\n", GetWindowLongW(lb, GWL_STYLE) & LBS_NODATA ? "yes" : "no");
    show("LB_GETCOUNT:", SendMessageW(lb, LB_GETCOUNT, 0, 0));
    show("LB_ADDSTRING 42:", SendMessageW(lb, LB_ADDSTRING, 0, 42));
    show("LB_INSERTSTRING 2, 7:", SendMessageW(lb, LB_INSERTSTRING, 2, 7));
    show("LB_INSERTSTRING -1, 8:", SendMessageW(lb, LB_INSERTSTRING, (WPARAM)-1, 8));
    show("LB_GETCOUNT:", SendMessageW(lb, LB_GETCOUNT, 0, 0));
    show("LB_GETITEMDATA 0:", SendMessageW(lb, LB_GETITEMDATA, 0, 0));
    show("LB_GETITEMDATA 2:", SendMessageW(lb, LB_GETITEMDATA, 2, 0));
    show("LB_SETITEMDATA 1, 9:", SendMessageW(lb, LB_SETITEMDATA, 1, 9));
    show("LB_GETITEMDATA 1:", SendMessageW(lb, LB_GETITEMDATA, 1, 0));
    show("LB_GETSEL 3:", SendMessageW(lb, LB_GETSEL, 3, 0));
    show("LB_GETSELCOUNT:", SendMessageW(lb, LB_GETSELCOUNT, 0, 0));
    show("LB_DELETESTRING 0:", SendMessageW(lb, LB_DELETESTRING, 0, 0));
    show("LB_GETCOUNT:", SendMessageW(lb, LB_GETCOUNT, 0, 0));
    show("LB_SETCOUNT 4:", SendMessageW(lb, LB_SETCOUNT, 4, 0));
    show("LB_GETCOUNT:", SendMessageW(lb, LB_GETCOUNT, 0, 0));
    show("LB_RESETCONTENT:", SendMessageW(lb, LB_RESETCONTENT, 0, 0));
    show("LB_GETCOUNT:", SendMessageW(lb, LB_GETCOUNT, 0, 0));
    show("LB_ADDSTRING 5:", SendMessageW(lb, LB_ADDSTRING, 0, 5));
    show("LB_GETCOUNT:", SendMessageW(lb, LB_GETCOUNT, 0, 0));
    UpdateWindow(lb);
    DestroyWindow(lb);

    lb = make(LBS_OWNERDRAWFIXED);
    show("with data: LB_ADDSTRING 11:", SendMessageW(lb, LB_ADDSTRING, 0, 11));
    show("LB_ADDSTRING 12:", SendMessageW(lb, LB_ADDSTRING, 0, 12));
    SetWindowLongW(lb, GWL_STYLE, GetWindowLongW(lb, GWL_STYLE) | LBS_NODATA);
    show("LBS_NODATA set: LB_SETCOUNT 6:", SendMessageW(lb, LB_SETCOUNT, 6, 0));
    show("LB_GETCOUNT:", SendMessageW(lb, LB_GETCOUNT, 0, 0));
    show("LB_GETITEMDATA 1:", SendMessageW(lb, LB_GETITEMDATA, 1, 0));
    show("LB_ADDSTRING 13:", SendMessageW(lb, LB_ADDSTRING, 0, 13));
    show("LB_GETCOUNT:", SendMessageW(lb, LB_GETCOUNT, 0, 0));
    show("LB_GETITEMDATA 2:", SendMessageW(lb, LB_GETITEMDATA, 2, 0));
    UpdateWindow(lb);
    DestroyWindow(lb);
    DestroyWindow(parent);
    return 0;
}
