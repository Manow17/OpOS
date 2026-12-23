/* DirectInput's objects: DirectInput8Create with every kind of version,
   instance, interface and outer; the interfaces of the DirectInput object
   and of a device, their identity and their shared reference count;
   Initialize again; that a device does not keep the DirectInput object;
   the class objects and DllCanUnloadNow; and the object and device that
   CoCreateInstance gives, before and after Initialize. */
// libs: dinput8 ole32 user32
#define COBJMACROS
#include "helpers/dinp.h"
#include <objbase.h>

#define COUNT(a) (int)(sizeof(a) / sizeof(a[0]))
#define UNTOUCHED ((void *)1)

static HINSTANCE me;

static const struct {
    const char *name;
    const GUID *iid;
} iids[] = {
    {"IUnknown", &IID_IUnknown},
    {"IDirectInput8A", &IID_IDirectInput8A},
    {"IDirectInput8W", &IID_IDirectInput8W},
    {"IDirectInputA", &IID_IDirectInputA},
    {"IDirectInputW", &IID_IDirectInputW},
    {"IDirectInput2A", &IID_IDirectInput2A},
    {"IDirectInput7W", &IID_IDirectInput7W},
    {"IDirectInputDevice8A", &IID_IDirectInputDevice8A},
    {"IDirectInputDevice8W", &IID_IDirectInputDevice8W},
    {"IDirectInputDeviceA", &IID_IDirectInputDeviceA},
    {"IDirectInputDevice2A", &IID_IDirectInputDevice2A},
    {"IDirectInputDevice7W", &IID_IDirectInputDevice7W},
    {"IDirectInputEffect", &IID_IDirectInputEffect},
    {"IClassFactory", &IID_IClassFactory},
};

static const char *out(void *p)
{
    return p == NULL ? "null" : p == UNTOUCHED ? "untouched" : "an object";
}

static unsigned long refs(void *p)
{
    IUnknown *u = p;
    IUnknown_AddRef(u);
    return IUnknown_Release(u);
}

static void drop(void *p)
{
    if (p != NULL && p != UNTOUCHED)
        IUnknown_Release((IUnknown *)p);
}

static void create(const char *what, HINSTANCE h, DWORD version, const GUID *iid, IUnknown *outer)
{
    void *p = UNTOUCHED;
    HRESULT hr = DirectInput8Create(h, version, iid, &p, outer);
    printf("%s: %08lx %s\n", what, (unsigned long)hr, out(p));
    drop(p);
}

/* Asks `p` for each interface and prints which pointer it is. */
static void ask(void *p, void *a, void *w)
{
    for (int i = 0; i < COUNT(iids); i++) {
        void *q = UNTOUCHED;
        HRESULT hr = IUnknown_QueryInterface((IUnknown *)p, iids[i].iid, &q);
        printf("  %s: %08lx %s\n", iids[i].name, (unsigned long)hr, q == a ? "the A pointer" : q == w ? "the W pointer" : out(q));
        drop(q);
    }
    HR("  null out", IUnknown_QueryInterface((IUnknown *)p, &IID_IUnknown, NULL));
}

static void creating(void)
{
    static const DWORD versions[] = {0, 1, 0x0300, 0x0500, 0x0700, 0x07FF, 0x0800, 0x0801, 0x0900, 0xFFFFFFFF};
    char what[40];
    puts("== DirectInput8Create");
    for (int i = 0; i < COUNT(versions); i++) {
        sprintf(what, "version %lx", (unsigned long)versions[i]);
        create(what, me, versions[i], &IID_IDirectInput8A, NULL);
    }
    for (int i = 0; i < COUNT(iids); i++)
        create(iids[i].name, me, 0x0800, iids[i].iid, NULL);
    create("null instance", NULL, 0x0800, &IID_IDirectInput8A, NULL);
    create("null instance, old version", NULL, 0x0700, &IID_IDirectInput8A, NULL);
    create("not a module", (HINSTANCE)0x12345678, 0x0800, &IID_IDirectInput8A, NULL);
    create("another module", GetModuleHandleA("kernel32"), 0x0800, &IID_IDirectInput8A, NULL);
    HR("null out", DirectInput8Create(me, 0x0800, &IID_IDirectInput8A, NULL, NULL));
    HR("null out, old version", DirectInput8Create(me, 0x0700, &IID_IDirectInput8A, NULL, NULL));
    IDirectInput8A *outer = dp_a();
    create("an outer, IUnknown", me, 0x0800, &IID_IUnknown, (IUnknown *)outer);
    create("an outer, 8A", me, 0x0800, &IID_IDirectInput8A, (IUnknown *)outer);
    create("an outer, old version", me, 0x0700, &IID_IUnknown, (IUnknown *)outer);
    printf("the outer's count: %lu\n", refs(outer));
    IDirectInput8_Release(outer);
}

static void identity(void)
{
    puts("== the object's interfaces");
    IDirectInput8A *a = dp_a(), *other = dp_a();
    IDirectInput8W *w = NULL;
    printf("two creates, one object: %d\n", a == other);
    IDirectInput8_Release(other);
    printf("count %lu\n", refs(a));
    HR("A to W", IDirectInput8_QueryInterface(a, &IID_IDirectInput8W, (void **)&w));
    printf("the same pointer: %d, counts %lu %lu\n", (void *)a == (void *)w, refs(a), refs(w));
    puts("from A");
    ask(a, a, w);
    puts("from W");
    ask(w, a, w);
    printf("release W: %lu\n", (unsigned long)IDirectInput8_Release(w));

    puts("== Initialize again");
    HR("0x800", IDirectInput8_Initialize(a, me, 0x0800));
    HR("0x700", IDirectInput8_Initialize(a, me, 0x0700));
    HR("0x900", IDirectInput8_Initialize(a, me, 0x0900));
    HR("null instance", IDirectInput8_Initialize(a, NULL, 0x0800));
    HR("still works", IDirectInput8_GetDeviceStatus(a, &GUID_SysMouse));

    puts("== a device's interfaces");
    IDirectInputDevice8A *d = dp_dev(a, &GUID_SysKeyboard);
    IDirectInputDevice8W *dw = NULL;
    printf("counts: DirectInput %lu, device %lu\n", refs(a), refs(d));
    printf("release DirectInput: %lu\n", (unsigned long)IDirectInput8_Release(a));
    DIDEVCAPS c = {sizeof c};
    HR("the device without it", IDirectInputDevice8_GetCapabilities(d, &c));
    HR("A to W", IDirectInputDevice8_QueryInterface(d, &IID_IDirectInputDevice8W, (void **)&dw));
    printf("the same pointer: %d, counts %lu %lu\n", (void *)d == (void *)dw, refs(d), refs(dw));
    puts("from A");
    ask(d, d, dw);
    puts("from W");
    ask(dw, d, dw);
    printf("release W: %lu, A: ", (unsigned long)IDirectInputDevice8_Release(dw));
    printf("%lu\n", (unsigned long)IDirectInputDevice8_Release(d));
}

static void device_again(void)
{
    puts("== a device's Initialize again");
    IDirectInput8A *a = dp_a();
    IDirectInputDevice8A *d = dp_dev(a, &GUID_SysKeyboard);
    HR("the same device", IDirectInputDevice8_Initialize(d, me, 0x0800, &GUID_SysKeyboard));
    HR("old version", IDirectInputDevice8_Initialize(d, me, 0x0700, &GUID_SysKeyboard));
    HR("null guid", IDirectInputDevice8_Initialize(d, me, 0x0800, NULL));
    HR("unknown guid", IDirectInputDevice8_Initialize(d, me, 0x0800, &IID_IUnknown));
    HR("null instance", IDirectInputDevice8_Initialize(d, NULL, 0x0800, &GUID_SysKeyboard));
    HR("the mouse", IDirectInputDevice8_Initialize(d, me, 0x0800, &GUID_SysMouse));
    DIDEVICEINSTANCEA i = {sizeof i};
    HR("GetDeviceInfo", IDirectInputDevice8_GetDeviceInfo(d, &i));
    printf("it is now %s\n", dp_guid(&i.guidInstance));
    IDirectInputDevice8_Release(d);
    IDirectInput8_Release(a);
}

typedef HRESULT(WINAPI *CanUnload)(void);
typedef HRESULT(WINAPI *GetClass)(REFCLSID, REFIID, void **);

static void classes(void)
{
    static const struct {
        const char *name;
        const GUID *clsid;
    } cls[] = {
        {"DirectInput8", &CLSID_DirectInput8},
        {"DirectInputDevice8", &CLSID_DirectInputDevice8},
        {"DirectInput", &CLSID_DirectInput},
        {"DirectInputDevice", &CLSID_DirectInputDevice},
        {"an unknown class", &IID_IUnknown},
    };
    HMODULE dll = GetModuleHandleA("dinput8.dll");
    GetClass get = (GetClass)(void *)GetProcAddress(dll, "DllGetClassObject");
    puts("== DllGetClassObject");
    for (int i = 0; i < COUNT(cls); i++) {
        void *p = UNTOUCHED;
        HRESULT hr = get(cls[i].clsid, &IID_IClassFactory, &p);
        printf("%s: %08lx %s\n", cls[i].name, (unsigned long)hr, out(p));
        drop(p);
    }
    void *p = UNTOUCHED;
    HRESULT hr = get(&CLSID_DirectInput8, &IID_IDirectInput8A, &p);
    printf("asked for IDirectInput8A: %08lx %s\n", (unsigned long)hr, out(p));
    HR("null out", get(&CLSID_DirectInput8, &IID_IClassFactory, NULL));

    IClassFactory *f = NULL;
    IUnknown *u = NULL;
    HR("the factory", get(&CLSID_DirectInput8, &IID_IClassFactory, (void **)&f));
    HR("its IUnknown", IClassFactory_QueryInterface(f, &IID_IUnknown, (void **)&u));
    printf("the same pointer: %d\n", (void *)f == (void *)u);
    IUnknown_Release(u);
    HR("LockServer on", IClassFactory_LockServer(f, TRUE));
    HR("LockServer off", IClassFactory_LockServer(f, FALSE));
    p = UNTOUCHED;
    hr = IClassFactory_CreateInstance(f, NULL, &IID_IDirectInput8W, &p);
    printf("CreateInstance W: %08lx %s\n", (unsigned long)hr, out(p));
    IDirectInput8A *outer = dp_a();
    void *q = UNTOUCHED;
    hr = IClassFactory_CreateInstance(f, (IUnknown *)outer, &IID_IDirectInput8A, &q);
    printf("CreateInstance with an outer: %08lx %s\n", (unsigned long)hr, out(q));
    IDirectInput8_Release(outer);
    drop(p);
    q = UNTOUCHED;
    hr = IClassFactory_CreateInstance(f, NULL, &IID_IDirectInputDevice8A, &q);
    printf("CreateInstance of a device's interface: %08lx %s\n", (unsigned long)hr, out(q));
    IClassFactory_Release(f);
}

static void unloading(void)
{
    CanUnload can = (CanUnload)(void *)GetProcAddress(GetModuleHandleA("dinput8.dll"), "DllCanUnloadNow");
    puts("== DllCanUnloadNow");
    HR("at the start", can());
    IDirectInput8A *a = dp_a();
    HR("with an object", can());
    IDirectInputDevice8A *d = dp_dev(a, &GUID_SysMouse);
    IDirectInput8_Release(a);
    HR("with a device", can());
    IDirectInputDevice8_Release(d);
    HR("with nothing", can());
}

static BOOL CALLBACK never(LPCDIDEVICEINSTANCEA i, void *p)
{
    (void)i;
    (void)p;
    puts("called");
    return DIENUM_STOP;
}

static BOOL CALLBACK never_object(LPCDIDEVICEOBJECTINSTANCEA i, void *p)
{
    (void)i;
    (void)p;
    puts("called");
    return DIENUM_STOP;
}

static void uninitialised(void)
{
    puts("== CoCreateInstance, before Initialize");
    CoInitialize(NULL);
    IDirectInput8A *a = NULL;
    HR("CoCreateInstance", CoCreateInstance(&CLSID_DirectInput8, NULL, CLSCTX_INPROC_SERVER, &IID_IDirectInput8A, (void **)&a));
    if (a == NULL)
        return;
    IDirectInputDevice8A *d = UNTOUCHED;
    HRESULT hr = IDirectInput8_CreateDevice(a, &GUID_SysKeyboard, &d, NULL);
    printf("CreateDevice: %08lx %s\n", (unsigned long)hr, out(d));
    HR("CreateDevice, null out", IDirectInput8_CreateDevice(a, &GUID_SysKeyboard, NULL, NULL));
    HR("EnumDevices", IDirectInput8_EnumDevices(a, DI8DEVCLASS_ALL, never, NULL, 0));
    HR("EnumDevices, null callback", IDirectInput8_EnumDevices(a, DI8DEVCLASS_ALL, NULL, NULL, 0));
    HR("GetDeviceStatus", IDirectInput8_GetDeviceStatus(a, &GUID_SysKeyboard));
    HR("GetDeviceStatus, null", IDirectInput8_GetDeviceStatus(a, NULL));
    HR("Initialize 0x700", IDirectInput8_Initialize(a, me, 0x0700));
    HR("Initialize 0x900", IDirectInput8_Initialize(a, me, 0x0900));
    HR("Initialize, null instance", IDirectInput8_Initialize(a, NULL, 0x0800));
    HR("GetDeviceStatus", IDirectInput8_GetDeviceStatus(a, &GUID_SysKeyboard));
    HR("Initialize 0x800", IDirectInput8_Initialize(a, me, 0x0800));
    HR("GetDeviceStatus", IDirectInput8_GetDeviceStatus(a, &GUID_SysKeyboard));
    printf("release: %lu\n", (unsigned long)IDirectInput8_Release(a));

    d = NULL;
    HR("CoCreateInstance of a device", CoCreateInstance(&CLSID_DirectInputDevice8, NULL, CLSCTX_INPROC_SERVER, &IID_IDirectInputDevice8A, (void **)&d));
    if (d == NULL)
        return;
    DIDEVCAPS c = {sizeof c};
    DIDEVICEINSTANCEA i = {sizeof i};
    DIPROPDWORD p = {{sizeof p, sizeof(DIPROPHEADER), 0, DIPH_DEVICE}, 0};
    BYTE state[256];
    DWORD n = 1;
    HR("GetCapabilities", IDirectInputDevice8_GetCapabilities(d, &c));
    HR("GetDeviceInfo", IDirectInputDevice8_GetDeviceInfo(d, &i));
    HR("GetProperty", IDirectInputDevice8_GetProperty(d, DIPROP_BUFFERSIZE, &p.diph));
    HR("SetProperty", IDirectInputDevice8_SetProperty(d, DIPROP_BUFFERSIZE, &p.diph));
    HR("SetDataFormat", IDirectInputDevice8_SetDataFormat(d, &c_dfDIKeyboard));
    HR("SetCooperativeLevel", IDirectInputDevice8_SetCooperativeLevel(d, NULL, DISCL_BACKGROUND | DISCL_NONEXCLUSIVE));
    HR("SetEventNotification", IDirectInputDevice8_SetEventNotification(d, NULL));
    HR("EnumObjects", IDirectInputDevice8_EnumObjects(d, never_object, NULL, DIDFT_ALL));
    HR("Acquire", IDirectInputDevice8_Acquire(d));
    HR("Unacquire", IDirectInputDevice8_Unacquire(d));
    HR("GetDeviceState", IDirectInputDevice8_GetDeviceState(d, sizeof state, state));
    HR("GetDeviceData", IDirectInputDevice8_GetDeviceData(d, sizeof(DIDEVICEOBJECTDATA), NULL, &n, 0));
    HR("Poll", IDirectInputDevice8_Poll(d));
    HR("Initialize 0x700", IDirectInputDevice8_Initialize(d, me, 0x0700, &GUID_SysKeyboard));
    HR("GetCapabilities", IDirectInputDevice8_GetCapabilities(d, &c));
    HR("Initialize 0x800", IDirectInputDevice8_Initialize(d, me, 0x0800, &GUID_SysKeyboard));
    HR("GetCapabilities", IDirectInputDevice8_GetCapabilities(d, &c));
    printf("release: %lu\n", (unsigned long)IDirectInputDevice8_Release(d));
    CoUninitialize();
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    me = GetModuleHandleA(NULL);
    unloading();
    creating();
    identity();
    classes();
    device_again();
    uninitialised();
    return 0;
}
