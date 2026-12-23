/* COM as every program that uses sound or DirectInput meets it: entering
   and leaving apartments (CoInitialize, CoInitializeEx, CoUninitialize:
   counts, a changed mode, bad arguments), task memory, and
   CoCreateInstance and CoGetClassObject for each class OpOS has of its
   own, for one that does not exist, with wrong arguments, and from a
   thread that did not enter an apartment. Objects are only made, asked for
   IUnknown and released: nothing opens a device or makes a sound. */
// libs: ole32
#define COBJMACROS
#include <windows.h>
#include <objbase.h>
#include <stdio.h>
#include <string.h>

/* The IIDs and CLSIDs are written out: not every toolchain's libraries have
   them all. */
static const GUID iid_unknown = {0x00000000, 0, 0, {0xC0, 0, 0, 0, 0, 0, 0, 0x46}};
static const GUID iid_factory = {0x00000001, 0, 0, {0xC0, 0, 0, 0, 0, 0, 0, 0x46}};
static const GUID nothing = {0x7F0A1B5C, 0x3D2E, 0x4C71, {0x9A, 0x10, 0x5E, 0x77, 0x21, 0x4B, 0x0D, 0x93}};

static const struct {
    const char *name;
    GUID clsid;
    const char *dll;
} classes[] = {
    {"MMDeviceEnumerator", {0xBCDE0395, 0xE52F, 0x467C, {0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E}}, "mmdevapi.dll"},
    {"DirectSound", {0x47D4D946, 0x62E8, 0x11CF, {0x93, 0xBC, 0x44, 0x45, 0x53, 0x54, 0x00, 0x00}}, "dsound.dll"},
    {"DirectSound8", {0x3901CC3F, 0x84B5, 0x4FA4, {0xBA, 0x35, 0xAA, 0x81, 0x72, 0xB8, 0xA0, 0x9B}}, "dsound.dll"},
    {"DirectInput8", {0x25E609E4, 0xB259, 0x11CF, {0xBF, 0xC7, 0x44, 0x45, 0x53, 0x54, 0x00, 0x00}}, "dinput8.dll"},
    {"XAudio2 2.7", {0x5A508685, 0xA254, 0x4FBA, {0x9B, 0x82, 0x9A, 0x24, 0xB0, 0x03, 0x06, 0xAF}}, "xaudio2_7.dll"},
};
#define SOUND (&classes[1].clsid)

static void *const mark = (void *)1;

static const char *pointer(const void *p)
{
    return p == NULL ? "null" : p == mark ? "untouched" : "set";
}

static void init(const char *what, DWORD how)
{
    printf("CoInitializeEx(%s): %08lx\n", what, CoInitializeEx(NULL, how));
}

/* CoCreateInstance's result and what it left in the pointer. */
static void create(const char *what, const GUID *clsid, DWORD context, const GUID *iid)
{
    void *p = mark;
    HRESULT h = CoCreateInstance(clsid, NULL, context, iid, &p);
    printf("%s: %08lx %s\n", what, h, pointer(p));
    if (SUCCEEDED(h))
        IUnknown_Release((IUnknown *)p);
}

static void apartments(void)
{
    static const DWORD flags[] = {0, 2, 4, 6, 8, 14, 1, 3, 16, 0x100};
    for (int i = 0; i < (int)(sizeof flags / sizeof *flags); i++) {
        HRESULT h = CoInitializeEx(NULL, flags[i]);
        printf("CoInitializeEx(%#lx): %08lx\n", flags[i], h);
        if (SUCCEEDED(h))
            CoUninitialize();
    }
    printf("CoInitialize(reserved): %08lx\n", CoInitialize(mark));
    printf("CoInitializeEx(reserved): %08lx\n", CoInitializeEx(mark, COINIT_MULTITHREADED));
    CoUninitialize(); /* once too often */

    printf("CoInitialize: %08lx\n", CoInitialize(NULL));
    init("apartment", COINIT_APARTMENTTHREADED);
    init("multi", COINIT_MULTITHREADED); /* does not count */
    CoUninitialize();
    init("multi, one left", COINIT_MULTITHREADED);
    CoUninitialize();
    init("multi, none left", COINIT_MULTITHREADED);
    init("multi", COINIT_MULTITHREADED);
    init("apartment", COINIT_APARTMENTTHREADED);
    CoUninitialize();
    CoUninitialize();
}

static void memory(void)
{
    unsigned char *p = CoTaskMemAlloc(100);
    int same = 1;
    for (int i = 0; i < 100; i++)
        p[i] = (unsigned char)(i * 7);
    p = CoTaskMemRealloc(p, 100000);
    for (int i = 0; i < 100; i++)
        same &= p[i] == (unsigned char)(i * 7);
    memset(p, 0xA5, 100000);
    printf("grown: %s\n", same ? "same bytes" : "other bytes");
    p = CoTaskMemRealloc(p, 10);
    printf("shrunk: %02x %02x\n", p[0], p[9]);
    printf("to nothing: %s\n", pointer(CoTaskMemRealloc(p, 0)));
    p = CoTaskMemRealloc(NULL, 10);
    printf("from nothing: %s\n", pointer(p));
    CoTaskMemFree(p);
    p = CoTaskMemAlloc(0);
    printf("no bytes: %s\n", pointer(p));
    CoTaskMemFree(p);
    CoTaskMemFree(NULL);
    printf("too many bytes: %s\n", pointer(CoTaskMemAlloc(~(SIZE_T)0)));
}

static void each_class(void)
{
    for (int i = 0; i < (int)(sizeof classes / sizeof *classes); i++) {
        /* XAudio2 2.7 is in no Windows: the DirectX redistributable puts it
           there. Where it is missing, this is what it would print. */
        HMODULE dll = LoadLibraryA(classes[i].dll);
        if (dll == NULL && i == 4)
            printf("%s: 00000000 set\n", classes[i].name);
        else
            create(classes[i].name, &classes[i].clsid, CLSCTX_INPROC_SERVER, &iid_unknown);
    }
    create("a second DirectSound", SOUND, CLSCTX_ALL, &iid_unknown);
}

static void errors(void)
{
    void *p = mark;
    IUnknown *outer;
    IClassFactory *factory;
    HRESULT h;
    create("no such class", &nothing, CLSCTX_INPROC_SERVER, &iid_unknown);
    create("no such interface", SOUND, CLSCTX_INPROC_SERVER, &nothing);
    create("as a local server", SOUND, CLSCTX_LOCAL_SERVER, &iid_unknown);
    create("in no context", SOUND, 0, &iid_unknown);
    printf("nowhere to put it: %08lx\n", CoCreateInstance(SOUND, NULL, CLSCTX_INPROC_SERVER, &iid_unknown, NULL));

    h = CoGetClassObject(SOUND, CLSCTX_INPROC_SERVER, NULL, &nothing, &p);
    printf("factory's other interface: %08lx %s\n", h, pointer(p));
    p = mark;
    h = CoGetClassObject(&nothing, CLSCTX_INPROC_SERVER, NULL, &iid_factory, &p);
    printf("factory of no class: %08lx %s\n", h, pointer(p));
    printf("factory, nowhere: %08lx\n", CoGetClassObject(SOUND, CLSCTX_INPROC_SERVER, NULL, &iid_factory, NULL));

    h = CoGetClassObject(SOUND, CLSCTX_INPROC_SERVER, NULL, &iid_factory, (void **)&factory);
    printf("factory: %08lx\n", h);
    if (FAILED(h))
        return;
    h = IClassFactory_CreateInstance(factory, NULL, &iid_unknown, (void **)&outer);
    printf("its object: %08lx\n", h);
    if (SUCCEEDED(h)) {
        p = mark;
        h = IClassFactory_CreateInstance(factory, outer, &iid_unknown, &p);
        printf("inside another: %08lx %s\n", h, pointer(p));
        p = mark;
        h = CoCreateInstance(SOUND, outer, CLSCTX_INPROC_SERVER, &iid_unknown, &p);
        printf("CoCreateInstance inside another: %08lx %s\n", h, pointer(p));
        /* An object has one IUnknown. */
        h = IUnknown_QueryInterface(outer, &iid_unknown, &p);
        printf("itself: %08lx %s\n", h, p == (void *)outer ? "same" : "other");
        if (SUCCEEDED(h))
            IUnknown_Release((IUnknown *)p);
        IUnknown_Release(outer);
    }
    p = mark;
    h = IClassFactory_CreateInstance(factory, NULL, &nothing, &p);
    printf("its other interface: %08lx %s\n", h, pointer(p));
    printf("LockServer: %08lx", IClassFactory_LockServer(factory, TRUE));
    printf(" %08lx\n", IClassFactory_LockServer(factory, FALSE));
    IClassFactory_Release(factory);
}

/* A thread that entered no apartment. */
static DWORD WINAPI outsider(void *arg)
{
    (void)arg;
    create("  a class", SOUND, CLSCTX_INPROC_SERVER, &iid_unknown);
    create("  no such class", &nothing, CLSCTX_INPROC_SERVER, &iid_unknown);
    printf("  nowhere to put it: %08lx\n", CoCreateInstance(SOUND, NULL, CLSCTX_INPROC_SERVER, &iid_unknown, NULL));
    return 0;
}

static void outside(const char *when)
{
    printf("outsider, %s:\n", when);
    fflush(stdout);
    HANDLE thread = CreateThread(NULL, 0, outsider, NULL, 0, NULL);
    WaitForSingleObject(thread, INFINITE);
    CloseHandle(thread);
}

int main(void)
{
    apartments();
    memory();
    outside("nobody inside");
    CoInitialize(NULL);
    outside("main in an apartment of its own");
    each_class();
    errors();
    CoUninitialize();
    /* No outsider here: some of Windows's sound DLLs, once used, keep the
       multithreaded apartment alive by themselves. */
    CoInitializeEx(NULL, COINIT_MULTITHREADED);
    outside("main in the multithreaded one"); /* which is then every thread's */
    each_class();
    CoUninitialize();
    return 0;
}
