/* Taking back a callback of WASAPI's sessions while one is being called:
   UnregisterSessionNotification waits until the call has returned, also a
   call to another IAudioSessionNotification, but not inside one;
   UnregisterAudioSessionNotification does not wait. What a program frees
   after it depends on that. And the apartment a callback is in: this
   program only enters a single-threaded one, and its callbacks make COM
   objects all the same.

   Every callback says when it is in, and then stays until it is told to go
   on, or for 300 ms where Windows waits for it. Only the names of this
   program's sessions change. Not here: IAudioEndpointVolumeCallback, which
   takes a change of the PC's volume, and IMMNotificationClient, which
   takes one of its devices. */
// libs: ole32
#include "helpers/wasapi.h"

typedef struct {
    const void *table;
    LONG refs;
    LONG calls;
    LONG returned;
    HANDLE in, on; /* set by the first call; what it then waits for, or NULL */
    IAudioSessionManager2 *manager; /* the call takes itself back from it */
    HRESULT inside;
    HRESULT apartment, made; /* CoGetApartmentType, and making an object */
    APTTYPE kind;
    APTTYPEQUALIFIER how;
} Callback;

static HRESULT STDMETHODCALLTYPE query(void *t, REFIID iid, void **out)
{
    (void)iid;
    InterlockedIncrement(&((Callback *)t)->refs);
    *out = t;
    return S_OK;
}
static ULONG STDMETHODCALLTYPE add_ref(void *t) { return InterlockedIncrement(&((Callback *)t)->refs); }
static ULONG STDMETHODCALLTYPE release(void *t) { return InterlockedDecrement(&((Callback *)t)->refs); }

static void called(Callback *c)
{
    if (InterlockedIncrement(&c->calls) != 1)
        return;
    IUnknown *object = NULL;
    c->apartment = CoGetApartmentType(&c->kind, &c->how);
    c->made = CoCreateInstance(&ID_Enumerator, NULL, CLSCTX_ALL, &ID_IMMDeviceEnumerator, (void **)&object);
    if (object != NULL)
        IUnknown_Release(object);
    if (c->manager != NULL)
        c->inside = IAudioSessionManager2_UnregisterSessionNotification(c->manager, (IAudioSessionNotification *)c);
    SetEvent(c->in);
    if (c->on != NULL)
        WaitForSingleObject(c->on, 5000);
    else
        Sleep(300);
    InterlockedExchange(&c->returned, 1);
}

static HRESULT STDMETHODCALLTYPE on_name(IAudioSessionEvents *t, LPCWSTR name, LPCGUID by)
{
    (void)name, (void)by;
    called((Callback *)t);
    return S_OK;
}
static HRESULT STDMETHODCALLTYPE on_icon(IAudioSessionEvents *t, LPCWSTR path, LPCGUID by) { (void)t, (void)path, (void)by; return S_OK; }
static HRESULT STDMETHODCALLTYPE on_volume(IAudioSessionEvents *t, float v, BOOL m, LPCGUID by) { (void)t, (void)v, (void)m, (void)by; return S_OK; }
static HRESULT STDMETHODCALLTYPE on_channels(IAudioSessionEvents *t, DWORD n, float *v, DWORD c, LPCGUID by) { (void)t, (void)n, (void)v, (void)c, (void)by; return S_OK; }
static HRESULT STDMETHODCALLTYPE on_group(IAudioSessionEvents *t, LPCGUID g, LPCGUID by) { (void)t, (void)g, (void)by; return S_OK; }
static HRESULT STDMETHODCALLTYPE on_state(IAudioSessionEvents *t, AudioSessionState s) { (void)t, (void)s; return S_OK; }
static HRESULT STDMETHODCALLTYPE on_gone(IAudioSessionEvents *t, AudioSessionDisconnectReason r) { (void)t, (void)r; return S_OK; }
static HRESULT STDMETHODCALLTYPE on_created(IAudioSessionNotification *t, IAudioSessionControl *s)
{
    (void)s;
    called((Callback *)t);
    return S_OK;
}

static const IAudioSessionEventsVtbl EVENTS = {(void *)query, (void *)add_ref, (void *)release, on_name, on_icon, on_volume, on_channels, on_group, on_state, on_gone};
static const IAudioSessionNotificationVtbl NEWS = {(void *)query, (void *)add_ref, (void *)release, on_created};

static Callback callback(const void *table)
{
    Callback c;
    memset(&c, 0, sizeof c);
    c.table = table;
    c.refs = 1;
    c.in = CreateEventA(NULL, FALSE, FALSE, NULL);
    c.inside = E_FAIL;
    return c;
}

static void came(Callback *c)
{
    if (WaitForSingleObject(c->in, 5000) != WAIT_OBJECT_0)
        printf("  it was not called\n");
}

/* The references once the call has returned and let go of its own. */
static LONG settled(Callback *c)
{
    for (int i = 0; i < 500 && (!c->returned || c->refs != 1); i++)
        Sleep(10);
    return c->refs;
}

static void apartment(const Callback *c)
{
    printf("  the call's apartment: %s, type %d, qualifier %d; an object made there: %s\n", hr(c->apartment), (int)c->kind, (int)c->how, hr(c->made));
}

static IAudioSessionManager2 *manager;

static IAudioSessionControl *session(unsigned short number)
{
    GUID id = {0x0b0e5d10, 0, 0x4222, {0x81, 1, 2, 3, 4, 5, 6, 7}};
    IAudioSessionControl *c = NULL;
    id.Data2 = number;
    IAudioSessionManager2_GetAudioSessionControl(manager, &id, AUDCLNT_STREAMFLAGS_NOPERSIST, &c);
    return c;
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    CoInitializeEx(NULL, COINIT_APARTMENTTHREADED);
    if (!was_open())
        return 0;
    IMMDevice_Activate(was_dev, &ID_IAudioSessionManager2, CLSCTX_ALL, NULL, (void **)&manager);

    printf("-- a session's events\n");
    IAudioSessionControl *own = session(0x2401);
    Callback e = callback(&EVENTS);
    e.on = CreateEventA(NULL, FALSE, FALSE, NULL);
    IAudioSessionControl_RegisterAudioSessionNotification(own, (IAudioSessionEvents *)&e);
    IAudioSessionControl_SetDisplayName(own, L"A test of OpOS", NULL);
    came(&e);
    HRESULT h = IAudioSessionControl_UnregisterAudioSessionNotification(own, (IAudioSessionEvents *)&e);
    LONG returned = e.returned, refs = e.refs;
    SetEvent(e.on);
    printf("  taken back during its call: %s, that had returned: %ld, references %ld\n", hr(h), returned, refs);
    refs = settled(&e);
    printf("  references after the call: %ld\n", refs);
    apartment(&e);

    /* Windows tells a manager of new sessions once it has enumerated. */
    printf("-- new sessions\n");
    IAudioSessionEnumerator *all = NULL;
    IAudioSessionManager2_GetSessionEnumerator(manager, &all);
    IAudioSessionEnumerator_Release(all);
    Callback n = callback(&NEWS);
    IAudioSessionManager2_RegisterSessionNotification(manager, (IAudioSessionNotification *)&n);
    IAudioSessionControl *made[3];
    made[0] = session(0x2402);
    came(&n);
    h = IAudioSessionManager2_UnregisterSessionNotification(manager, (IAudioSessionNotification *)&n);
    returned = n.returned;
    refs = n.refs;
    printf("  taken back during its call: %s, that had returned: %ld, references %ld\n", hr(h), returned, refs);
    apartment(&n);

    Callback first = callback(&NEWS), other = callback(&NEWS);
    other.calls = 1; /* it does nothing */
    IAudioSessionManager2_RegisterSessionNotification(manager, (IAudioSessionNotification *)&first);
    IAudioSessionManager2_RegisterSessionNotification(manager, (IAudioSessionNotification *)&other);
    made[1] = session(0x2403);
    came(&first);
    h = IAudioSessionManager2_UnregisterSessionNotification(manager, (IAudioSessionNotification *)&other);
    returned = first.returned;
    printf("  another taken back during a call: %s, that had returned: %ld\n", hr(h), returned);
    IAudioSessionManager2_UnregisterSessionNotification(manager, (IAudioSessionNotification *)&first);

    Callback self = callback(&NEWS);
    self.manager = manager;
    IAudioSessionManager2_RegisterSessionNotification(manager, (IAudioSessionNotification *)&self);
    made[2] = session(0x2404);
    came(&self);
    printf("  taken back inside its call: %s\n", hr(self.inside));
    refs = settled(&self);
    printf("  references after the call: %ld\n", refs);

    for (int i = 0; i < 3; i++)
        IAudioSessionControl_Release(made[i]);
    IAudioSessionControl_Release(own);
    IAudioSessionManager2_Release(manager);
    return 0;
}
