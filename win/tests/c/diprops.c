/* DirectInput's properties of the system mouse and keyboard: every DIPROP_
   read for the device, for an axis, a button and a key, by offset and by
   ID, before and after a data format; the ones that can be set, and what
   Windows says for the others, also while the device is acquired; wrong
   headers; buffer sizes, axis modes and application data; and the keys'
   names and scan codes. */
// libs: dinput8 user32
#include "helpers/dinp.h"

#define COUNT(a) (int)(sizeof(a) / sizeof(a[0]))

enum { NUMBER, RANGE, TEXT, POINTER, PATH };

static const struct {
    const char *name;
    int id;
    int kind;
} props[] = {
    {"0", 0, NUMBER},
    {"BUFFERSIZE", 1, NUMBER},
    {"AXISMODE", 2, NUMBER},
    {"GRANULARITY", 3, NUMBER},
    {"RANGE", 4, RANGE},
    {"DEADZONE", 5, NUMBER},
    {"SATURATION", 6, NUMBER},
    {"FFGAIN", 7, NUMBER},
    {"FFLOAD", 8, NUMBER},
    {"AUTOCENTER", 9, NUMBER},
    {"CALIBRATIONMODE", 10, NUMBER},
    {"GUIDANDPATH", 12, PATH},
    {"INSTANCENAME", 13, TEXT},
    {"PRODUCTNAME", 14, TEXT},
    {"JOYSTICKID", 15, NUMBER},
    {"GETPORTDISPLAYNAME", 16, TEXT},
    {"PHYSICALRANGE", 18, RANGE},
    {"LOGICALRANGE", 19, RANGE},
    {"KEYNAME", 20, TEXT},
    {"APPDATA", 22, POINTER},
    {"SCANCODE", 23, NUMBER},
    {"VIDPID", 24, NUMBER},
    {"USERNAME", 25, TEXT},
    {"TYPENAME", 26, TEXT},
    {"27", 27, NUMBER},
};

/* MAKEDIPROP's number as the GUID reference the calls take. */
#define PROP(n) ((const GUID *)(ULONG_PTR)(n))

static union {
    DIPROPHEADER h;
    DIPROPDWORD number;
    DIPROPRANGE range;
    DIPROPSTRING text;
    DIPROPPOINTER pointer;
    DIPROPGUIDANDPATH path;
} u;

static void prepare(int kind, DWORD how, DWORD obj)
{
    static const DWORD size[] = {sizeof(DIPROPDWORD), sizeof(DIPROPRANGE), sizeof(DIPROPSTRING), sizeof(DIPROPPOINTER), sizeof(DIPROPGUIDANDPATH)};
    memset(&u, 0, sizeof u);
    u.h.dwSize = size[kind];
    u.h.dwHeaderSize = sizeof u.h;
    u.h.dwHow = how;
    u.h.dwObj = obj;
}

/* Reads every property; those with the most common answer are only
   counted. */
static void get_all(IDirectInputDevice8A *d, const char *what, DWORD how, DWORD obj)
{
    printf("-- get, %s\n", what);
    HRESULT common = 0;
    int counted = 0;
    for (int i = 0; i < COUNT(props); i++) {
        prepare(props[i].kind, how, obj);
        HRESULT hr = IDirectInputDevice8_GetProperty(d, PROP(props[i].id), &u.h);
        if (i == 0)
            common = hr;
        if (hr == common) {
            counted++;
            continue;
        }
        printf(" %s: %08lx", props[i].name, (unsigned long)hr);
        if (SUCCEEDED(hr)) {
            switch (props[i].kind) {
            case NUMBER: printf(" %lx", (unsigned long)u.number.dwData); break;
            case RANGE: printf(" %ld to %ld", (long)u.range.lMin, (long)u.range.lMax); break;
            case TEXT: printf(" '%ls'", u.text.wsz); break;
            case POINTER: printf(" %llx", (unsigned long long)u.pointer.uData); break;
            }
        }
        puts("");
    }
    printf(" %d others: %08lx\n", counted, (unsigned long)common);
}

/* Sets every property to something harmless. The names are left out:
   Windows would keep them in the registry for a device that has them. */
static void set_all(IDirectInputDevice8A *d, const char *what, DWORD how, DWORD obj)
{
    printf("-- set, %s\n", what);
    for (int i = 0; i < COUNT(props); i++) {
        if (props[i].id == 13 || props[i].id == 14 || props[i].id == 26)
            continue;
        prepare(props[i].kind, how, obj);
        if (props[i].kind == NUMBER)
            u.number.dwData = props[i].id == 1 ? 16 : 1;
        if (props[i].kind == RANGE) {
            u.range.lMin = -100;
            u.range.lMax = 100;
        }
        if (props[i].kind == POINTER)
            u.pointer.uData = 0x1234;
        HRESULT hr = IDirectInputDevice8_SetProperty(d, PROP(props[i].id), &u.h);
        printf(" %s: %08lx\n", props[i].name, (unsigned long)hr);
    }
}

static HRESULT set_number(IDirectInputDevice8A *d, int id, DWORD v)
{
    prepare(NUMBER, DIPH_DEVICE, 0);
    u.number.dwData = v;
    return IDirectInputDevice8_SetProperty(d, PROP(id), &u.h);
}

static void numbers(IDirectInputDevice8A *d, const char *name, int id, const DWORD *v, int n)
{
    for (int i = 0; i < n; i++) {
        HRESULT set = set_number(d, id, v[i]);
        prepare(NUMBER, DIPH_DEVICE, 0);
        HRESULT get = IDirectInputDevice8_GetProperty(d, PROP(id), &u.h);
        printf("%s %lx: set %08lx get %08lx %lx\n", name, (unsigned long)v[i], (unsigned long)set, (unsigned long)get, (unsigned long)u.number.dwData);
    }
}

static void headers(IDirectInputDevice8A *d)
{
    static const struct {
        DWORD size, header, obj, how;
    } h[] = {{0, 16, 0, 0}, {16, 16, 0, 0}, {24, 16, 0, 0}, {20, 0, 0, 0}, {20, 20, 0, 0}, {20, 16, 4, 0}, {20, 16, 0, 4}, {20, 16, 0, 0}};
    puts("-- headers");
    for (int i = 0; i < COUNT(h); i++) {
        memset(&u, 0, sizeof u);
        u.h.dwSize = h[i].size;
        u.h.dwHeaderSize = h[i].header;
        u.h.dwObj = h[i].obj;
        u.h.dwHow = h[i].how;
        HRESULT get = IDirectInputDevice8_GetProperty(d, DIPROP_BUFFERSIZE, &u.h);
        HRESULT set = IDirectInputDevice8_SetProperty(d, DIPROP_BUFFERSIZE, &u.h);
        printf(" size %lu header %lu object %lu how %lu: get %08lx set %08lx\n", (unsigned long)h[i].size, (unsigned long)h[i].header,
               (unsigned long)h[i].obj, (unsigned long)h[i].how, (unsigned long)get, (unsigned long)set);
    }
    HR(" get, null", IDirectInputDevice8_GetProperty(d, DIPROP_BUFFERSIZE, NULL));
    HR(" set, null", IDirectInputDevice8_SetProperty(d, DIPROP_BUFFERSIZE, NULL));
    prepare(NUMBER, DIPH_BYOFFSET, 0x1E);
    HR(" APPDATA with a number's size", IDirectInputDevice8_GetProperty(d, DIPROP_APPDATA, &u.h));
}

static void app_data(IDirectInputDevice8A *d, const DIDATAFORMAT *format, DWORD offset, DWORD id)
{
    puts("-- application data");
    prepare(POINTER, DIPH_BYOFFSET, offset);
    u.pointer.uData = 0xABCD;
    HR(" set by offset", IDirectInputDevice8_SetProperty(d, DIPROP_APPDATA, &u.h));
    prepare(POINTER, DIPH_BYID, id);
    HR(" get by ID", IDirectInputDevice8_GetProperty(d, DIPROP_APPDATA, &u.h));
    printf(" %llx\n", (unsigned long long)u.pointer.uData);
    HR(" the format again", IDirectInputDevice8_SetDataFormat(d, format));
    prepare(POINTER, DIPH_BYID, id);
    HR(" get by ID", IDirectInputDevice8_GetProperty(d, DIPROP_APPDATA, &u.h));
    printf(" %llx\n", (unsigned long long)u.pointer.uData);
}

static void keys(IDirectInputDevice8A *d)
{
    puts("-- names and scan codes");
    for (DWORD k = 0; k < 256; k++) {
        prepare(TEXT, DIPH_BYID, k << 8 | DIDFT_PSHBUTTON);
        HRESULT name = IDirectInputDevice8_GetProperty(d, DIPROP_KEYNAME, &u.h);
        char text[64] = "";
        if (SUCCEEDED(name))
            sprintf(text, "%.60ls", u.text.wsz);
        prepare(NUMBER, DIPH_BYID, k << 8 | DIDFT_PSHBUTTON);
        HRESULT scan = IDirectInputDevice8_GetProperty(d, DIPROP_SCANCODE, &u.h);
        if (SUCCEEDED(name) || SUCCEEDED(scan))
            printf(" %02lx: %08lx '%s' %08lx %lx\n", (unsigned long)k, (unsigned long)name, text, (unsigned long)scan, (unsigned long)u.number.dwData);
    }
}

int main(void)
{
    static const DWORD sizes[] = {1, 1023, 1025, 0x100000, 0xFFFFFFFF, 0};
    static const DWORD modes[] = {DIPROPAXISMODE_ABS, 2, DIPROPAXISMODE_REL, 0xFFFFFFFF};
    static const DWORD gains[] = {0, 10001, 10000};
    setvbuf(stdout, NULL, _IONBF, 0);
    IDirectInput8A *di = dp_a();
    dp_check_pc(di);
    for (int k = 0; k < 2; k++) {
        const GUID *g = k ? &GUID_SysKeyboard : &GUID_SysMouse;
        const DIDATAFORMAT *format = k ? &c_dfDIKeyboard : &c_dfDIMouse2;
        DWORD id = k ? 0x1E04 : 0x201, offset = k ? 0x1E : 8;
        printf("== %s\n", dp_guid(g));
        IDirectInputDevice8A *d = dp_dev(di, g);
        get_all(d, "the device, no format", DIPH_DEVICE, 0);
        get_all(d, "an object by ID, no format", DIPH_BYID, id);
        get_all(d, "an object by offset, no format", DIPH_BYOFFSET, offset);
        HR("SetDataFormat", IDirectInputDevice8_SetDataFormat(d, format));
        get_all(d, "the device", DIPH_DEVICE, 0);
        get_all(d, "an object by offset", DIPH_BYOFFSET, offset);
        get_all(d, "an object by ID", DIPH_BYID, id);
        get_all(d, "a button by ID", DIPH_BYID, 0x304);
        get_all(d, "no such object", DIPH_BYID, 0xFE01);
        get_all(d, "by usage", DIPH_BYUSAGE, DIMAKEUSAGEDWORD(1, 0x30));
        headers(d);
        set_all(d, "the device", DIPH_DEVICE, 0);
        set_all(d, "an object", DIPH_BYID, id);
        puts("-- values");
        numbers(d, "BUFFERSIZE", 1, sizes, COUNT(sizes));
        numbers(d, "AXISMODE", 2, modes, COUNT(modes));
        numbers(d, "FFGAIN", 7, gains, COUNT(gains));
        app_data(d, format, offset, id);
        HR("BUFFERSIZE 10", set_number(d, 1, 10));
        HR("Acquire", IDirectInputDevice8_Acquire(d));
        get_all(d, "the device, acquired", DIPH_DEVICE, 0);
        set_all(d, "the device, acquired", DIPH_DEVICE, 0);
        set_all(d, "an object, acquired", DIPH_BYID, id);
        HR("Unacquire", IDirectInputDevice8_Unacquire(d));
        if (k)
            keys(d);
        IDirectInputDevice8_Release(d);
    }
    IDirectInput8_Release(di);
    return 0;
}
