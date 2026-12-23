/* WASAPI's audio sessions: the session manager, controls of the session
   named by a GUID (each call a new object, all of one session), what a new
   session answers (state, names, identifiers, process), what one control
   sets and another one reads, the enumerator, and the state while streams
   start, stop and go. Only names of a session of this program are set.

   Compared: results, and how the identifiers are built. Not compared: the
   sessions of other programs, and results that only say a pointer was null
   where Windows gives an RPC error or faults. */
// libs: ole32
#include "helpers/wasapi.h"

static const GUID OWN = {0x0b0e5d10, 0x2001, 0x4222, {0x81, 1, 2, 3, 4, 5, 6, 7}};
static const GUID BY_STREAM = {0x0b0e5d10, 0x2002, 0x4222, {0x81, 1, 2, 3, 4, 5, 6, 7}};
static const GUID GROUP = {0x0b0e5d10, 0x2003, 0x4222, {0x81, 1, 2, 3, 4, 5, 6, 7}};
#define OWN_TAIL L"%b{0B0E5D10-2001-4222-8101-020304050607}"
#define BY_STREAM_TAIL L"%b{0B0E5D10-2002-4222-8101-020304050607}"
#define NULL_TAIL L"%b{00000000-0000-0000-0000-000000000000}"

static IAudioSessionManager2 *manager;

static IAudioSessionControl2 *control(const GUID *session)
{
    IAudioSessionControl *c = NULL;
    IAudioSessionControl2 *c2 = NULL;
    HRESULT h = IAudioSessionManager2_GetAudioSessionControl(manager, session, AUDCLNT_STREAMFLAGS_NOPERSIST, &c);
    HRESULT q = h == S_OK ? IAudioSessionControl_QueryInterface(c, &ID_IAudioSessionControl2, (void **)&c2) : h;
    if (h != S_OK || q != S_OK) {
        printf("GetAudioSessionControl: %s, IAudioSessionControl2: %s\n", hr(h), hr(q));
        exit(1);
    }
    IAudioSessionControl_Release(c);
    return c2;
}

static void answers(const char *what, IUnknown *p)
{
    static const struct {
        const char *name;
        const GUID *id;
    } ids[] = {
        {"IUnknown", &ID_IUnknown},
        {"IAudioSessionManager", &ID_IAudioSessionManager},
        {"IAudioSessionManager2", &ID_IAudioSessionManager2},
        {"IAudioSessionControl", &ID_IAudioSessionControl},
        {"IAudioSessionControl2", &ID_IAudioSessionControl2},
        {"ISimpleAudioVolume", &ID_ISimpleAudioVolume},
        {"IChannelAudioVolume", &ID_IChannelAudioVolume},
        {"IAudioMeterInformation", &ID_IAudioMeterInformation},
        {"IAudioStreamVolume", &ID_IAudioStreamVolume},
        {"IAudioSessionEnumerator", &ID_IAudioSessionEnumerator},
        {"IAudioClient", &ID_IAudioClient},
    };
    printf("%s answers", what);
    for (size_t i = 0; i < sizeof ids / sizeof *ids; i++) {
        void *q = NULL;
        if (IUnknown_QueryInterface(p, ids[i].id, &q) == S_OK) {
            printf(" %s", ids[i].name);
            IUnknown_Release((IUnknown *)q);
        }
    }
    printf("\n");
}

static int state(IAudioSessionControl2 *c)
{
    AudioSessionState s = (AudioSessionState)99;
    HRESULT h = IAudioSessionControl2_GetState(c, &s);
    return h == S_OK ? (int)s : -1;
}

/* The state, once it is `want` or two seconds have gone. */
static int state_soon(IAudioSessionControl2 *c, int want)
{
    for (int i = 0; i < 200 && state(c) != want; i++)
        Sleep(10);
    return state(c);
}

static int ends_with(const WCHAR *s, const WCHAR *tail)
{
    size_t n = wcslen(s), t = wcslen(tail);
    return n >= t && wcscmp(s + n - t, tail) == 0;
}

/* `the device's id|the program's path%b{the session's GUID}`, and for the
   instance `|1%b` and the process's id behind that. */
static void identifiers(IAudioSessionControl2 *c, const WCHAR *tail)
{
    WCHAR *device = NULL, *id = NULL, *instance = NULL, path[MAX_PATH], middle[MAX_PATH + 80];
    IMMDevice_GetId(was_dev, &device);
    HRESULT h = IAudioSessionControl2_GetSessionIdentifier(c, &id);
    HRESULT h2 = IAudioSessionControl2_GetSessionInstanceIdentifier(c, &instance);
    printf("  identifier %s, instance %s\n", hr(h), hr(h2));
    if (h != S_OK || h2 != S_OK)
        return;
    GetModuleFileNameW(NULL, path, MAX_PATH);
    swprintf(middle, MAX_PATH + 80, L"%ls%ls", wcsrchr(path, L'\\'), tail);
    size_t n = wcslen(device);
    printf("  begins with the device's id and a bar: %d, a device path: %d, ends with the program and the GUID: %d\n",
           wcsncmp(id, device, n) == 0 && id[n] == L'|', wcsncmp(id + n + 1, L"\\Device\\", 8) == 0, ends_with(id, middle));
    n = wcslen(id);
    swprintf(middle, MAX_PATH + 80, L"|1%%b%lu", GetCurrentProcessId());
    printf("  the instance is the identifier and |1%%b and the process: %d\n", wcsncmp(id, instance, n) == 0 && wcscmp(instance + n, middle) == 0);
    CoTaskMemFree(device);
    CoTaskMemFree(id);
    CoTaskMemFree(instance);
}

static void describe(const char *what, IAudioSessionControl2 *c)
{
    WCHAR *name = NULL, *icon = NULL;
    GUID group = {0};
    DWORD process = 0;
    HRESULT h1 = IAudioSessionControl2_GetDisplayName(c, &name);
    HRESULT h2 = IAudioSessionControl2_GetIconPath(c, &icon);
    HRESULT h3 = IAudioSessionControl2_GetGroupingParam(c, &group);
    HRESULT h4 = IAudioSessionControl2_GetProcessId(c, &process);
    HRESULT h5 = IAudioSessionControl2_IsSystemSoundsSession(c);
    printf("%s: state %d, name %s '%ls', icon %s '%ls'\n", what, state(c), hr(h1), name ? name : L"(null)", hr(h2), icon ? icon : L"(null)");
    printf("  grouping %s, the one set below: %d; process %s, this one: %d; system sounds %s\n", hr(h3), IsEqualGUID(&group, &GROUP), hr(h4),
           process == GetCurrentProcessId(), hr(h5));
    CoTaskMemFree(name);
    CoTaskMemFree(icon);
}

/* How often this program's session with that end is listed, how many
   sessions of the system's sounds there are, and one control of ours. */
static int listed(const WCHAR *tail, int *system, IAudioSessionControl2 **ours)
{
    IAudioSessionEnumerator *e = NULL;
    int count = 0, found = 0;
    *system = 0;
    IAudioSessionManager2_GetSessionEnumerator(manager, &e);
    IAudioSessionEnumerator_GetCount(e, &count);
    for (int i = 0; i < count; i++) {
        IAudioSessionControl *c = NULL;
        IAudioSessionControl2 *c2 = NULL;
        DWORD process = 0;
        WCHAR *id = NULL;
        if (IAudioSessionEnumerator_GetSession(e, i, &c) != S_OK || !c)
            continue;
        IAudioSessionControl_QueryInterface(c, &ID_IAudioSessionControl2, (void **)&c2);
        IAudioSessionControl2_GetProcessId(c2, &process);
        IAudioSessionControl2_GetSessionIdentifier(c2, &id);
        *system += IAudioSessionControl2_IsSystemSoundsSession(c2) == S_OK;
        if (process == GetCurrentProcessId() && id && ends_with(id, tail)) {
            found++;
            if (ours && !*ours) {
                *ours = c2;
                IAudioSessionControl2_AddRef(c2);
            }
        }
        CoTaskMemFree(id);
        IAudioSessionControl2_Release(c2);
        IAudioSessionControl_Release(c);
    }
    IAudioSessionEnumerator_Release(e);
    return found;
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    CoInitializeEx(NULL, COINIT_MULTITHREADED);
    if (!was_open())
        return 0;

    puts("-- the manager");
    IAudioSessionManager *first = NULL;
    HRESULT h = IMMDevice_Activate(was_dev, &ID_IAudioSessionManager, CLSCTX_ALL, NULL, (void **)&first);
    printf("Activate(IAudioSessionManager): %s\n", hr(h));
    h = IMMDevice_Activate(was_dev, &ID_IAudioSessionManager2, CLSCTX_ALL, NULL, (void **)&manager);
    printf("Activate(IAudioSessionManager2): %s, another object: %d\n", hr(h), (void *)first != (void *)manager);
    answers("the manager", (IUnknown *)first);
    ULONG left = IAudioSessionManager_Release(first);
    printf("released: %lu\n", left);
    h = IAudioSessionManager2_GetAudioSessionControl(manager, &OWN, AUDCLNT_STREAMFLAGS_NOPERSIST, NULL);
    printf("GetAudioSessionControl without a place for it: %s\n", hr(h));
    h = IAudioSessionManager2_GetSessionEnumerator(manager, NULL);
    printf("GetSessionEnumerator without a place for it: %s\n", hr(h));

    puts("-- new sessions");
    IAudioSessionControl2 *a = control(&OWN), *b = control(&OWN), *d = control(NULL);
    printf("a control of one session twice: another object: %d\n", a != b);
    answers("a control", (IUnknown *)a);
    describe("own", a);
    identifiers(a, OWN_TAIL);
    describe("no GUID", d);
    identifiers(d, NULL_TAIL);
    GUID g1, g2;
    IAudioSessionControl2_GetGroupingParam(a, &g1);
    IAudioSessionControl2_GetGroupingParam(b, &g2);
    printf("one grouping for both controls: %d\n", IsEqualGUID(&g1, &g2));
    ISimpleAudioVolume *v = NULL;
    h = IAudioSessionManager2_GetSimpleAudioVolume(manager, &OWN, AUDCLNT_STREAMFLAGS_NOPERSIST, &v);
    printf("GetSimpleAudioVolume: %s\n", hr(h));
    answers("the volume", (IUnknown *)v);
    ISimpleAudioVolume_Release(v);

    puts("-- what one control sets");
    h = IAudioSessionControl2_SetDisplayName(a, L"A test of OpOS", NULL);
    HRESULT h2 = IAudioSessionControl2_SetIconPath(a, L"C:\\none\\none.dll,-5", NULL);
    HRESULT h3 = IAudioSessionControl2_SetGroupingParam(a, &GROUP, NULL);
    printf("name %s, icon %s, grouping %s\n", hr(h), hr(h2), hr(h3));
    describe("the other control", b);
    describe("the other session", d);
    h = IAudioSessionControl2_SetDuckingPreference(a, TRUE);
    h2 = IAudioSessionControl2_SetDuckingPreference(a, FALSE);
    printf("SetDuckingPreference: %s %s\n", hr(h), hr(h2));

    puts("-- the enumerator");
    IAudioSessionEnumerator *e = NULL, *e2 = NULL;
    h = IAudioSessionManager2_GetSessionEnumerator(manager, &e);
    IAudioSessionManager2_GetSessionEnumerator(manager, &e2);
    int count = 0, count2 = 0, system = 0;
    h2 = IAudioSessionEnumerator_GetCount(e, &count);
    printf("GetSessionEnumerator: %s, another each time: %d; GetCount: %s, some: %d, without a place: %s\n", hr(h), e != e2, hr(h2), count > 0,
           hr(IAudioSessionEnumerator_GetCount(e, NULL)));
    answers("the enumerator", (IUnknown *)e);
    IAudioSessionControl *s1 = NULL, *s2 = NULL;
    IAudioSessionEnumerator_GetSession(e, 0, &s1);
    IAudioSessionEnumerator_GetSession(e, 0, &s2);
    printf("one enumerator gives one object for a session: %d\n", s1 == s2 && s1);
    answers("a session of it", (IUnknown *)s1);
    IAudioSessionControl_Release(s1);
    IAudioSessionControl_Release(s2);
    IAudioSessionControl2 *ours = NULL;
    int n = listed(OWN_TAIL, &system, &ours);
    printf("own session listed: %d; sessions of system sounds at most one: %d\n", n, system <= 1);
    n = listed(NULL_TAIL, &system, NULL);
    printf("the session without a GUID listed: %d\n", n);
    if (ours) {
        describe("as listed", ours);
        IAudioSessionControl2_Release(ours);
    }
    WAVEFORMATEX *mix = NULL;
    IAudioClient *c = was_client(), *c2 = was_client(), *c3 = was_client();
    IAudioClient_GetMixFormat(c, &mix);
    h = IAudioClient_Initialize(c3, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_NOPERSIST, 2000000, 0, mix, &BY_STREAM);
    n = listed(BY_STREAM_TAIL, &system, NULL);
    printf("Initialize makes a session too: %s, listed: %d\n", hr(h), n);
    IAudioSessionEnumerator_GetCount(e, &count2);
    printf("an old enumerator keeps its count: %d\n", count == count2);
    IAudioSessionEnumerator_Release(e);
    IAudioSessionEnumerator_Release(e2);

    puts("-- states");
    h = IAudioClient_Initialize(c, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_NOPERSIST, 2000000, 0, mix, &OWN);
    h2 = IAudioClient_Initialize(c2, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_NOPERSIST, 2000000, 0, mix, &OWN);
    printf("two streams: %s %s, state %d\n", hr(h), hr(h2), state(b));
    IAudioSessionControl *by_client = NULL;
    IAudioSessionControl2 *q = NULL;
    h = IAudioClient_GetService(c, &ID_IAudioSessionControl, (void **)&by_client);
    IAudioSessionControl_QueryInterface(by_client, &ID_IAudioSessionControl2, (void **)&q);
    describe("the control by GetService", q);
    IAudioClient_Start(c);
    printf("one runs: %d, by GetService: %d, the other session: %d\n", state_soon(b, 1), state_soon(q, 1), state(d));
    IAudioClient_Start(c2);
    IAudioClient_Stop(c);
    Sleep(100);
    printf("the other runs: %d\n", state(b));
    IAudioClient_Stop(c2);
    printf("none runs: %d\n", state_soon(b, 0));
    IAudioClient_Start(c);
    printf("again: %d\n", state_soon(b, 1));
    IAudioSessionControl2_Release(q);
    IAudioSessionControl_Release(by_client);
    IAudioClient_Release(c);
    printf("a running client released: %d\n", state_soon(b, 0));
    IAudioClient_Release(c2);
    IAudioSessionControl2_Release(a);
    IAudioSessionControl2_Release(b);
    Sleep(100);
    n = listed(OWN_TAIL, &system, NULL);
    printf("nothing left of it, still listed: %d\n", n);
    a = control(&OWN);
    describe("opened again", a);

    IAudioSessionControl2_Release(a);
    IAudioSessionControl2_Release(d);
    IAudioClient_Release(c3);
    CoTaskMemFree(mix);
    IAudioSessionManager2_Release(manager);
    return 0;
}
