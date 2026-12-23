/* mmdevapi's device enumerator: how it is made (CoCreateInstance and the
   class factory), collections by data flow and state, the default device,
   IMMDevice and IMMEndpoint, GetDevice with good and bad ids, Activate for
   every interface OpOS has and for ones no device has, errors with what the
   out-parameter holds afterwards, and what outlives what.
   Not compared: how many devices the PC has, their ids and names, anything
   about microphones, reference counts Windows keeps to itself (the
   enumerator is shared by the whole process), and the interfaces OpOS
   leaves out (DirectSound, topology, spatial audio). */
// libs: ole32
#include "helpers/wasapi.h"

WAS_ID(ID_IClassFactory, 0x00000001, 0x0000, 0x0000, 0xC0, 0, 0, 0, 0, 0, 0, 0x46);

#define FILLED ((void *)(ULONG_PTR)0x55)

static const char *left(const void *p)
{
    return !p ? "null" : p == FILLED ? "untouched" : "set";
}

static void drop(void *p)
{
    if (p && p != FILLED)
        IUnknown_Release((IUnknown *)p);
}

static void query(const char *what, void *object, const char *name, const GUID *iid)
{
    void *q = FILLED;
    HRESULT h = IUnknown_QueryInterface((IUnknown *)object, iid, &q);
    printf("%s as %s: %s, %s\n", what, name, hr(h), left(q));
    drop(q);
}

static int same_object(void *a, void *b)
{
    void *x = NULL, *y = NULL;
    IUnknown_QueryInterface((IUnknown *)a, &ID_IUnknown, &x);
    IUnknown_QueryInterface((IUnknown *)b, &ID_IUnknown, &y);
    int same = x && x == y;
    drop(x);
    drop(y);
    return same;
}

static int same_id(IMMDevice *a, IMMDevice *b)
{
    LPWSTR x = NULL, y = NULL;
    IMMDevice_GetId(a, &x);
    IMMDevice_GetId(b, &y);
    int same = x && y && !wcscmp(x, y);
    CoTaskMemFree(x);
    CoTaskMemFree(y);
    return same;
}

static void making(void)
{
    void *q = FILLED;
    HRESULT h = CoCreateInstance(&ID_Enumerator, (IUnknown *)was_enum, CLSCTX_ALL, &ID_IUnknown, &q);
    printf("create, aggregated: %s, %s\n", hr(h), left(q));
    q = FILLED;
    h = CoCreateInstance(&ID_Enumerator, NULL, CLSCTX_ALL, &ID_IMMDevice, &q);
    printf("create, wrong interface: %s, %s\n", hr(h), left(q));
    q = FILLED;
    h = CoCreateInstance(&ID_Enumerator, NULL, CLSCTX_INPROC_SERVER, &ID_IUnknown, &q);
    printf("create, IUnknown: %s, %s\n", hr(h), left(q));
    drop(q);

    IClassFactory *factory = NULL;
    h = CoGetClassObject(&ID_Enumerator, CLSCTX_INPROC_SERVER, NULL, &ID_IClassFactory, (void **)&factory);
    printf("class factory: %s\n", hr(h));
    if (h != S_OK)
        return;
    q = FILLED;
    h = IClassFactory_CreateInstance(factory, NULL, &ID_IMMDeviceEnumerator, &q);
    printf("factory's enumerator: %s, %s\n", hr(h), left(q));
    drop(q);
    q = FILLED;
    h = IClassFactory_CreateInstance(factory, NULL, &ID_IAudioClient, &q);
    printf("factory, wrong interface: %s, %s\n", hr(h), left(q));
    q = FILLED;
    h = IClassFactory_CreateInstance(factory, (IUnknown *)was_enum, &ID_IUnknown, &q);
    printf("factory, aggregated: %s, %s\n", hr(h), left(q));
    IClassFactory_Release(factory);

    query("enumerator", was_enum, "IUnknown", &ID_IUnknown);
    query("enumerator", was_enum, "IMMDeviceEnumerator", &ID_IMMDeviceEnumerator);
    query("enumerator", was_enum, "IMMDevice", &ID_IMMDevice);
}

static void enumerate(int flow, DWORD states)
{
    void *q = FILLED;
    HRESULT h = IMMDeviceEnumerator_EnumAudioEndpoints(was_enum, (EDataFlow)flow, states, (IMMDeviceCollection **)&q);
    printf("EnumAudioEndpoints(%d, %#lx): %s, %s\n", flow, states, hr(h), left(q));
    drop(q);
}

static UINT count(EDataFlow flow)
{
    IMMDeviceCollection *list = NULL;
    UINT n = 0;
    if (IMMDeviceEnumerator_EnumAudioEndpoints(was_enum, flow, DEVICE_STATE_ACTIVE, &list) != S_OK)
        return 0;
    IMMDeviceCollection_GetCount(list, &n);
    IMMDeviceCollection_Release(list);
    return n;
}

static void collections(void)
{
    enumerate(eRender, DEVICE_STATE_ACTIVE);
    enumerate(eCapture, DEVICE_STATE_ACTIVE);
    enumerate(eAll, DEVICE_STATE_ACTIVE);
    enumerate(eAll, DEVICE_STATE_DISABLED);
    enumerate(eAll, DEVICE_STATE_NOTPRESENT);
    enumerate(eAll, DEVICE_STATE_UNPLUGGED);
    enumerate(eRender, DEVICE_STATEMASK_ALL);
    enumerate(eRender, 0);
    enumerate(eRender, 0x10);
    enumerate(eRender, 0x1F);
    enumerate(3, DEVICE_STATE_ACTIVE);
    enumerate(3, 0);
    HRESULT h = IMMDeviceEnumerator_EnumAudioEndpoints(was_enum, eRender, DEVICE_STATE_ACTIVE, NULL);
    printf("EnumAudioEndpoints(null): %s\n", hr(h));
    h = IMMDeviceEnumerator_EnumAudioEndpoints(was_enum, (EDataFlow)3, 0, NULL);
    printf("EnumAudioEndpoints(all wrong): %s\n", hr(h));

    UINT outputs = count(eRender), inputs = count(eCapture), all = count(eAll);
    printf("some output: %d, all are outputs and inputs: %d\n", outputs > 0, all == outputs + inputs);
    IMMDevice *input = NULL;
    h = IMMDeviceEnumerator_GetDefaultAudioEndpoint(was_enum, eCapture, eConsole, &input);
    printf("default input agrees: %d\n", inputs ? h == S_OK && input : h == HRESULT_FROM_WIN32(ERROR_NOT_FOUND) && !input);
    drop(input);

    IMMDeviceCollection *list = NULL;
    IMMDeviceEnumerator_EnumAudioEndpoints(was_enum, eRender, DEVICE_STATE_ACTIVE, &list);
    if (!list)
        return;
    query("collection", list, "IUnknown", &ID_IUnknown);
    query("collection", list, "IMMDeviceCollection", &ID_IMMDeviceCollection);
    query("collection", list, "IMMDevice", &ID_IMMDevice);
    UINT n = 0;
    h = IMMDeviceCollection_GetCount(list, NULL);
    printf("GetCount(null): %s\n", hr(h));
    IMMDeviceCollection_GetCount(list, &n);
    int found = 0, active = 0, outs = 0;
    for (UINT i = 0; i < n; i++) {
        IMMDevice *d = NULL;
        IMMEndpoint *e = NULL;
        DWORD state = 0;
        EDataFlow flow = eAll;
        if (IMMDeviceCollection_Item(list, i, &d) != S_OK)
            continue;
        IMMDevice_GetState(d, &state);
        IMMDevice_QueryInterface(d, &ID_IMMEndpoint, (void **)&e);
        if (e)
            IMMEndpoint_GetDataFlow(e, &flow);
        found += same_id(d, was_dev);
        active += state == DEVICE_STATE_ACTIVE;
        outs += flow == eRender;
        drop(e);
        drop(d);
    }
    printf("default listed once: %d, all active: %d, all outputs: %d\n", found == 1, active == (int)n, outs == (int)n);
    void *q = FILLED;
    h = IMMDeviceCollection_Item(list, n, (IMMDevice **)&q);
    printf("Item(count): %s, %s\n", hr(h), left(q));
    q = FILLED;
    h = IMMDeviceCollection_Item(list, 0xFFFFFFFF, (IMMDevice **)&q);
    printf("Item(-1): %s, %s\n", hr(h), left(q));
    h = IMMDeviceCollection_Item(list, 0, NULL);
    printf("Item(0, null): %s\n", hr(h));
    h = IMMDeviceCollection_Item(list, n, NULL);
    printf("Item(count, null): %s\n", hr(h));

    IMMDevice *d = NULL;
    IMMDeviceCollection_Item(list, 0, &d);
    ULONG gone = IMMDeviceCollection_Release(list);
    DWORD state = 0;
    h = IMMDevice_GetState(d, &state);
    printf("collection's last release: %lu, its device: %s, state %lu\n", gone, hr(h), state);
    drop(d);
}

static void defaults(void)
{
    for (int role = eConsole; role < ERole_enum_count; role++) {
        void *q = FILLED;
        HRESULT h = IMMDeviceEnumerator_GetDefaultAudioEndpoint(was_enum, eRender, (ERole)role, (IMMDevice **)&q);
        printf("default output, role %d: %s, %s\n", role, hr(h), left(q));
        drop(q);
    }
    static const struct { int flow, role; } bad[] = {{eAll, eConsole}, {3, eConsole}, {eRender, 3}, {3, 3}};
    for (int i = 0; i < 4; i++) {
        IMMDevice *d = NULL;
        HRESULT h = IMMDeviceEnumerator_GetDefaultAudioEndpoint(was_enum, (EDataFlow)bad[i].flow, (ERole)bad[i].role, &d);
        printf("default of flow %d, role %d: %s, %s\n", bad[i].flow, bad[i].role, hr(h), left(d));
    }
    HRESULT h = IMMDeviceEnumerator_GetDefaultAudioEndpoint(was_enum, eRender, eConsole, NULL);
    printf("default, null: %s\n", hr(h));
    h = IMMDeviceEnumerator_GetDefaultAudioEndpoint(was_enum, (EDataFlow)3, (ERole)3, NULL);
    printf("default, all wrong: %s\n", hr(h));
}

static void device(void)
{
    query("device", was_dev, "IUnknown", &ID_IUnknown);
    query("device", was_dev, "IMMDevice", &ID_IMMDevice);
    query("device", was_dev, "IMMEndpoint", &ID_IMMEndpoint);
    query("device", was_dev, "IPropertyStore", &ID_IPropertyStore);
    query("device", was_dev, "IAudioClient", &ID_IAudioClient);
    HRESULT h = IMMDevice_QueryInterface(was_dev, &ID_IMMDevice, NULL);
    printf("device, nowhere to put it: %s\n", hr(h));

    IMMEndpoint *end = NULL;
    IMMDevice_QueryInterface(was_dev, &ID_IMMEndpoint, (void **)&end);
    if (end) {
        EDataFlow flow = eAll;
        query("endpoint", end, "IMMDevice", &ID_IMMDevice);
        printf("endpoint and device are one object: %d\n", same_object(end, was_dev));
        h = IMMEndpoint_GetDataFlow(end, &flow);
        printf("GetDataFlow: %s, %d\n", hr(h), flow);
        h = IMMEndpoint_GetDataFlow(end, NULL);
        printf("GetDataFlow(null): %s\n", hr(h));
        IMMEndpoint_Release(end);
    }
    DWORD state = 0;
    h = IMMDevice_GetState(was_dev, &state);
    printf("GetState: %s, %lu\n", hr(h), state);
    h = IMMDevice_GetState(was_dev, NULL);
    printf("GetState(null): %s\n", hr(h));
    h = IMMDevice_GetId(was_dev, NULL);
    printf("GetId(null): %s\n", hr(h));
}

static IMMDevice *get(const char *what, const WCHAR *id)
{
    void *q = FILLED;
    HRESULT h = IMMDeviceEnumerator_GetDevice(was_enum, id, (IMMDevice **)&q);
    printf("GetDevice(%s): %s, %s\n", what, hr(h), left(q));
    return h == S_OK ? (IMMDevice *)q : NULL;
}

/* "{0.0.0.00000000}." and a GUID in braces, in small letters. */
static int well_formed(const WCHAR *id)
{
    static const WCHAR form[] = L"{0.0.0.00000000}.{xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx}";
    if (wcslen(id) != wcslen(form))
        return 0;
    for (int i = 0; form[i]; i++) {
        int hex = (id[i] >= '0' && id[i] <= '9') || (id[i] >= 'a' && id[i] <= 'f');
        if (form[i] == 'x' ? !hex : id[i] != form[i])
            return 0;
    }
    return 1;
}

static void ids(void)
{
    LPWSTR id = NULL;
    HRESULT h = IMMDevice_GetId(was_dev, &id);
    printf("GetId: %s\n", hr(h));
    if (h != S_OK)
        return;
    printf("id well formed: %d\n", well_formed(id));
    IMMDevice *d = get("its id", id);
    if (d) {
        DWORD state = 0;
        IMMDevice_GetState(d, &state);
        printf("same id: %d, state %lu\n", same_id(d, was_dev), state);
        drop(d);
    }
    WCHAR other[100];
    size_t n = wcslen(id);
    wcscpy(other, id);
    for (int i = 0; other[i]; i++)
        if (other[i] >= 'a' && other[i] <= 'f')
            other[i] -= 32;
    drop(get("in capitals", other));
    wcscpy(other, id);
    other[n - 1] = 0;
    get("without its end", other);
    wcscpy(other, id);
    wcscpy(other + n, L" ");
    get("and a space", other);
    get("unknown GUID", L"{0.0.0.00000000}.{00000000-0000-0000-0000-000000000000}");
    get("only its GUID", id + 17);
    get("no GUID", L"{0.0.0.00000000}.");
    get("flow 2", L"{0.0.2.00000000}.{00000000-0000-0000-0000-000000000000}");
    get("text", L"speakers");
    get("empty", L"");
    get("null", NULL);
    h = IMMDeviceEnumerator_GetDevice(was_enum, id, NULL);
    printf("GetDevice(its id, null): %s\n", hr(h));
    h = IMMDeviceEnumerator_GetDevice(was_enum, L"speakers", NULL);
    printf("GetDevice(text, null): %s\n", hr(h));
    CoTaskMemFree(id);
}

static void activation(void)
{
    static const struct { const char *name; const GUID *iid; } all[] = {
        {"IAudioClient", &ID_IAudioClient},
        {"IAudioClient2", &ID_IAudioClient2},
        {"IAudioClient3", &ID_IAudioClient3},
        {"IAudioEndpointVolume", &ID_IAudioEndpointVolume},
        {"IAudioEndpointVolumeEx", &ID_IAudioEndpointVolumeEx},
        {"IAudioMeterInformation", &ID_IAudioMeterInformation},
        {"IAudioSessionManager", &ID_IAudioSessionManager},
        {"IAudioSessionManager2", &ID_IAudioSessionManager2},
        {"IUnknown", &ID_IUnknown},
        {"IMMDevice", &ID_IMMDevice},
        {"IMMEndpoint", &ID_IMMEndpoint},
        {"IAudioRenderClient", &ID_IAudioRenderClient},
        {"IAudioClock", &ID_IAudioClock},
        {"IAudioSessionControl", &ID_IAudioSessionControl},
        {"ISimpleAudioVolume", &ID_ISimpleAudioVolume},
        {"a GUID nobody knows", &SUB_PCM},
    };
    PROPVARIANT none;
    memset(&none, 0, sizeof none);
    for (int i = 0; i < (int)(sizeof all / sizeof all[0]); i++) {
        void *a = FILLED, *b = FILLED;
        HRESULT h = IMMDevice_Activate(was_dev, all[i].iid, CLSCTX_ALL, NULL, &a);
        HRESULT h2 = IMMDevice_Activate(was_dev, all[i].iid, CLSCTX_ALL, &none, &b);
        printf("Activate(%s): %s, %s; with VT_EMPTY: %s", all[i].name, hr(h), left(a), hr(h2));
        if (h == S_OK && h2 == S_OK) {
            void *q = NULL;
            HRESULT h3 = IUnknown_QueryInterface((IUnknown *)a, all[i].iid, &q);
            printf("; another object: %d; as itself: %s", !same_object(a, b), hr(h3));
            drop(q);
        }
        printf("\n");
        drop(a);
        drop(b);
    }
    void *q = FILLED;
    HRESULT h = IMMDevice_Activate(was_dev, &ID_IAudioClient, 0, NULL, &q);
    printf("Activate in no context: %s, %s\n", hr(h), left(q));
    drop(q);
    h = IMMDevice_Activate(was_dev, &ID_IAudioClient, CLSCTX_ALL, NULL, NULL);
    printf("Activate(null): %s\n", hr(h));
    h = IMMDevice_Activate(was_dev, &ID_IMMDevice, CLSCTX_ALL, NULL, NULL);
    printf("Activate(all wrong): %s\n", hr(h));
}

/* The objects may be used on any thread, also one that never called COM. */
static DWORD WINAPI elsewhere(void *results)
{
    HRESULT *h = results;
    IMMDevice *d = NULL;
    void *client = NULL;
    h[0] = IMMDeviceEnumerator_GetDefaultAudioEndpoint(was_enum, eRender, eConsole, &d);
    h[1] = IMMDevice_Activate(was_dev, &ID_IAudioClient, CLSCTX_ALL, NULL, &client);
    drop(client);
    drop(d);
    return 0;
}

static void lifetimes(void)
{
    HRESULT h[2] = {E_FAIL, E_FAIL};
    HANDLE t = CreateThread(NULL, 0, elsewhere, h, 0, NULL);
    DWORD w = WaitForSingleObject(t, 30000);
    printf("on another thread: %lu, %s, %s\n", w, hr(h[0]), hr(h[1]));
    CloseHandle(t);

    IMMDeviceEnumerator_Release(was_enum);
    void *client = NULL;
    HRESULT r = IMMDevice_Activate(was_dev, &ID_IAudioClient, CLSCTX_ALL, NULL, &client);
    printf("Activate after the enumerator: %s\n", hr(r));
    ULONG more = IMMDevice_AddRef(was_dev), less = IMMDevice_Release(was_dev), last = IMMDevice_Release(was_dev);
    printf("device's counts: %lu, %lu, %lu\n", more, less, last);
    if (client) {
        REFERENCE_TIME period = 0;
        r = IAudioClient_GetDevicePeriod((IAudioClient *)client, &period, NULL);
        printf("client after the device: %s, a period: %d\n", hr(r), period > 0);
        last = IAudioClient_Release((IAudioClient *)client);
        printf("client's last release: %lu\n", last);
    }
    r = CoCreateInstance(&ID_Enumerator, NULL, CLSCTX_ALL, &ID_IMMDeviceEnumerator, (void **)&was_enum);
    printf("another enumerator: %s\n", hr(r));
    if (r == S_OK) {
        printf("it lists outputs: %d\n", count(eRender) > 0);
        IMMDeviceEnumerator_Release(was_enum);
    }
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    void *q = FILLED;
    HRESULT h = CoCreateInstance(&ID_Enumerator, NULL, CLSCTX_ALL, &ID_IMMDeviceEnumerator, &q);
    printf("create before CoInitialize: %s, %s\n", hr(h), left(q));
    CoInitializeEx(NULL, COINIT_MULTITHREADED);
    if (!was_open())
        return 1;
    making();
    collections();
    defaults();
    device();
    ids();
    activation();
    lifetimes();
    CoUninitialize();
    return 0;
}
