/* Order: a program whose main window is a dialog box, written the way an
   ordinary Win32 program is written (one of the real programs of the
   desktop's exit tests; nothing of OpOS in it). It uses the ANSI
   functions throughout.

   WinMain runs DialogBoxParam on the template of order.rc: a form to
   order pizzas with edit controls (the name, the quantity, an e-mail
   address), radio buttons (the size), a list box of several selections
   (the toppings), a drop-down list (the delivery), check boxes (gift wrap,
   a receipt by e-mail, which enables the address) and push buttons
   (Reset, Order, Cancel). The total is worked out again whenever
   something that changes it changes. Order checks the form first: a
   missing name, a quantity outside 1 to 20 or an address without "@"
   gets a message box and the focus goes back to that field; a good order
   ends the dialog with IDOK (EndDialog), Cancel with IDCANCEL. The
   program then says what was ordered and exits with 0 for an order, 1
   when cancelled.

   It says what it does on its standard output, one line at a time
   ("order: ..."), when it has one. */
// libs: user32 gdi32
// subsystem: windows
#define _CRT_SECURE_NO_WARNINGS
#include <windows.h>
#include <stdarg.h>
#include <stdio.h>
#include <string.h>
#include "order.h"

typedef struct {
    char name[48];
    int quantity;
    int size;
    int toppings; /* one bit per topping */
    int delivery;
    int gift;
    char email[64]; /* empty: no receipt */
    int total;      /* in cents */
} Order;

static const char *const SIZES[] = {"small", "medium", "large"};
static const int SIZE_PRICE[] = {650, 850, 1050};
static const char *const TOPPINGS[] = {"Cheese", "Mushrooms", "Olives", "Peppers", "Pineapple", "Basil"};
#define TOPPINGS_COUNT 6
#define TOPPING_PRICE 90
static const char *const DELIVERY[] = {"Pick up", "Courier", "Post"};
static const int DELIVERY_PRICE[] = {0, 450, 300};
#define GIFT_PRICE 150

static HINSTANCE inst;
/* Off while the dialog fills in its controls (their notifications are
   not the user's). */
static int ready;

static void say(const char *fmt, ...)
{
    char line[600];
    DWORD done;
    int n;
    va_list a;
    HANDLE out = GetStdHandle(STD_OUTPUT_HANDLE);
    if (out == NULL || out == INVALID_HANDLE_VALUE)
        return;
    strcpy(line, "order: ");
    va_start(a, fmt);
    n = vsnprintf(line + 7, sizeof line - 10, fmt, a);
    va_end(a);
    if (n < 0 || n > (int)sizeof line - 10)
        n = (int)sizeof line - 10;
    n += 7;
    line[n++] = '\r';
    line[n++] = '\n';
    WriteFile(out, line, n, &done, NULL);
}

static int size_of(HWND d)
{
    if (IsDlgButtonChecked(d, IDC_SMALL) == BST_CHECKED)
        return 0;
    if (IsDlgButtonChecked(d, IDC_LARGE) == BST_CHECKED)
        return 2;
    return 1;
}

static int toppings_of(HWND d)
{
    int sel[TOPPINGS_COUNT], n, i, bits = 0;
    n = (int)SendDlgItemMessageA(d, IDC_TOPPINGS, LB_GETSELITEMS, TOPPINGS_COUNT, (LPARAM)sel);
    for (i = 0; i < n; i++)
        bits |= 1 << sel[i];
    return bits;
}

static void toppings_text(int bits, char *out, size_t room)
{
    int i;
    out[0] = 0;
    for (i = 0; i < TOPPINGS_COUNT; i++) {
        if (bits & (1 << i)) {
            if (out[0])
                strncat(out, ", ", room - strlen(out) - 1);
            strncat(out, TOPPINGS[i], room - strlen(out) - 1);
        }
    }
    if (!out[0])
        strncat(out, "no toppings", room - 1);
}

static int count_bits(int v)
{
    int n = 0;
    for (; v; v &= v - 1)
        n++;
    return n;
}

/* The total of what the form says now, in cents (the quantity as typed,
   0 if it is not a number). */
static int total_of(HWND d)
{
    BOOL ok;
    int q = (int)GetDlgItemInt(d, IDC_QTY, &ok, FALSE);
    int each, total;
    if (!ok)
        q = 0;
    each = SIZE_PRICE[size_of(d)] + TOPPING_PRICE * count_bits(toppings_of(d));
    total = q * each;
    if (q > 0) {
        total += DELIVERY_PRICE[SendDlgItemMessageA(d, IDC_DELIVERY, CB_GETCURSEL, 0, 0)];
        if (IsDlgButtonChecked(d, IDC_GIFT) == BST_CHECKED)
            total += GIFT_PRICE;
    }
    return total;
}

static void show_total(HWND d)
{
    char text[32];
    int t = total_of(d);
    wsprintfA(text, "$%d.%02d", t / 100, t % 100);
    SetDlgItemTextA(d, IDC_TOTAL, text);
    say("total %s", text);
}

static void reset(HWND d)
{
    ready = 0;
    SetDlgItemTextA(d, IDC_NAME, "");
    SetDlgItemInt(d, IDC_QTY, 1, FALSE);
    CheckRadioButton(d, IDC_SMALL, IDC_LARGE, IDC_MEDIUM);
    SendDlgItemMessageA(d, IDC_TOPPINGS, LB_SETSEL, FALSE, -1);
    SendDlgItemMessageA(d, IDC_DELIVERY, CB_SETCURSEL, 0, 0);
    CheckDlgButton(d, IDC_GIFT, BST_UNCHECKED);
    CheckDlgButton(d, IDC_RECEIPT, BST_UNCHECKED);
    SetDlgItemTextA(d, IDC_EMAIL, "");
    EnableWindow(GetDlgItem(d, IDC_EMAIL), FALSE);
    ready = 1;
    show_total(d);
}

/* A problem with field `id`: a message box, then the focus to the field
   with its text selected. */
static void complain(HWND d, int id, const char *text)
{
    int r;
    say("invalid: %s", text);
    r = MessageBoxA(d, text, "Order", MB_OK | MB_ICONWARNING);
    say("MessageBox returned %d", r);
    SendMessageA(d, WM_NEXTDLGCTL, (WPARAM)GetDlgItem(d, id), TRUE);
    SendDlgItemMessageA(d, id, EM_SETSEL, 0, -1);
}

/* Checks the form; fills `o` and returns 1 when it is good. */
static int check(HWND d, Order *o)
{
    BOOL ok;
    char *p;
    int q;
    GetDlgItemTextA(d, IDC_NAME, o->name, sizeof o->name);
    for (p = o->name; *p == ' '; p++)
        ;
    if (!*p) {
        complain(d, IDC_NAME, "Please enter the name for the order.");
        return 0;
    }
    q = (int)GetDlgItemInt(d, IDC_QTY, &ok, FALSE);
    if (!ok || q < 1 || q > 20) {
        complain(d, IDC_QTY, "The quantity must be from 1 to 20.");
        return 0;
    }
    o->email[0] = 0;
    if (IsDlgButtonChecked(d, IDC_RECEIPT) == BST_CHECKED) {
        char *at;
        GetDlgItemTextA(d, IDC_EMAIL, o->email, sizeof o->email);
        at = strchr(o->email, '@');
        if (at == NULL || at == o->email || strchr(at, '.') == NULL) {
            complain(d, IDC_EMAIL, "Please enter the e-mail address for the receipt.");
            return 0;
        }
    }
    o->quantity = q;
    o->size = size_of(d);
    o->toppings = toppings_of(d);
    o->delivery = (int)SendDlgItemMessageA(d, IDC_DELIVERY, CB_GETCURSEL, 0, 0);
    o->gift = IsDlgButtonChecked(d, IDC_GIFT) == BST_CHECKED;
    o->total = total_of(d);
    return 1;
}

static INT_PTR CALLBACK order_proc(HWND d, UINT msg, WPARAM wp, LPARAM lp)
{
    static Order *order;
    switch (msg) {
    case WM_INITDIALOG: {
        HICON icon_big = LoadIconA(inst, MAKEINTRESOURCEA(IDI_APP));
        HICON icon_small = (HICON)LoadImageA(inst, MAKEINTRESOURCEA(IDI_APP), IMAGE_ICON, GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON), 0);
        int i;
        order = (Order *)lp;
        SendMessageA(d, WM_SETICON, ICON_BIG, (LPARAM)icon_big);
        SendMessageA(d, WM_SETICON, ICON_SMALL, (LPARAM)icon_small);
        SendDlgItemMessageA(d, IDC_NAME, EM_LIMITTEXT, sizeof order->name - 1, 0);
        SendDlgItemMessageA(d, IDC_QTY, EM_LIMITTEXT, 2, 0);
        SendDlgItemMessageA(d, IDC_EMAIL, EM_LIMITTEXT, sizeof order->email - 1, 0);
        for (i = 0; i < TOPPINGS_COUNT; i++)
            SendDlgItemMessageA(d, IDC_TOPPINGS, LB_ADDSTRING, 0, (LPARAM)TOPPINGS[i]);
        for (i = 0; i < 3; i++)
            SendDlgItemMessageA(d, IDC_DELIVERY, CB_ADDSTRING, 0, (LPARAM)DELIVERY[i]);
        say("WM_INITDIALOG");
        reset(d);
        return TRUE;
    }
    case WM_COMMAND: {
        int id = LOWORD(wp), code = HIWORD(wp);
        if (!ready)
            return FALSE;
        switch (id) {
        case IDC_NAME:
        case IDC_QTY:
        case IDC_EMAIL:
            if (code == EN_CHANGE) {
                char text[64];
                GetDlgItemTextA(d, id, text, sizeof text);
                say("%s is \"%s\"", id == IDC_NAME ? "name" : id == IDC_QTY ? "quantity" : "e-mail", text);
                if (id == IDC_QTY)
                    show_total(d);
            }
            return TRUE;
        case IDC_SMALL:
        case IDC_MEDIUM:
        case IDC_LARGE:
            if (code == BN_CLICKED) {
                say("size %s", SIZES[size_of(d)]);
                show_total(d);
            }
            return TRUE;
        case IDC_TOPPINGS:
            if (code == LBN_SELCHANGE) {
                char text[128];
                toppings_text(toppings_of(d), text, sizeof text);
                say("toppings: %s", text);
                show_total(d);
            }
            return TRUE;
        case IDC_DELIVERY:
            if (code == CBN_SELCHANGE) {
                say("delivery: %s", DELIVERY[SendDlgItemMessageA(d, IDC_DELIVERY, CB_GETCURSEL, 0, 0)]);
                show_total(d);
            }
            return TRUE;
        case IDC_GIFT:
            if (code == BN_CLICKED) {
                say("gift wrap %s", IsDlgButtonChecked(d, IDC_GIFT) == BST_CHECKED ? "on" : "off");
                show_total(d);
            }
            return TRUE;
        case IDC_RECEIPT:
            if (code == BN_CLICKED) {
                int on = IsDlgButtonChecked(d, IDC_RECEIPT) == BST_CHECKED;
                say("receipt %s", on ? "on" : "off");
                EnableWindow(GetDlgItem(d, IDC_EMAIL), on);
            }
            return TRUE;
        case IDC_RESET:
            if (code == BN_CLICKED) {
                say("reset");
                reset(d);
                SendMessageA(d, WM_NEXTDLGCTL, (WPARAM)GetDlgItem(d, IDC_NAME), TRUE);
            }
            return TRUE;
        case IDOK:
            if (check(d, order)) {
                say("EndDialog IDOK");
                EndDialog(d, IDOK);
            }
            return TRUE;
        case IDCANCEL:
            say("EndDialog IDCANCEL");
            EndDialog(d, IDCANCEL);
            return TRUE;
        }
        return FALSE;
    }
    }
    return FALSE;
}

int WINAPI WinMain(HINSTANCE instance, HINSTANCE prev, LPSTR cmdline, int show)
{
    Order o;
    INT_PTR r;
    (void)prev;
    (void)cmdline;
    (void)show;
    inst = instance;
    memset(&o, 0, sizeof o);
    r = DialogBoxParamA(instance, MAKEINTRESOURCEA(IDD_ORDER), NULL, order_proc, (LPARAM)&o);
    say("DialogBoxParam returned %d", (int)r);
    if (r == IDOK) {
        char toppings[128];
        toppings_text(o.toppings, toppings, sizeof toppings);
        say("ordered %d %s (%s) for %s, %s%s, total $%d.%02d%s%s", o.quantity, SIZES[o.size], toppings, o.name, DELIVERY[o.delivery],
            o.gift ? ", gift wrapped" : "", o.total / 100, o.total % 100, o.email[0] ? ", receipt to " : "", o.email);
        return 0;
    }
    if (r == IDCANCEL) {
        say("cancelled");
        return 1;
    }
    say("the dialog could not be shown: error %lu", GetLastError());
    return 2;
}
