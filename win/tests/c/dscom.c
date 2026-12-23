/* DirectSound as COM: the class factories DllGetClassObject gives,
   DllCanUnloadNow, CoCreateInstance with Initialize (and every method
   before it), which interfaces devices, buffers and the primary have,
   which of them are the same pointer, and their reference counts: each
   interface has a count of its own, and an object lives until all of them
   are zero. A device's buffers do not hold it.

   Left out: calls on an object after its last Release, and on buffers
   after their device's (freed memory on Windows), and the undocumented
   class CLSID_DirectSoundPrivate. Nothing is played. */
// libs: dsound dxguid user32 ole32
#define COBJMACROS
#include <windows.h>
#include <mmsystem.h>
#include <dsound.h>
#include <stdio.h>
#include <string.h>

static const GUID unknown = {0x12345678, 0x1234, 0x1234, {1, 2, 3, 4, 5, 6, 7, 8}};
static const GUID zero;

#define UNTOUCHED ((void *)(ULONG_PTR)0x1111)

static const char *state(void *p)
{
    return p == UNTOUCHED ? "untouched" : p ? "set" : "NULL";
}

static void show(const char *what, HRESULT h)
{
    printf("%s: %08lx\n", what, (unsigned long)h);
}

typedef HRESULT(WINAPI *get_class_object)(REFCLSID, REFIID, void **);
typedef HRESULT(WINAPI *can_unload_now)(void);
static get_class_object class_object;
static can_unload_now can_unload;

static const struct {
    const char *name;
    const IID *iid;
} interfaces[] = {
    {"IUnknown", &IID_IUnknown},
    {"IClassFactory", &IID_IClassFactory},
    {"IDirectSound", &IID_IDirectSound},
    {"IDirectSound8", &IID_IDirectSound8},
    {"IDirectSoundBuffer", &IID_IDirectSoundBuffer},
    {"IDirectSoundBuffer8", &IID_IDirectSoundBuffer8},
    {"IDirectSoundNotify", &IID_IDirectSoundNotify},
    {"IDirectSound3DBuffer", &IID_IDirectSound3DBuffer},
    {"IDirectSound3DListener", &IID_IDirectSound3DListener},
    {"IKsPropertySet", &IID_IKsPropertySet},
    {"IDirectSoundCapture", &IID_IDirectSoundCapture},
    {"IDirectSoundCaptureBuffer", &IID_IDirectSoundCaptureBuffer},
    {"IDirectSoundFullDuplex", &IID_IDirectSoundFullDuplex},
    {"IDirectSoundFXGargle", &IID_IDirectSoundFXGargle},
    {"IDirectSoundFXI3DL2Reverb", &IID_IDirectSoundFXI3DL2Reverb},
    {"IMarshal", &IID_IMarshal},
    {"unknown", &unknown},
};
#define INTERFACES (int)(sizeof interfaces / sizeof interfaces[0])

static ULONG count(void *p)
{
    IUnknown_AddRef((IUnknown *)p);
    return IUnknown_Release((IUnknown *)p);
}

/* What QueryInterface gives on `p`; refusals only when they are not
   E_NOINTERFACE with NULL. */
static void matrix(const char *what, void *p)
{
    IUnknown *u = p;
    int refused = 0;
    printf("%s (count %lu):\n", what, count(p));
    for (int i = 0; i < INTERFACES; i++) {
        void *q = UNTOUCHED;
        HRESULT h = IUnknown_QueryInterface(u, interfaces[i].iid, &q);
        if (h == E_NOINTERFACE && !q) {
            refused++;
            continue;
        }
        printf("  %s: %08lx %s", interfaces[i].name, (unsigned long)h, q == p ? "the same pointer" : state(q));
        if (!h) {
            printf(", its count %lu, this one's %lu", count(q), count(p));
            IUnknown_Release((IUnknown *)q);
        }
        printf("\n");
    }
    printf("  refused: %d\n", refused);
}

static void factory(const char *what, const CLSID *clsid)
{
    IClassFactory *f = UNTOUCHED;
    HRESULT h = class_object(clsid, &IID_IClassFactory, (void **)&f);
    printf("== the factory of %s: %08lx %s\n", what, (unsigned long)h, state(f));
    if (h)
        return;
    show("DllCanUnloadNow with it", can_unload());
    matrix("the factory", f);
    for (int i = 0; i < INTERFACES; i++) {
        void *p = UNTOUCHED, *q = UNTOUCHED;
        h = class_object(clsid, interfaces[i].iid, &p);
        HRESULT c = IClassFactory_CreateInstance(f, NULL, interfaces[i].iid, &q);
        printf("%s: DllGetClassObject %08lx %s, CreateInstance %08lx %s\n", interfaces[i].name, (unsigned long)h, state(p), (unsigned long)c, state(q));
        if (!h)
            IUnknown_Release((IUnknown *)p);
        if (!c)
            IUnknown_Release((IUnknown *)q);
    }
    show("CreateInstance, no pointer", IClassFactory_CreateInstance(f, NULL, &IID_IUnknown, NULL));
    void *p = UNTOUCHED;
    h = IClassFactory_CreateInstance(f, (IUnknown *)f, &IID_IUnknown, &p);
    printf("CreateInstance, outer: %08lx %s\n", (unsigned long)h, state(p));
    p = UNTOUCHED;
    h = IClassFactory_CreateInstance(f, (IUnknown *)f, &unknown, &p);
    printf("CreateInstance, outer and an unknown interface: %08lx %s\n", (unsigned long)h, state(p));
    show("LockServer(TRUE)", IClassFactory_LockServer(f, TRUE));
    printf("Release: %lu\n", IClassFactory_Release(f));
    show("DllCanUnloadNow, locked", can_unload());
    class_object(clsid, &IID_IClassFactory, (void **)&f);
    show("LockServer(FALSE)", IClassFactory_LockServer(f, FALSE));
    IClassFactory_Release(f);
    show("DllCanUnloadNow, unlocked", can_unload());
}

static void factories(void)
{
    printf("== DllGetClassObject\n");
    void *p = UNTOUCHED;
    show("DllCanUnloadNow at the start", can_unload());
    show("no pointer", class_object(&CLSID_DirectSound, &IID_IClassFactory, NULL));
    HRESULT h = class_object(NULL, &IID_IClassFactory, &p);
    printf("no class: %08lx\n", (unsigned long)h);
    h = class_object(&CLSID_DirectSound, NULL, &p);
    printf("no interface: %08lx\n", (unsigned long)h);
    p = UNTOUCHED;
    h = class_object(&unknown, &IID_IDirectSound, &p);
    printf("an unknown class and a wrong interface: %08lx %s\n", (unsigned long)h, state(p));
    IClassFactory *a, *b;
    class_object(&CLSID_DirectSound, &IID_IClassFactory, (void **)&a);
    class_object(&CLSID_DirectSound, &IID_IClassFactory, (void **)&b);
    printf("two factories are the same: %s\n", a == b ? "yes" : "no");
    IClassFactory_Release(a);
    IClassFactory_Release(b);
    factory("CLSID_DirectSound", &CLSID_DirectSound);
    factory("CLSID_DirectSound8", &CLSID_DirectSound8);
    factory("CLSID_DirectSoundCapture", &CLSID_DirectSoundCapture);
    factory("CLSID_DirectSoundFullDuplex", &CLSID_DirectSoundFullDuplex);
    factory("an unknown class", &unknown);
}

/* An object from CoCreateInstance, before and after Initialize. */
static void instance(const char *what, const CLSID *clsid, const IID *iid, int eight)
{
    IDirectSound8 *d = UNTOUCHED;
    HRESULT h = CoCreateInstance(clsid, NULL, CLSCTX_INPROC_SERVER, iid, (void **)&d);
    printf("== CoCreateInstance, %s: %08lx %s\n", what, (unsigned long)h, state(d));
    if (h)
        return;
    matrix("before Initialize", d);
    DSCAPS caps;
    DSBUFFERDESC desc;
    IDirectSoundBuffer *b = UNTOUCHED;
    DWORD v = 77;
    memset(&caps, 0, sizeof caps);
    memset(&desc, 0, sizeof desc);
    caps.dwSize = sizeof caps;
    desc.dwSize = sizeof desc;
    desc.dwFlags = DSBCAPS_PRIMARYBUFFER;
    show("GetCaps", IDirectSound8_GetCaps(d, &caps));
    show("GetCaps(NULL)", IDirectSound8_GetCaps(d, NULL));
    h = IDirectSound8_CreateSoundBuffer(d, &desc, &b, NULL);
    printf("CreateSoundBuffer: %08lx %s\n", (unsigned long)h, state(b));
    show("CreateSoundBuffer(NULLs)", IDirectSound8_CreateSoundBuffer(d, NULL, NULL, NULL));
    show("DuplicateSoundBuffer(NULLs)", IDirectSound8_DuplicateSoundBuffer(d, NULL, NULL));
    show("SetCooperativeLevel", IDirectSound8_SetCooperativeLevel(d, GetDesktopWindow(), DSSCL_PRIORITY));
    show("SetCooperativeLevel(NULL, 0)", IDirectSound8_SetCooperativeLevel(d, NULL, 0));
    show("Compact", IDirectSound8_Compact(d));
    h = IDirectSound8_GetSpeakerConfig(d, &v);
    printf("GetSpeakerConfig: %08lx %lu\n", (unsigned long)h, v);
    show("GetSpeakerConfig(NULL)", IDirectSound8_GetSpeakerConfig(d, NULL));
    if (eight) {
        h = IDirectSound8_VerifyCertification(d, &v);
        printf("VerifyCertification: %08lx %lu\n", (unsigned long)h, v);
    }
    show("Initialize(unknown)", IDirectSound8_Initialize(d, &unknown));
    show("GetCaps", IDirectSound8_GetCaps(d, &caps));
    show("Initialize(NULL)", IDirectSound8_Initialize(d, NULL));
    show("Initialize(NULL) again", IDirectSound8_Initialize(d, NULL));
    show("Initialize(unknown) again", IDirectSound8_Initialize(d, &unknown));
    show("GetCaps", IDirectSound8_GetCaps(d, &caps));
    h = IDirectSound8_CreateSoundBuffer(d, &desc, &b, NULL);
    printf("CreateSoundBuffer: %08lx %s\n", (unsigned long)h, state(b));
    IDirectSoundBuffer_Release(b);
    printf("Release: %lu\n", IDirectSound8_Release(d));
    static const struct {
        const char *name;
        const GUID *guid;
    } devices[] = {{"GUID_NULL", &zero}, {"DSDEVID_DefaultPlayback", &DSDEVID_DefaultPlayback}, {"DSDEVID_DefaultVoicePlayback", &DSDEVID_DefaultVoicePlayback}};
    for (int i = 0; i < 3; i++) {
        CoCreateInstance(clsid, NULL, CLSCTX_INPROC_SERVER, iid, (void **)&d);
        printf("a new one, Initialize(%s): ", devices[i].name);
        show("result", IDirectSound8_Initialize(d, devices[i].guid));
        IDirectSound8_Release(d);
    }
}

static HRESULT create(IDirectSound *d, DWORD flags, IDirectSoundBuffer **b)
{
    static WAVEFORMATEX w = {WAVE_FORMAT_PCM, 1, 22050, 44100, 2, 16, 0};
    DSBUFFERDESC desc;
    memset(&desc, 0, sizeof desc);
    desc.dwSize = sizeof desc;
    desc.dwFlags = flags;
    if (!(flags & DSBCAPS_PRIMARYBUFFER)) {
        desc.dwBufferBytes = 8820;
        desc.lpwfxFormat = &w;
    }
    *b = NULL;
    return IDirectSound_CreateSoundBuffer(d, &desc, b, NULL);
}

static void device(int eight)
{
    IDirectSound *d, *again;
    IUnknown *u, *v;
    IDirectSoundBuffer *b, *c;
    if (eight)
        DirectSoundCreate8(NULL, (void *)&d, NULL);
    else
        DirectSoundCreate(NULL, &d, NULL);
    printf("== a device from DirectSoundCreate%s\n", eight ? "8" : "");
    show("DllCanUnloadNow", can_unload());
    matrix("the device", d);
    show("Initialize", IDirectSound_Initialize(d, NULL));
    show("QueryInterface, no pointer", IDirectSound_QueryInterface(d, &IID_IUnknown, NULL));
    printf("AddRef: %lu\n", IDirectSound_AddRef(d));
    printf("Release: %lu\n", IDirectSound_Release(d));
    IDirectSound_QueryInterface(d, &IID_IUnknown, (void **)&u);
    IDirectSound_QueryInterface(d, &IID_IUnknown, (void **)&v);
    printf("its IUnknown is always the same: %s, count %lu, the device's %lu\n", u == v ? "yes" : "no", count(u), count(d));
    IUnknown_Release(v);
    matrix("its IUnknown", u);

    static const struct {
        const char *what;
        DWORD flags;
    } kinds[] = {
        {"a plain buffer", 0},
        {"one with volume, pan and frequency", DSBCAPS_CTRLVOLUME | DSBCAPS_CTRLPAN | DSBCAPS_CTRLFREQUENCY},
        {"one with 3D", DSBCAPS_CTRL3D},
        {"one with notifications", DSBCAPS_CTRLPOSITIONNOTIFY},
        {"one with both", DSBCAPS_CTRL3D | DSBCAPS_CTRLPOSITIONNOTIFY},
        {"one with effects", DSBCAPS_CTRLFX},
        {"the primary", DSBCAPS_PRIMARYBUFFER},
        {"the primary with 3D", DSBCAPS_PRIMARYBUFFER | DSBCAPS_CTRL3D},
    };
    IDirectSound_SetCooperativeLevel(d, GetDesktopWindow(), DSSCL_NORMAL);
    for (int i = 0; i < 8; i++) {
        if (create(d, kinds[i].flags, &b)) {
            printf("%s: not created\n", kinds[i].what);
            continue;
        }
        matrix(kinds[i].what, b);
        printf("  the device's count: %lu, the buffer's Release: ", count(d));
        printf("%lu\n", IDirectSoundBuffer_Release(b));
    }

    /* A buffer held by its other interfaces only. */
    IDirectSound3DBuffer *three;
    IDirectSoundNotify *notify;
    create(d, DSBCAPS_CTRL3D | DSBCAPS_CTRLPOSITIONNOTIFY, &b);
    IDirectSoundBuffer_QueryInterface(b, &IID_IDirectSound3DBuffer, (void **)&three);
    IDirectSoundBuffer_QueryInterface(b, &IID_IDirectSoundNotify, (void **)&notify);
    printf("a buffer's Release with 3D and notify held: %lu\n", IDirectSoundBuffer_Release(b));
    D3DVALUE distance = 0;
    HRESULT h = IDirectSound3DBuffer_GetMinDistance(three, &distance);
    printf("GetMinDistance still: %08lx %g\n", (unsigned long)h, distance);
    h = IDirectSoundNotify_QueryInterface(notify, &IID_IDirectSoundBuffer, (void **)&c);
    printf("the buffer again: %08lx, the same: %s, count %lu\n", (unsigned long)h, b == c ? "yes" : "no", count(c));
    matrix("its 3D interface", three);
    printf("Releases: %lu", IDirectSoundBuffer_Release(c));
    printf(" %lu", IDirectSound3DBuffer_Release(three));
    printf(" %lu\n", IDirectSoundNotify_Release(notify));

    /* The primary: one object, which stays with the device. */
    create(d, DSBCAPS_PRIMARYBUFFER | DSBCAPS_CTRL3D, &b);
    create(d, DSBCAPS_PRIMARYBUFFER, &c);
    printf("two primaries are the same: %s, count %lu\n", b == c ? "yes" : "no", count(b));
    IDirectSound3DListener *listener;
    IDirectSoundBuffer_QueryInterface(c, &IID_IDirectSound3DListener, (void **)&listener);
    printf("Releases: %lu", IDirectSoundBuffer_Release(b));
    printf(" %lu\n", IDirectSoundBuffer_Release(c));
    h = IDirectSound3DListener_GetDistanceFactor(listener, &distance);
    printf("the listener still answers: %08lx %g\n", (unsigned long)h, distance);
    create(d, DSBCAPS_PRIMARYBUFFER, &c);
    printf("a primary again, the same: %s, count %lu\n", b == c ? "yes" : "no", count(c));
    IDirectSoundBuffer_Release(c);
    printf("the listener's Release: %lu\n", IDirectSound3DListener_Release(listener));

    /* The device held by its IUnknown only: its buffers live on. */
    create(d, 0, &b);
    printf("the device's Release: %lu\n", IDirectSound_Release(d));
    DWORD s = 77;
    h = IDirectSoundBuffer_GetStatus(b, &s);
    printf("its buffer's GetStatus: %08lx %lu\n", (unsigned long)h, s);
    h = IUnknown_QueryInterface(u, &IID_IDirectSound, (void **)&again);
    printf("the device again: %08lx, the same: %s, count %lu\n", (unsigned long)h, d == again ? "yes" : "no", count(again));
    printf("Releases: %lu", IDirectSoundBuffer_Release(b));
    printf(" %lu", IDirectSound_Release(again));
    printf(" %lu\n", IUnknown_Release(u));
    show("DllCanUnloadNow", can_unload());
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    IDirectSound8 *d;
    HRESULT h = DirectSoundCreate8(NULL, &d, NULL);
    if (h == DSERR_NODRIVER) {
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: no sound device\n");
        return 0;
    }
    if (!h)
        IDirectSound8_Release(d);
    HMODULE m = GetModuleHandleA("dsound.dll");
    class_object = (get_class_object)(void *)GetProcAddress(m, "DllGetClassObject");
    can_unload = (can_unload_now)(void *)GetProcAddress(m, "DllCanUnloadNow");
    show("CoCreateInstance without CoInitialize", CoCreateInstance(&CLSID_DirectSound8, NULL, CLSCTX_INPROC_SERVER, &IID_IDirectSound8, (void **)&d));
    show("CoInitialize", CoInitialize(NULL));
    factories();
    instance("CLSID_DirectSound as IDirectSound", &CLSID_DirectSound, &IID_IDirectSound, 0);
    instance("CLSID_DirectSound as IDirectSound8", &CLSID_DirectSound, &IID_IDirectSound8, 1);
    instance("CLSID_DirectSound8 as IDirectSound8", &CLSID_DirectSound8, &IID_IDirectSound8, 1);
    instance("CLSID_DirectSound8 as IDirectSound", &CLSID_DirectSound8, &IID_IDirectSound, 0);
    device(0);
    device(1);
    CoUninitialize();
    return 0;
}
