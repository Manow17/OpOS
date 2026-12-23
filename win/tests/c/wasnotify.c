/* Registering for device changes: IMMDeviceEnumerator's
   RegisterEndpointNotificationCallback and its counterpart with no
   callback, one twice, two at once, unknown ones, another enumerator
   object, and what they do to the callback's reference count.
   Not compared: the callbacks themselves. They come when a device is
   plugged in, unplugged or made the default, which a test must not do to
   the PC it runs on. */
// libs: ole32
#include "helpers/wasapi.h"

typedef struct {
    IMMNotificationClient itf;
    LONG refs;
    LONG asked; /* QueryInterface calls */
} Client;

static HRESULT STDMETHODCALLTYPE query(IMMNotificationClient *t, REFIID iid, void **out)
{
    Client *c = (Client *)t;
    InterlockedIncrement(&c->asked);
    if (!IsEqualGUID(iid, &ID_IUnknown) && !IsEqualGUID(iid, &ID_IMMNotificationClient)) {
        *out = NULL;
        return E_NOINTERFACE;
    }
    InterlockedIncrement(&c->refs);
    *out = t;
    return S_OK;
}
static ULONG STDMETHODCALLTYPE add_ref(IMMNotificationClient *t)
{
    return InterlockedIncrement(&((Client *)t)->refs);
}
static ULONG STDMETHODCALLTYPE release(IMMNotificationClient *t)
{
    return InterlockedDecrement(&((Client *)t)->refs);
}
static HRESULT STDMETHODCALLTYPE state_changed(IMMNotificationClient *t, LPCWSTR id, DWORD state)
{
    (void)t, (void)id, (void)state;
    return S_OK;
}
static HRESULT STDMETHODCALLTYPE added_or_removed(IMMNotificationClient *t, LPCWSTR id)
{
    (void)t, (void)id;
    return S_OK;
}
static HRESULT STDMETHODCALLTYPE default_changed(IMMNotificationClient *t, EDataFlow flow, ERole role, LPCWSTR id)
{
    (void)t, (void)flow, (void)role, (void)id;
    return S_OK;
}
static HRESULT STDMETHODCALLTYPE property_changed(IMMNotificationClient *t, LPCWSTR id, const PROPERTYKEY key)
{
    (void)t, (void)id, (void)key;
    return S_OK;
}

static IMMNotificationClientVtbl table = {query, add_ref, release, state_changed,
                                          added_or_removed, added_or_removed, default_changed, property_changed};
static Client one = {{&table}, 1, 0}, two = {{&table}, 1, 0};

static void add(const char *what, IMMDeviceEnumerator *e, Client *c)
{
    HRESULT h = IMMDeviceEnumerator_RegisterEndpointNotificationCallback(e, c ? &c->itf : NULL);
    printf("register %s: %s, counts %ld %ld\n", what, hr(h), one.refs, two.refs);
}

static void take(const char *what, IMMDeviceEnumerator *e, Client *c)
{
    HRESULT h = IMMDeviceEnumerator_UnregisterEndpointNotificationCallback(e, c ? &c->itf : NULL);
    printf("unregister %s: %s, counts %ld %ld\n", what, hr(h), one.refs, two.refs);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    CoInitializeEx(NULL, COINIT_MULTITHREADED);
    if (!was_open())
        return 1;
    add("nothing", was_enum, NULL);
    take("nothing", was_enum, NULL);
    take("one, never registered", was_enum, &one);

    add("one", was_enum, &one);
    take("two, never registered", was_enum, &two);
    add("two", was_enum, &two);
    take("one", was_enum, &one);
    take("one again", was_enum, &one);
    take("two", was_enum, &two);

    /* Twice in, twice out. */
    add("one", was_enum, &one);
    add("one a second time", was_enum, &one);
    take("one", was_enum, &one);
    take("one a second time", was_enum, &one);
    take("one a third time", was_enum, &one);

    /* The list belongs to the process, not to the object. */
    IMMDeviceEnumerator *other = NULL;
    HRESULT h = CoCreateInstance(&ID_Enumerator, NULL, CLSCTX_ALL, &ID_IMMDeviceEnumerator, (void **)&other);
    printf("another enumerator: %s\n", hr(h));
    if (h == S_OK) {
        add("one", was_enum, &one);
        take("one, on another enumerator", other, &one);
        take("one", was_enum, &one);
        add("two", other, &two);
        IMMDeviceEnumerator_Release(other);
        take("two, whose enumerator was released", was_enum, &two);
    }
    printf("asked for interfaces: %ld %ld\n", one.asked, two.asked);
    IMMDevice_Release(was_dev);
    IMMDeviceEnumerator_Release(was_enum);
    CoUninitialize();
    return 0;
}
