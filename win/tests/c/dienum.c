/* DirectInput's system mouse and keyboard: EnumDevices by class and flags,
   their instances in both character sets, GetDeviceStatus and the other
   calls that take a device's GUID, CreateDevice and the aliases,
   GetCapabilities and GetDeviceInfo with every size, and all their
   objects: EnumObjects with each filter, GetObjectInfo by offset and ID
   before and after a data format.

   A PC's other HID devices are not printed (Windows lists them all). A
   mouse with fewer buttons, another keyboard layout or a game controller
   makes the run on Windows one that is not compared. */
// libs: dinput8 user32
#include "helpers/dinp.h"

#define COUNT(a) (int)(sizeof(a) / sizeof(a[0]))

static const GUID zeros;
static const GUID *const both[] = {&GUID_SysMouse, &GUID_SysKeyboard};

static int is_ours(const GUID *product)
{
    return IsEqualGUID(product, &GUID_SysMouse) || IsEqualGUID(product, &GUID_SysKeyboard);
}

static void show(const DIDEVICEINSTANCEA *i)
{
    printf("  %s of %s, size %lu type %08lx '%s' '%s' driver %s usage %x:%x\n", dp_guid(&i->guidInstance), dp_guid(&i->guidProduct),
           (unsigned long)i->dwSize, (unsigned long)i->dwDevType, i->tszInstanceName, i->tszProductName, dp_guid(&i->guidFFDriver), i->wUsagePage,
           i->wUsage);
}

static void show_w(const DIDEVICEINSTANCEW *i)
{
    printf("  %s of %s, size %lu type %08lx '%ls' '%ls' driver %s usage %x:%x\n", dp_guid(&i->guidInstance), dp_guid(&i->guidProduct),
           (unsigned long)i->dwSize, (unsigned long)i->dwDevType, i->tszInstanceName, i->tszProductName, dp_guid(&i->guidFFDriver), i->wUsagePage,
           i->wUsage);
}

static BOOL CALLBACK each(LPCDIDEVICEINSTANCEA i, void *ref)
{
    if (is_ours(&i->guidProduct)) {
        ++*(int *)ref;
        show(i);
    }
    return DIENUM_CONTINUE;
}

static BOOL CALLBACK each_w(LPCDIDEVICEINSTANCEW i, void *ref)
{
    if (is_ours(&i->guidProduct)) {
        ++*(int *)ref;
        show_w(i);
    }
    return DIENUM_CONTINUE;
}

static BOOL CALLBACK count_to(LPCDIDEVICEINSTANCEA i, void *ref)
{
    (void)i;
    return --*(int *)ref != 0 ? 2 : DIENUM_STOP;
}

static void devices(IDirectInput8A *di)
{
    static const DWORD classes[] = {DI8DEVCLASS_ALL, DI8DEVCLASS_DEVICE, DI8DEVCLASS_POINTER, DI8DEVCLASS_KEYBOARD, DI8DEVCLASS_GAMECTRL, 5, 0x10,
                                    DI8DEVTYPE_MOUSE, DI8DEVTYPE_KEYBOARD, DI8DEVTYPE_JOYSTICK, DI8DEVTYPE_GAMEPAD, 0x1D, 0x100, 0x112, 0xFFFFFFFF};
    static const DWORD flags[] = {DIEDFL_ALLDEVICES, DIEDFL_FORCEFEEDBACK, DIEDFL_ATTACHEDONLY | DIEDFL_FORCEFEEDBACK, DIEDFL_INCLUDEALIASES,
                                  DIEDFL_INCLUDEPHANTOMS, DIEDFL_INCLUDEHIDDEN, 2, 0x200, 0x80000, 0x80000000};
    int n;
    puts("== EnumDevices, by class");
    for (int i = 0; i < COUNT(classes); i++) {
        n = 0;
        printf("class %lx\n", (unsigned long)classes[i]);
        HR(" gives", IDirectInput8_EnumDevices(di, classes[i], each, &n, DIEDFL_ATTACHEDONLY));
        printf("  %d\n", n);
    }
    puts("== by flags");
    for (int i = 0; i < COUNT(flags); i++) {
        n = 0;
        printf("flags %lx\n", (unsigned long)flags[i]);
        HR(" gives", IDirectInput8_EnumDevices(di, DI8DEVCLASS_ALL, each, &n, flags[i]));
        printf("  %d\n", n);
    }
    HR("null callback", IDirectInput8_EnumDevices(di, DI8DEVCLASS_ALL, NULL, NULL, 0));
    n = 1;
    HR("stopped at the first", IDirectInput8_EnumDevices(di, DI8DEVCLASS_ALL, count_to, &n, 0));
    printf("left %d\n", n);
    n = 2;
    HR("stopped at the second, 2 goes on", IDirectInput8_EnumDevices(di, DI8DEVCLASS_ALL, count_to, &n, 0));
    printf("left %d\n", n);
    puts("== in UTF-16");
    IDirectInput8W *w = dp_w();
    n = 0;
    HR(" gives", IDirectInput8_EnumDevices(w, DI8DEVCLASS_ALL, each_w, &n, DIEDFL_ATTACHEDONLY));
    IDirectInput8_Release(w);
}

static void by_guid(IDirectInput8A *di)
{
    static const GUID *const guids[] = {&GUID_SysKeyboard, &GUID_SysMouse, &GUID_SysKeyboardEm, &GUID_SysKeyboardEm2, &GUID_SysMouseEm,
                                        &GUID_SysMouseEm2, &GUID_Joystick, &GUID_XAxis, &zeros};
    puts("== by GUID");
    for (int i = 0; i < COUNT(guids); i++) {
        IDirectInputDevice8A *d = (IDirectInputDevice8A *)1;
        HRESULT status = IDirectInput8_GetDeviceStatus(di, guids[i]);
        HRESULT hr = IDirectInput8_CreateDevice(di, guids[i], &d, NULL);
        printf("%s: status %08lx, CreateDevice %08lx %s\n", dp_guid(guids[i]), (unsigned long)status, (unsigned long)hr, d ? "a device" : "null");
        if (FAILED(hr))
            continue;
        DIDEVICEINSTANCEA in = {sizeof in};
        DIDEVCAPS c = {sizeof c};
        HR(" GetDeviceInfo", IDirectInputDevice8_GetDeviceInfo(d, &in));
        show(&in);
        HR(" GetCapabilities", IDirectInputDevice8_GetCapabilities(d, &c));
        printf("  flags %lx type %lx axes %lu buttons %lu povs %lu, %lu %lu %lx %lx %lx\n", (unsigned long)c.dwFlags, (unsigned long)c.dwDevType,
               (unsigned long)c.dwAxes, (unsigned long)c.dwButtons, (unsigned long)c.dwPOVs, (unsigned long)c.dwFFSamplePeriod,
               (unsigned long)c.dwFFMinTimeResolution, (unsigned long)c.dwFirmwareRevision, (unsigned long)c.dwHardwareRevision,
               (unsigned long)c.dwFFDriverVersion);
        IDirectInputDevice8_Release(d);
    }
    IDirectInputDevice8A *d = NULL;
    GUID g = zeros;
    HR("GetDeviceStatus, null", IDirectInput8_GetDeviceStatus(di, NULL));
    HR("CreateDevice, null guid", IDirectInput8_CreateDevice(di, NULL, &d, NULL));
    HR("CreateDevice, null out", IDirectInput8_CreateDevice(di, &GUID_SysKeyboard, NULL, NULL));
    HR("CreateDevice with an outer", IDirectInput8_CreateDevice(di, &GUID_SysKeyboard, &d, (IUnknown *)di));
    if (d)
        IDirectInputDevice8_Release(d);
    HR("FindDevice", IDirectInput8_FindDevice(di, &GUID_SysKeyboard, "Keyboard", &g));
    printf(" %s\n", dp_guid(&g));
    HR("FindDevice, null class", IDirectInput8_FindDevice(di, NULL, "Keyboard", &g));
    HR("FindDevice, null name", IDirectInput8_FindDevice(di, &GUID_SysKeyboard, NULL, &g));
    HR("FindDevice, null out", IDirectInput8_FindDevice(di, &GUID_SysKeyboard, "Keyboard", NULL));
    HR("RunControlPanel, flags", IDirectInput8_RunControlPanel(di, NULL, 1));
    HR("RunControlPanel, no window", IDirectInput8_RunControlPanel(di, (HWND)0x12345678, 0));
    HR("ConfigureDevices, null", IDirectInput8_ConfigureDevices(di, NULL, NULL, 0, NULL));
    HR("EnumDevicesBySemantics, null", IDirectInput8_EnumDevicesBySemantics(di, NULL, NULL, NULL, NULL, 0));
}

static void sizes(IDirectInputDevice8A *d)
{
    static const DWORD infos[] = {0, sizeof(DIDEVICEINSTANCE_DX3A), sizeof(DIDEVICEINSTANCEA), sizeof(DIDEVICEINSTANCEA) + 4, sizeof(DIDEVICEINSTANCEW)};
    static const DWORD caps[] = {0, 4, sizeof(DIDEVCAPS_DX3), sizeof(DIDEVCAPS), sizeof(DIDEVCAPS) + 4};
    union {
        DIDEVICEINSTANCEA a;
        DIDEVICEINSTANCEW w;
    } i;
    DIDEVCAPS c;
    for (int n = 0; n < COUNT(infos); n++) {
        memset(&i, 0xAA, sizeof i);
        i.a.dwSize = infos[n];
        HRESULT hr = IDirectInputDevice8_GetDeviceInfo(d, &i.a);
        printf("GetDeviceInfo, size %lu: %08lx type %lx usage %x\n", (unsigned long)infos[n], (unsigned long)hr, (unsigned long)i.a.dwDevType,
               i.a.wUsagePage);
    }
    HR("GetDeviceInfo, null", IDirectInputDevice8_GetDeviceInfo(d, NULL));
    for (int n = 0; n < COUNT(caps); n++) {
        memset(&c, 0xAA, sizeof c);
        c.dwSize = caps[n];
        HRESULT hr = IDirectInputDevice8_GetCapabilities(d, &c);
        printf("GetCapabilities, size %lu: %08lx flags %lx povs %lx period %lx\n", (unsigned long)caps[n], (unsigned long)hr, (unsigned long)c.dwFlags,
               (unsigned long)c.dwPOVs, (unsigned long)c.dwFFSamplePeriod);
    }
    HR("GetCapabilities, null", IDirectInputDevice8_GetCapabilities(d, NULL));
}

static void show_object(const DIDEVICEOBJECTINSTANCEA *o)
{
    printf("  %s offset %lx type %lx flags %lx '%s'", dp_guid(&o->guidType), (unsigned long)o->dwOfs, (unsigned long)o->dwType, (unsigned long)o->dwFlags,
           o->tszName);
    if (o->dwFFMaxForce || o->dwFFForceResolution || o->wCollectionNumber || o->wDesignatorIndex || o->wUsagePage || o->wUsage || o->dwDimension ||
        o->wExponent || o->wReportId)
        printf(" and more: %lu %lu %u %u %x:%x %lx %x %u", (unsigned long)o->dwFFMaxForce, (unsigned long)o->dwFFForceResolution, o->wCollectionNumber,
               o->wDesignatorIndex, o->wUsagePage, o->wUsage, (unsigned long)o->dwDimension, o->wExponent, o->wReportId);
    puts("");
}

static BOOL CALLBACK object(LPCDIDEVICEOBJECTINSTANCEA o, void *ref)
{
    ++*(int *)ref;
    show_object(o);
    return DIENUM_CONTINUE;
}

static BOOL CALLBACK object_w(LPCDIDEVICEOBJECTINSTANCEW o, void *ref)
{
    if (++*(int *)ref <= 4)
        printf("  size %lu %s offset %lx type %lx '%ls'\n", (unsigned long)o->dwSize, dp_guid(&o->guidType), (unsigned long)o->dwOfs,
               (unsigned long)o->dwType, o->tszName);
    return DIENUM_CONTINUE;
}

static BOOL CALLBACK object_count(LPCDIDEVICEOBJECTINSTANCEA o, void *ref)
{
    (void)o;
    ++*(int *)ref;
    return DIENUM_CONTINUE;
}

static BOOL CALLBACK object_stop(LPCDIDEVICEOBJECTINSTANCEA o, void *ref)
{
    (void)o;
    ++*(int *)ref;
    return DIENUM_STOP;
}

static void info(IDirectInputDevice8A *d, const char *how, DWORD obj, DWORD by)
{
    DIDEVICEOBJECTINSTANCEA o = {sizeof o};
    HRESULT hr = IDirectInputDevice8_GetObjectInfo(d, &o, obj, by);
    printf("%s %lx: %08lx", how, (unsigned long)obj, (unsigned long)hr);
    if (SUCCEEDED(hr))
        show_object(&o);
    else
        puts("");
}

static void objects(IDirectInputDevice8A *d, int keyboard)
{
    static const DWORD filters[] = {DIDFT_RELAXIS, DIDFT_ABSAXIS, DIDFT_AXIS, DIDFT_PSHBUTTON, DIDFT_TGLBUTTON, DIDFT_BUTTON, DIDFT_POV,
                                    DIDFT_COLLECTION, DIDFT_NODATA, 0x20, 0x104, DIDFT_NOCOLLECTION | DIDFT_BUTTON, DIDFT_FFACTUATOR,
                                    DIDFT_FFEFFECTTRIGGER, DIDFT_OUTPUT, 0x20000000, 0x40000000, 0x80000000};
    static const DWORD offsets[] = {0, 2, 4, 8, 0xC, 0x13, 0x14, 0x1E, 0x9C, 0xFF, 0x100};
    static const DWORD ids[] = {0, 1, 0x101, 0x201, 0x301, 0x102, 0x103, 0x304, 0x308, 0x30C, 0xA04, 0xB04, 0x1E04, 0x5404, 0x7304, 0x9C04, 0xFF04, 0xFFFF04, 0x1000304};
    int n = 0;
    HR("EnumObjects", IDirectInputDevice8_EnumObjects(d, object, &n, DIDFT_ALL));
    printf("%d objects\n", n);
    IDirectInputDevice8W *w = NULL;
    IDirectInputDevice8_QueryInterface(d, &IID_IDirectInputDevice8W, (void **)&w);
    n = 0;
    HR("in UTF-16", IDirectInputDevice8_EnumObjects(w, object_w, &n, DIDFT_ALL));
    IDirectInputDevice8_Release(w);
    for (int i = 0; i < COUNT(filters); i++) {
        n = 0;
        HRESULT hr = IDirectInputDevice8_EnumObjects(d, object_count, &n, filters[i]);
        printf("filter %lx: %08lx %d\n", (unsigned long)filters[i], (unsigned long)hr, n);
    }
    n = 0;
    HR("stopped", IDirectInputDevice8_EnumObjects(d, object_stop, &n, DIDFT_ALL));
    printf("%d object\n", n);
    HR("null callback", IDirectInputDevice8_EnumObjects(d, NULL, NULL, DIDFT_ALL));

    puts("-- GetObjectInfo before a data format");
    info(d, "offset", keyboard ? 0x1E : 0, DIPH_BYOFFSET);
    for (int i = 0; i < COUNT(ids); i++)
        info(d, "ID", ids[i], DIPH_BYID);
    HR("SetDataFormat", IDirectInputDevice8_SetDataFormat(d, keyboard ? &c_dfDIKeyboard : &c_dfDIMouse2));
    for (int i = 0; i < COUNT(offsets); i++)
        info(d, "offset", offsets[i], DIPH_BYOFFSET);
    DIOBJECTDATAFORMAT of[2] = {{NULL, 0, DIDFT_ANYINSTANCE | DIDFT_BUTTON, 0}, {NULL, 7, DIDFT_ANYINSTANCE | DIDFT_BUTTON, 0}};
    DIDATAFORMAT f = {sizeof f, sizeof of[0], DIDF_RELAXIS, 8, 2, of};
    HR("SetDataFormat, its own", IDirectInputDevice8_SetDataFormat(d, &f));
    info(d, "offset", 0, DIPH_BYOFFSET);
    info(d, "offset", 7, DIPH_BYOFFSET);
    info(d, "offset", 0xC, DIPH_BYOFFSET);
    info(d, "usage", DIMAKEUSAGEDWORD(1, 0x30), DIPH_BYUSAGE);
    info(d, "device", 0, DIPH_DEVICE);
    info(d, "how 4", 0, 4);
    static const DWORD sz[] = {0, sizeof(DIDEVICEOBJECTINSTANCE_DX3A), sizeof(DIDEVICEOBJECTINSTANCEA), sizeof(DIDEVICEOBJECTINSTANCEA) + 4};
    for (int i = 0; i < COUNT(sz); i++) {
        DIDEVICEOBJECTINSTANCEA o;
        memset(&o, 0xAA, sizeof o);
        o.dwSize = sz[i];
        HRESULT hr = IDirectInputDevice8_GetObjectInfo(d, &o, 0x304, DIPH_BYID);
        printf("size %lu: %08lx offset %lx force %lx usage %x\n", (unsigned long)sz[i], (unsigned long)hr, (unsigned long)o.dwOfs,
               (unsigned long)o.dwFFMaxForce, o.wUsagePage);
    }
    HR("null", IDirectInputDevice8_GetObjectInfo(d, NULL, 0, DIPH_BYOFFSET));
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    IDirectInput8A *di = dp_a();
    dp_check_pc(di);
    devices(di);
    by_guid(di);
    for (int k = 0; k < 2; k++) {
        printf("== %s\n", dp_guid(both[k]));
        IDirectInputDevice8A *d = dp_dev(di, both[k]);
        sizes(d);
        objects(d, k);
        IDirectInputDevice8_Release(d);
    }
    IDirectInput8_Release(di);
    return 0;
}
