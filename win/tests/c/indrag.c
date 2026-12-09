/* Moving and sizing a window by its frame with input made by SendInput,
   and the messages it gets: a click on the caption (activation, then the
   move loop, which ends at once), a drag of the caption, and sizes by the
   right border and the bottom-right corner (WM_SYSCOMMAND, the loop's
   WM_ENTERSIZEMOVE, WM_MOVING or WM_SIZING, the window's own messages,
   WM_CAPTURECHANGED, WM_EXITSIZEMOVE). A helper thread makes the input
   while the loop runs. The guards that keep the input off other
   programs' windows are in helpers/insend.h; on a host that shows only
   an outline while windows are dragged (the drag then sends other
   messages) the run is not compared. */
// libs: user32
#include "helpers/insend.h"

int main(void)
{
    if (!setup())
        return 0;
    BOOL full = TRUE;
    SystemParametersInfoA(SPI_GETDRAGFULLWINDOWS, 0, &full, 0);
    if (!full)
        stop("the host shows only an outline while windows are dragged");
    state("start");
    printf("-- onto a's caption (50, -15) and click\n");
    move_to(co.x + 50, co.y - 15);
    pump_until(WM_NCMOUSEMOVE);
    mouse(MOUSEEVENTF_LEFTDOWN, 0, 0, 0);
    mouse(MOUSEEVENTF_LEFTUP, 0, 0, 0);
    drain(300);
    state("caption clicked");

    {
        drag("drag a by its caption", co.x + 100, co.y - 15, 60, 40);
        RECT r;
        GetWindowRect(a, &r);
        drag("size a by its right border", r.right - 3, r.top + 150, 50, 0);
        GetWindowRect(a, &r);
        drag("size a by its bottom-right corner", r.right - 3, r.bottom - 3, -30, 20);
    }

    finish();
    return 0;
}
