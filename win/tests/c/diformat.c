/* DirectInput's data formats: what GetdfDIJoystick gives; the standard
   formats on the mouse and the keyboard; a program's own formats: which
   object each wanted one gets, by GUID, type and instance, optional ones,
   those that match nothing, offsets, sizes and flags, with the state that
   comes of it while nothing is pressed or moved; and the structure's
   errors, also while the device is acquired.

   Absolute axes start at a value that differs in each run, so their state
   is not printed. */
// libs: dinput8 user32
#include "helpers/dinp.h"

#define COUNT(a) (int)(sizeof(a) / sizeof(a[0]))
#define ANY DIDFT_ANYINSTANCE
#define OPT 0x80000000
#define AXIS (DIDFT_AXIS | ANY)
#define BUTTON (DIDFT_BUTTON | ANY)

static IDirectInput8A *di;

static void dump(const DIDATAFORMAT *f)
{
    printf("size %lu, objects of %lu, flags %lx, data %lu, %lu objects\n", (unsigned long)f->dwSize, (unsigned long)f->dwObjSize,
           (unsigned long)f->dwFlags, (unsigned long)f->dwDataSize, (unsigned long)f->dwNumObjs);
    for (DWORD i = 0; i < f->dwNumObjs; i++) {
        const DIOBJECTDATAFORMAT *o = &f->rgodf[i];
        printf("  %s offset %lx type %lx flags %lx\n", dp_guid(o->pguid), (unsigned long)o->dwOfs, (unsigned long)o->dwType, (unsigned long)o->dwFlags);
    }
}

static DWORD axis_mode(IDirectInputDevice8A *d)
{
    DIPROPDWORD p = {{sizeof p, sizeof(DIPROPHEADER), 0, DIPH_DEVICE}, 99};
    IDirectInputDevice8_GetProperty(d, DIPROP_AXISMODE, &p.diph);
    return p.dwData;
}

/* Which object is at each offset. */
static void map(IDirectInputDevice8A *d, DWORD size)
{
    for (DWORD i = 0; i < size; i++) {
        DIDEVICEOBJECTINSTANCEA o = {sizeof o};
        if (SUCCEEDED(IDirectInputDevice8_GetObjectInfo(d, &o, i, DIPH_BYOFFSET)))
            printf(" %lx:%s", (unsigned long)i, o.tszName);
    }
}

static void try(const GUID *g, const char *what, DWORD flags, DWORD size, int n, DIOBJECTDATAFORMAT *of)
{
    IDirectInputDevice8A *d = dp_dev(di, g);
    DIDATAFORMAT f = {sizeof f, sizeof of[0], flags, size, n, of};
    HRESULT hr = IDirectInputDevice8_SetDataFormat(d, &f);
    printf("%s: %08lx mode %lu", what, (unsigned long)hr, (unsigned long)axis_mode(d));
    if (SUCCEEDED(hr)) {
        DWORD shown = size < 32 ? size : 32;
        BYTE state[64];
        map(d, shown);
        if (size <= sizeof state && axis_mode(d) == DIPROPAXISMODE_REL) {
            DWORD before = dp_input();
            memset(state, 0xCC, sizeof state);
            IDirectInputDevice8_Acquire(d);
            hr = IDirectInputDevice8_GetDeviceState(d, size, state);
            dp_check_rest(before);
            printf(", state %08lx", (unsigned long)hr);
            for (DWORD i = 0; i < shown; i++)
                printf(" %02x", state[i]);
        }
    }
    puts("");
    IDirectInputDevice8_Release(d);
}

#define TRY(g, what, flags, size, ...)                                        \
    do {                                                                      \
        DIOBJECTDATAFORMAT of_[] = {__VA_ARGS__};                             \
        try(g, what, flags, size, COUNT(of_), of_);                           \
    } while (0)

static void standard(void)
{
    static const struct {
        const char *name;
        const DIDATAFORMAT *f;
    } formats[] = {{"c_dfDIKeyboard", &c_dfDIKeyboard}, {"c_dfDIMouse", &c_dfDIMouse}, {"c_dfDIMouse2", &c_dfDIMouse2}, {"c_dfDIJoystick", &c_dfDIJoystick}};
    static const GUID *const both[] = {&GUID_SysMouse, &GUID_SysKeyboard};
    LPCDIDATAFORMAT(WINAPI * get)(void) = (LPCDIDATAFORMAT(WINAPI *)(void))(void *)GetProcAddress(GetModuleHandleA("dinput8.dll"), "GetdfDIJoystick");
    puts("== GetdfDIJoystick");
    dump(get());
    puts("== the standard formats");
    for (int i = 0; i < COUNT(formats); i++)
        for (int k = 0; k < 2; k++) {
            IDirectInputDevice8A *d = dp_dev(di, both[k]);
            HRESULT hr = IDirectInputDevice8_SetDataFormat(d, formats[i].f);
            printf("%s on %s: %08lx mode %lu", formats[i].name, dp_guid(both[k]), (unsigned long)hr, (unsigned long)axis_mode(d));
            if (SUCCEEDED(hr) && !k)
                map(d, formats[i].f->dwDataSize);
            puts("");
            IDirectInputDevice8_Release(d);
        }
}

static void mouse(void)
{
    const GUID *m = &GUID_SysMouse;
    const DWORD rel = DIDF_RELAXIS;
    puts("== the mouse: which object");
    TRY(m, "two axes", rel, 8, {NULL, 0, AXIS, 0}, {NULL, 4, AXIS, 0});
    TRY(m, "four axes", rel, 16, {NULL, 0, AXIS, 0}, {NULL, 4, AXIS, 0}, {NULL, 8, AXIS, 0}, {NULL, 12, AXIS, 0});
    TRY(m, "four axes, the last optional", rel, 16, {NULL, 0, AXIS, 0}, {NULL, 4, AXIS, 0}, {NULL, 8, AXIS, 0}, {NULL, 12, AXIS | OPT, 0});
    TRY(m, "any axis, then X", rel, 8, {NULL, 0, AXIS, 0}, {&GUID_XAxis, 4, AXIS, 0});
    TRY(m, "X, then any axis", rel, 8, {&GUID_XAxis, 4, AXIS, 0}, {NULL, 0, AXIS, 0});
    TRY(m, "X twice", rel, 8, {&GUID_XAxis, 0, AXIS, 0}, {&GUID_XAxis, 4, AXIS, 0});
    TRY(m, "X twice, once optional", rel, 8, {&GUID_XAxis, 0, AXIS, 0}, {&GUID_XAxis, 4, AXIS | OPT, 0});
    TRY(m, "a relative axis", rel, 4, {NULL, 0, DIDFT_RELAXIS | ANY, 0});
    TRY(m, "an absolute axis", rel, 4, {NULL, 0, DIDFT_ABSAXIS | ANY, 0});
    TRY(m, "an absolute axis, absolute", DIDF_ABSAXIS, 4, {NULL, 0, DIDFT_ABSAXIS | ANY, 0});
    TRY(m, "a relative axis, absolute", DIDF_ABSAXIS, 4, {NULL, 0, DIDFT_RELAXIS | ANY, 0});
    TRY(m, "axis 1", rel, 4, {NULL, 0, DIDFT_AXIS | 0x100, 0});
    TRY(m, "axis 1 as X", rel, 4, {&GUID_XAxis, 0, DIDFT_AXIS | 0x100, 0});
    TRY(m, "axis 7", rel, 4, {NULL, 0, DIDFT_AXIS | 0x700, 0});
    TRY(m, "axis 7, optional", rel, 4, {NULL, 0, DIDFT_AXIS | 0x700 | OPT, 0});
    TRY(m, "any two, then axis 0", rel, 12, {NULL, 0, AXIS, 0}, {NULL, 4, AXIS, 0}, {NULL, 8, DIDFT_AXIS, 0});
    TRY(m, "button 3", rel, 4, {NULL, 0, DIDFT_BUTTON | 0x300, 0});
    TRY(m, "button 0", rel, 4, {NULL, 0, DIDFT_BUTTON, 0});
    TRY(m, "a push button", rel, 4, {NULL, 0, DIDFT_PSHBUTTON | ANY, 0});
    TRY(m, "a toggle button", rel, 4, {NULL, 0, DIDFT_TGLBUTTON | ANY, 0});
    TRY(m, "nine buttons", rel, 12, {NULL, 0, BUTTON, 0}, {NULL, 1, BUTTON, 0}, {NULL, 2, BUTTON, 0}, {NULL, 3, BUTTON, 0}, {NULL, 4, BUTTON, 0},
        {NULL, 5, BUTTON, 0}, {NULL, 6, BUTTON, 0}, {NULL, 7, BUTTON, 0}, {NULL, 8, BUTTON, 0});
    TRY(m, "a button by GUID", rel, 4, {&GUID_Button, 0, BUTTON, 0});
    TRY(m, "a button's GUID, an axis's type", rel, 4, {&GUID_Button, 0, AXIS, 0});
    TRY(m, "an axis or button", rel, 4, {NULL, 0, AXIS | BUTTON, 0});
    TRY(m, "a button, then an axis or button", rel, 8, {NULL, 7, BUTTON, 0}, {NULL, 0, AXIS | BUTTON, 0});
    TRY(m, "no type", rel, 4, {NULL, 0, ANY, 0});
    TRY(m, "no type, X", rel, 4, {&GUID_XAxis, 0, ANY, 0});
    TRY(m, "no type, optional", rel, 4, {NULL, 0, OPT, 0});
    TRY(m, "an Rx axis", rel, 4, {&GUID_RxAxis, 0, AXIS, 0});
    TRY(m, "an Rx axis, optional", rel, 4, {&GUID_RxAxis, 0, AXIS | OPT, 0});
    TRY(m, "a hat", rel, 4, {NULL, 0, DIDFT_POV | ANY, 0});
    TRY(m, "a hat, optional", rel, 4, {NULL, 0, DIDFT_POV | ANY | OPT, 0});
    TRY(m, "a slider and a hat, optional, and an axis", rel, 12, {&GUID_Slider, 0, AXIS | OPT, 0}, {&GUID_POV, 4, DIDFT_POV | ANY | OPT, 0}, {NULL, 8, AXIS, 0});
    TRY(m, "a force feedback axis", rel, 4, {NULL, 0, AXIS | DIDFT_FFACTUATOR, 0});
    TRY(m, "an axis's position", rel, 4, {NULL, 0, AXIS, DIDOI_ASPECTPOSITION});
    TRY(m, "an axis's velocity", rel, 4, {NULL, 0, AXIS, DIDOI_ASPECTVELOCITY});
    TRY(m, "a polled axis", rel, 4, {NULL, 0, AXIS, DIDOI_POLLED});

    puts("== the mouse: offsets and sizes");
    TRY(m, "two axes at one offset", rel, 8, {NULL, 0, AXIS, 0}, {NULL, 0, AXIS, 0});
    TRY(m, "a button inside an axis", rel, 8, {NULL, 0, AXIS, 0}, {NULL, 2, BUTTON, 0});
    TRY(m, "an axis at the end", rel, 8, {NULL, 4, AXIS, 0});
    TRY(m, "an axis after the end", rel, 8, {NULL, 8, AXIS, 0});
    TRY(m, "an axis across the end", rel, 8, {NULL, 6, AXIS, 0});
    TRY(m, "an axis at 1", rel, 8, {NULL, 1, AXIS, 0});
    TRY(m, "an axis at 2", rel, 8, {NULL, 2, AXIS, 0});
    TRY(m, "a button at the end", rel, 8, {NULL, 7, BUTTON, 0});
    TRY(m, "a button after the end", rel, 8, {NULL, 8, BUTTON, 0});
    TRY(m, "a missing optional axis after the end", rel, 8, {&GUID_RxAxis, 80, AXIS | OPT, 0});
    TRY(m, "5 bytes", rel, 5, {NULL, 0, AXIS, 0});
    TRY(m, "6 bytes", rel, 6, {NULL, 0, AXIS, 0});
    TRY(m, "0 bytes", rel, 0, {NULL, 0, AXIS, 0});
    TRY(m, "65536 bytes", rel, 65536, {NULL, 0, AXIS, 0});
    try(m, "no objects", rel, 4, 0, NULL);
    try(m, "no objects, 0 bytes", rel, 0, 0, NULL);
    try(m, "one object, null", rel, 4, 1, NULL);
    TRY(m, "flags 0", 0, 4, {NULL, 0, AXIS, 0});
    TRY(m, "flags 4", 4, 4, {NULL, 0, AXIS, 0});
    TRY(m, "flags 3", DIDF_ABSAXIS | DIDF_RELAXIS, 4, {NULL, 0, AXIS, 0});
}

static void keyboard(void)
{
    const GUID *k = &GUID_SysKeyboard;
    const DWORD rel = DIDF_RELAXIS;
    puts("== the keyboard");
    TRY(k, "three keys", rel, 4, {NULL, 0, BUTTON, 0}, {NULL, 1, BUTTON, 0}, {NULL, 2, BUTTON, 0});
    TRY(k, "A", rel, 4, {&GUID_Key, 0, DIDFT_BUTTON | 0x1E00, 0});
    TRY(k, "A, flags 0", 0, 4, {&GUID_Key, 0, DIDFT_BUTTON | 0x1E00, 0});
    TRY(k, "key 73, without a name", rel, 4, {&GUID_Key, 0, DIDFT_BUTTON | 0x7300, 0});
    TRY(k, "key 54, not there", rel, 4, {&GUID_Key, 0, DIDFT_BUTTON | 0x5400, 0});
    TRY(k, "key 0", rel, 4, {&GUID_Key, 0, DIDFT_BUTTON, 0});
    TRY(k, "an axis", rel, 4, {NULL, 0, AXIS, 0});
    TRY(k, "1 byte", rel, 1, {NULL, 0, BUTTON, 0});
}

static void errors(void)
{
    static const struct {
        DWORD size, object;
    } sizes[] = {{0, 24}, {24, 24}, {36, 24}, {32, 0}, {32, 16}, {32, 32}, {32, 24}};
    DIOBJECTDATAFORMAT one = {NULL, 0, AXIS, 0};
    IDirectInputDevice8A *d = dp_dev(di, &GUID_SysMouse);
    puts("== the structure");
    HR("null", IDirectInputDevice8_SetDataFormat(d, NULL));
    for (int i = 0; i < COUNT(sizes); i++) {
        DIDATAFORMAT f = {sizes[i].size, sizes[i].object, DIDF_RELAXIS, 4, 1, &one};
        HRESULT hr = IDirectInputDevice8_SetDataFormat(d, &f);
        printf("size %lu, objects of %lu: %08lx\n", (unsigned long)sizes[i].size, (unsigned long)sizes[i].object, (unsigned long)hr);
    }
    HR("Acquire", IDirectInputDevice8_Acquire(d));
    HR("acquired, a good format", IDirectInputDevice8_SetDataFormat(d, &c_dfDIMouse));
    HR("acquired, null", IDirectInputDevice8_SetDataFormat(d, NULL));
    HR("Unacquire", IDirectInputDevice8_Unacquire(d));
    HR("a good format", IDirectInputDevice8_SetDataFormat(d, &c_dfDIMouse));
    IDirectInputDevice8_Release(d);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    di = dp_a();
    dp_check_pc(di);
    standard();
    mouse();
    keyboard();
    errors();
    IDirectInput8_Release(di);
    return 0;
}
