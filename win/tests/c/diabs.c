/* DirectInput and a mouse that tells places, not motion (a tablet, a
   virtual machine's mouse, SendInput with MOUSEEVENTF_ABSOLUTE): the first
   place is one to start from, also the first one after the mouse was given
   up and acquired again, however far away it is.

   No other mouse device may be acquired meanwhile, so this is not a part
   of disend.c. Motion is printed in pixels, as one move of 20 shows how
   much a pixel is. */
// libs: dinput8 user32
#include "helpers/dinp.h"
#include "helpers/insend.h"

static LONG unit; /* what 20 pixels are */

/* The motion since the last call, in pixels. */
static void moved(const char *what, IDirectInputDevice8A *d)
{
    DIMOUSESTATE2 s = {0};
    drain(60);
    HRESULT hr = IDirectInputDevice8_GetDeviceState(d, sizeof s, &s);
    if (unit == 0)
        printf("%s: %08lx, %ld %ld\n", what, (unsigned long)hr, s.lX, s.lY);
    else
        printf("%s: %08lx, %.0f %.0f pixels\n", what, (unsigned long)hr, s.lX * 20.0 / unit, s.lY * 20.0 / unit);
}

int main(void)
{
    if (!setup())
        return 0;
    wl_on = 0;
    IDirectInput8A *di = dp_a();
    IDirectInputDevice8A *d = dp_dev(di, &GUID_SysMouse);
    DIMOUSESTATE2 s = {0};
    int x = co.x + 130, y = co.y + 120;
    IDirectInputDevice8_SetDataFormat(d, &c_dfDIMouse2);
    IDirectInputDevice8_SetCooperativeLevel(d, a, DISCL_NONEXCLUSIVE | DISCL_BACKGROUND);
    HR("Acquire", IDirectInputDevice8_Acquire(d));
    move_to(x, y);
    moved("the first place", d);
    move_to(x + 20, y);
    drain(60);
    IDirectInputDevice8_GetDeviceState(d, sizeof s, &s);
    unit = s.lX;
    printf("20 pixels: %d %ld\n", unit > 0, s.lY);

    IDirectInputDevice8_Unacquire(d);
    /* (Windows ends its raw input a moment later.) */
    drain(200);
    move_to(x + 220, y + 40);
    drain(60);
    HR("Acquire again", IDirectInputDevice8_Acquire(d));
    moved("nothing yet", d);
    move_to(x + 225, y + 40);
    moved("the first place since", d);
    move_to(x + 235, y + 40);
    moved("10 more", d);

    IDirectInputDevice8_Release(d);
    IDirectInput8_Release(di);
    finish();
    return 0;
}
