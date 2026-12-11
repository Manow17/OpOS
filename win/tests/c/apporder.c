/* Drives Order (desktop/tests/apps/order.c), the real program whose main
   window is a dialog box, from outside (helpers/appdrive.h): text put into
   its edit controls (WM_SETTEXT), check boxes and radio buttons clicked
   (BM_CLICK), list box and combo box choices made and told as the
   controls tell them (LBN_SELCHANGE, CBN_SELCHANGE), Order pressed with
   a missing name, a quantity out of range and an address without "@"
   (each message box answered), then a good order; the total read back
   from the form (GetWindowText); SetWindowText from outside on the name,
   which on Windows changes only the text it keeps for the window (no
   WM_SETTEXT). A second run closes the dialog from its
   system menu (SC_CLOSE). Prints what the program says it did and its
   exit codes. */
// app: order
// libs: user32
#include "helpers/appdrive.h"
#include "../../../desktop/tests/apps/order.h"

/* Presses Order and answers the message box that says what is wrong. */
static void refused(App *a, HWND d)
{
    HWND box;
    ad_press(d, IDOK);
    ad_expect(a, "invalid");
    box = ad_window(a, "#32770", "Order", d);
    ad_answer(box, IDOK);
    ad_expect(a, "MessageBox returned");
}

static void click(HWND d, int id)
{
    SendDlgItemMessageA(d, id, BM_CLICK, 0, 0);
}

/* What typing into edit control `id` gives: WM_SETTEXT (SetWindowText
   does not send it to another program's window). */
static void type(HWND d, int id, const char *text)
{
    SendDlgItemMessageA(d, id, WM_SETTEXT, 0, (LPARAM)text);
}

int main(void)
{
    App a;
    HWND d, list, combo;
    char text[64];
    ad_start(&a, "order");
    ad_expect(&a, "total");
    d = ad_window(&a, "#32770", "Order", NULL);

    printf("-- Order with no name\n");
    refused(&a, d);
    printf("-- a name and 25 pizzas\n");
    type(d, IDC_NAME, "Ada Lovelace");
    ad_expect(&a, "name is");
    type(d, IDC_QTY, "25");
    ad_expect(&a, "total");
    refused(&a, d);
    type(d, IDC_QTY, "3");
    ad_expect(&a, "total");

    printf("-- large, cheese and olives, by courier, gift wrapped\n");
    click(d, IDC_LARGE);
    ad_expect(&a, "total");
    list = GetDlgItem(d, IDC_TOPPINGS);
    SendMessageA(list, LB_SETSEL, TRUE, 0);
    SendMessageA(list, LB_SETSEL, TRUE, 2);
    SendMessageA(d, WM_COMMAND, MAKEWPARAM(IDC_TOPPINGS, LBN_SELCHANGE), (LPARAM)list);
    ad_expect(&a, "total");
    combo = GetDlgItem(d, IDC_DELIVERY);
    SendMessageA(combo, CB_SETCURSEL, 1, 0);
    SendMessageA(d, WM_COMMAND, MAKEWPARAM(IDC_DELIVERY, CBN_SELCHANGE), (LPARAM)combo);
    ad_expect(&a, "total");
    click(d, IDC_GIFT);
    ad_expect(&a, "total");

    printf("-- a receipt to a bad address, then a good one\n");
    printf("the address box is %s\n", IsWindowEnabled(GetDlgItem(d, IDC_EMAIL)) ? "enabled" : "disabled");
    click(d, IDC_RECEIPT);
    ad_expect(&a, "receipt");
    printf("the address box is %s\n", IsWindowEnabled(GetDlgItem(d, IDC_EMAIL)) ? "enabled" : "disabled");
    type(d, IDC_EMAIL, "ada");
    ad_expect(&a, "e-mail is");
    refused(&a, d);
    type(d, IDC_EMAIL, "ada@example.org");
    ad_expect(&a, "e-mail is");
    GetDlgItemTextA(d, IDC_TOTAL, text, sizeof text);
    printf("the form shows the total %s\n", text);

    /* SetWindowText on another program's window sets the text Windows
       keeps for it, without WM_SETTEXT: the edit control and the program
       know nothing of it, and GetWindowText from here reads that text. */
    printf("-- SetDlgItemText on the name from outside\n");
    printf("SetDlgItemText returned %d\n", SetDlgItemTextA(d, IDC_NAME, "Charles Babbage"));
    {
        char *l = ad_next(&a, 500);
        printf("%s\n", l ? l : "(the program said nothing)");
    }
    GetDlgItemTextA(d, IDC_NAME, text, sizeof text);
    printf("GetDlgItemText from outside gives \"%s\"\n", text);

    printf("-- Order\n");
    ad_press(d, IDOK);
    ad_expect(&a, "EndDialog");
    ad_finish(&a);

    printf("-- again, closed from the system menu\n");
    ad_start(&a, "order");
    ad_expect(&a, "total");
    d = ad_window(&a, "#32770", "Order", NULL);
    PostMessageA(d, WM_SYSCOMMAND, SC_CLOSE, 0);
    ad_expect(&a, "EndDialog");
    ad_finish(&a);
    return 0;
}
