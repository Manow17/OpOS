/* What WASAPI tells a program about sessions: IAudioSessionEvents
   (registering, once and twice, with one of two controls; names, icons and
   groupings set by either control, with their context; the state as streams
   start and stop) and IAudioSessionNotification (new sessions). Those of
   another process: audio/tests/sound/wasapiother.c.

   Every callback notes what it was told and which thread told it; the main
   thread prints after it has what it waits for. Compared: what each
   callback is told, in its order, and the references held. Not compared:
   the order between two callbacks, sessions of other programs, how often a
   session is announced again when it starts to play, and the volume's
   events, for no volume is set here. */
// libs: ole32
#include "helpers/wasapi.h"

static const GUID OWN = {0x0b0e5d10, 0x2301, 0x4222, {0x81, 1, 2, 3, 4, 5, 6, 7}};
static const GUID LATER = {0x0b0e5d10, 0x2302, 0x4222, {0x81, 1, 2, 3, 4, 5, 6, 7}};
static const GUID GROUP = {0x0b0e5d10, 0x2304, 0x4222, {0x81, 1, 2, 3, 4, 5, 6, 7}};
static const GUID SETTER = {0x0b0e5d10, 0x2305, 0x4222, {0x81, 1, 2, 3, 4, 5, 6, 7}};
static const GUID NONE;

static DWORD main_thread;
static CRITICAL_SECTION lock;

/* ---- A session's events ------------------------------------------------ */

typedef struct {
    const IAudioSessionEventsVtbl *table;
    LONG refs;
    LONG calls;
    int on_main; /* calls that came on the main thread */
    char log[2048];
} Events;

static void note(IAudioSessionEvents *This, const char *text)
{
    Events *e = (Events *)This;
    EnterCriticalSection(&lock);
    size_t n = strlen(e->log);
    snprintf(e->log + n, sizeof e->log - n, "    %s\n", text);
    e->on_main += GetCurrentThreadId() == main_thread;
    e->calls++;
    LeaveCriticalSection(&lock);
}

static const char *context(const GUID *g)
{
    return !g ? "null" : IsEqualGUID(g, &SETTER) ? "given" : IsEqualGUID(g, &NONE) ? "zeros" : "another";
}

static HRESULT STDMETHODCALLTYPE ev_query(IAudioSessionEvents *This, REFIID id, void **out)
{
    if (!IsEqualGUID(id, &ID_IUnknown) && !IsEqualGUID(id, &ID_IAudioSessionEvents)) {
        *out = NULL;
        return E_NOINTERFACE;
    }
    InterlockedIncrement(&((Events *)This)->refs);
    *out = This;
    return S_OK;
}

static ULONG STDMETHODCALLTYPE ev_add_ref(IAudioSessionEvents *This)
{
    return InterlockedIncrement(&((Events *)This)->refs);
}

static ULONG STDMETHODCALLTYPE ev_release(IAudioSessionEvents *This)
{
    return InterlockedDecrement(&((Events *)This)->refs);
}

static HRESULT STDMETHODCALLTYPE ev_name(IAudioSessionEvents *This, LPCWSTR name, LPCGUID by)
{
    char text[128];
    snprintf(text, sizeof text, "name '%ls', context %s", name ? name : L"(null)", context(by));
    note(This, text);
    return S_OK;
}

static HRESULT STDMETHODCALLTYPE ev_icon(IAudioSessionEvents *This, LPCWSTR path, LPCGUID by)
{
    char text[128];
    snprintf(text, sizeof text, "icon '%ls', context %s", path ? path : L"(null)", context(by));
    note(This, text);
    return S_OK;
}

static HRESULT STDMETHODCALLTYPE ev_volume(IAudioSessionEvents *This, float volume, BOOL mute, LPCGUID by)
{
    (void)volume;
    (void)mute;
    (void)by;
    note(This, "a volume nobody here set");
    return S_OK;
}

static HRESULT STDMETHODCALLTYPE ev_channels(IAudioSessionEvents *This, DWORD count, float *volumes, DWORD changed, LPCGUID by)
{
    (void)count;
    (void)volumes;
    (void)changed;
    (void)by;
    note(This, "channel volumes nobody here set");
    return S_OK;
}

static HRESULT STDMETHODCALLTYPE ev_group(IAudioSessionEvents *This, LPCGUID group, LPCGUID by)
{
    char text[128];
    snprintf(text, sizeof text, "grouping, the one set: %d, context %s", group && IsEqualGUID(group, &GROUP), context(by));
    note(This, text);
    return S_OK;
}

static HRESULT STDMETHODCALLTYPE ev_state(IAudioSessionEvents *This, AudioSessionState state)
{
    note(This, state == AudioSessionStateActive ? "active" : state == AudioSessionStateInactive ? "inactive" : "expired");
    return S_OK;
}

static HRESULT STDMETHODCALLTYPE ev_gone(IAudioSessionEvents *This, AudioSessionDisconnectReason reason)
{
    (void)reason;
    note(This, "disconnected");
    return S_OK;
}

static const IAudioSessionEventsVtbl EVENTS = {ev_query, ev_add_ref, ev_release, ev_name, ev_icon, ev_volume, ev_channels, ev_group, ev_state, ev_gone};

/* Waits for `calls` in all and `refs` left (3 seconds at most), a little
   longer for what should not come, then prints what is new. */
static void told(const char *who, Events *e, LONG calls, LONG refs)
{
    for (int i = 0; i < 300 && (e->calls < calls || e->refs != refs); i++)
        Sleep(10);
    Sleep(60);
    EnterCriticalSection(&lock);
    printf("  %s: %ld calls in all, on the main thread %d, references %ld\n%s", who, e->calls, e->on_main, e->refs, e->log);
    e->log[0] = 0;
    LeaveCriticalSection(&lock);
}

/* ---- New sessions ------------------------------------------------------ */

typedef struct {
    const IAudioSessionNotificationVtbl *table;
    LONG refs;
    DWORD process; /* whose sessions count */
    const WCHAR *tail; /* and how their identifier ends */
    LONG calls;
    IAudioSessionControl *first;
} News;

static HRESULT STDMETHODCALLTYPE nw_query(IAudioSessionNotification *This, REFIID id, void **out)
{
    if (!IsEqualGUID(id, &ID_IUnknown) && !IsEqualGUID(id, &ID_IAudioSessionNotification)) {
        *out = NULL;
        return E_NOINTERFACE;
    }
    InterlockedIncrement(&((News *)This)->refs);
    *out = This;
    return S_OK;
}

static ULONG STDMETHODCALLTYPE nw_add_ref(IAudioSessionNotification *This)
{
    return InterlockedIncrement(&((News *)This)->refs);
}

static ULONG STDMETHODCALLTYPE nw_release(IAudioSessionNotification *This)
{
    return InterlockedDecrement(&((News *)This)->refs);
}

static HRESULT STDMETHODCALLTYPE nw_created(IAudioSessionNotification *This, IAudioSessionControl *session)
{
    News *n = (News *)This;
    IAudioSessionControl2 *c = NULL;
    DWORD process = 0;
    WCHAR *id = NULL;
    IAudioSessionControl_QueryInterface(session, &ID_IAudioSessionControl2, (void **)&c);
    IAudioSessionControl2_GetProcessId(c, &process);
    IAudioSessionControl2_GetSessionIdentifier(c, &id);
    if (process == n->process && id && wcsstr(id, n->tail)) {
        EnterCriticalSection(&lock);
        if (!n->first) {
            n->first = session;
            IAudioSessionControl_AddRef(session);
        }
        n->calls++;
        LeaveCriticalSection(&lock);
    }
    CoTaskMemFree(id);
    IAudioSessionControl2_Release(c);
    return S_OK;
}

static const IAudioSessionNotificationVtbl NEWS = {nw_query, nw_add_ref, nw_release, nw_created};

static int soon(News *n)
{
    for (int i = 0; i < 500 && !n->first; i++)
        Sleep(10);
    return n->first != NULL;
}

static int state(IAudioSessionControl *c)
{
    AudioSessionState s = (AudioSessionState)99;
    HRESULT h = IAudioSessionControl_GetState(c, &s);
    return h == S_OK ? (int)s : -1;
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    CoInitializeEx(NULL, COINIT_MULTITHREADED);
    main_thread = GetCurrentThreadId();
    InitializeCriticalSection(&lock);
    if (!was_open())
        return 0;
    IAudioSessionManager2 *manager = NULL;
    IAudioSessionControl *a = NULL, *b = NULL;
    IMMDevice_Activate(was_dev, &ID_IAudioSessionManager2, CLSCTX_ALL, NULL, (void **)&manager);
    IAudioSessionManager2_GetAudioSessionControl(manager, &OWN, AUDCLNT_STREAMFLAGS_NOPERSIST, &a);
    HRESULT h = IAudioSessionManager2_GetAudioSessionControl(manager, &OWN, AUDCLNT_STREAMFLAGS_NOPERSIST, &b);
    printf("two controls of one session: %s\n", hr(h));

    puts("-- registering");
    Events e1 = {&EVENTS, 1}, e2 = {&EVENTS, 1}, e3 = {&EVENTS, 1};
    IAudioSessionEvents *p1 = (IAudioSessionEvents *)&e1, *p2 = (IAudioSessionEvents *)&e2, *p3 = (IAudioSessionEvents *)&e3;
    HRESULT h1 = IAudioSessionControl_RegisterAudioSessionNotification(a, NULL);
    HRESULT h2 = IAudioSessionControl_UnregisterAudioSessionNotification(a, NULL);
    HRESULT h3 = IAudioSessionControl_UnregisterAudioSessionNotification(a, p1);
    printf("none: %s, unregister none: %s, one never registered: %s\n", hr(h1), hr(h2), hr(h3));
    h1 = IAudioSessionControl_RegisterAudioSessionNotification(a, p1);
    h2 = IAudioSessionControl_RegisterAudioSessionNotification(b, p2);
    printf("first with one control: %s, references %ld; second with the other: %s, references %ld\n", hr(h1), e1.refs, hr(h2), e2.refs);
    h = IAudioSessionControl_UnregisterAudioSessionNotification(b, p1);
    printf("the first from the other control: %s, references %ld\n", hr(h), e1.refs);

    puts("-- names");
    h = IAudioSessionControl_SetDisplayName(a, L"A test of OpOS", &SETTER);
    printf("SetDisplayName: %s\n", hr(h));
    told("first", &e1, 1, 2);
    told("second", &e2, 1, 2);
    h = IAudioSessionControl_SetDisplayName(b, L"A test of OpOS", &SETTER);
    printf("the same name again: %s\n", hr(h));
    told("first", &e1, 1, 2);
    told("second", &e2, 1, 2);
    h = IAudioSessionControl_SetDisplayName(b, L"", NULL);
    printf("no name, no context: %s\n", hr(h));
    told("first", &e1, 2, 2);
    h = IAudioSessionControl_SetIconPath(a, L"C:\\none\\none.dll,-5", &SETTER);
    printf("SetIconPath: %s\n", hr(h));
    told("first", &e1, 3, 2);
    h = IAudioSessionControl_SetGroupingParam(b, &GROUP, &SETTER);
    printf("SetGroupingParam: %s\n", hr(h));
    told("first", &e1, 4, 2);
    told("second", &e2, 4, 2);

    puts("-- twice");
    IAudioSessionControl_RegisterAudioSessionNotification(a, p3);
    h = IAudioSessionControl_RegisterAudioSessionNotification(a, p3);
    printf("again: %s, references %ld\n", hr(h), e3.refs);
    IAudioSessionControl_SetDisplayName(a, L"Twice", &SETTER);
    told("third", &e3, 2, 3);
    h1 = IAudioSessionControl_UnregisterAudioSessionNotification(a, p3);
    LONG refs = e3.refs;
    h2 = IAudioSessionControl_UnregisterAudioSessionNotification(a, p3);
    h3 = IAudioSessionControl_UnregisterAudioSessionNotification(a, p3);
    printf("unregister: %s, references %ld; %s, references %ld; %s\n", hr(h1), refs, hr(h2), e3.refs, hr(h3));

    puts("-- states");
    told("first", &e1, 5, 2);
    IAudioClient *client = was_client();
    WAVEFORMATEX *mix = NULL;
    IAudioClient_GetMixFormat(client, &mix);
    h = IAudioClient_Initialize(client, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_NOPERSIST, 2000000, 0, mix, &OWN);
    printf("Initialize: %s\n", hr(h));
    told("first", &e1, 5, 2);
    h = IAudioClient_Start(client);
    printf("Start: %s\n", hr(h));
    told("first", &e1, 6, 2);
    h = IAudioClient_Stop(client);
    printf("Stop: %s\n", hr(h));
    told("first", &e1, 7, 2);
    IAudioClient_Start(client);
    told("started again", &e1, 8, 2);
    IAudioClient_Release(client);
    told("a running client released", &e1, 9, 2);
    h = IAudioSessionControl_UnregisterAudioSessionNotification(a, p1);
    printf("unregister the first: %s, references %ld\n", hr(h), e1.refs);
    ULONG left = IAudioSessionControl_Release(b);
    printf("the other control released with the second: %lu, references %ld\n", left, e2.refs);
    IAudioSessionControl_SetDisplayName(a, L"Nobody listens", NULL);
    told("first", &e1, 9, 1);
    told("third", &e3, 2, 1);
    printf("the second had none since: %d\n", strstr(e2.log, "Nobody") == NULL);

    puts("-- new sessions");
    News news = {&NEWS, 1, GetCurrentProcessId(), L"-2302-", 0, NULL}, never = {&NEWS, 1, 0, L"", 0, NULL};
    IAudioSessionNotification *pn = (IAudioSessionNotification *)&news;
    h1 = IAudioSessionManager2_RegisterSessionNotification(manager, NULL);
    h2 = IAudioSessionManager2_UnregisterSessionNotification(manager, NULL);
    h3 = IAudioSessionManager2_UnregisterSessionNotification(manager, (IAudioSessionNotification *)&never);
    printf("none: %s, unregister none: %s, one never registered: %s\n", hr(h1), hr(h2), hr(h3));
    h = IAudioSessionManager2_RegisterSessionNotification(manager, pn);
    printf("register: %s, references %ld\n", hr(h), news.refs);
    /* Windows tells a manager about new sessions once it has enumerated. */
    IAudioSessionEnumerator *all = NULL;
    IAudioSessionManager2_GetSessionEnumerator(manager, &all);
    IAudioSessionEnumerator_Release(all);
    IAudioSessionControl *c = NULL;
    h = IAudioSessionManager2_GetAudioSessionControl(manager, &LATER, AUDCLNT_STREAMFLAGS_NOPERSIST, &c);
    int announced = soon(&news);
    printf("a new session: %s, announced: %d, state %d, the caller's own object: %d\n", hr(h), announced, announced ? state(news.first) : -1,
           news.first == c);
    if (news.first)
        IAudioSessionControl_Release(news.first);
    h1 = IAudioSessionManager2_UnregisterSessionNotification(manager, pn);
    for (int i = 0; i < 100 && news.refs != 1; i++)
        Sleep(10);
    h2 = IAudioSessionManager2_UnregisterSessionNotification(manager, pn);
    printf("unregister: %s, references %ld, again: %s\n", hr(h1), news.refs, hr(h2));
    IAudioSessionControl_Release(c);

    IAudioSessionControl_Release(a);
    IAudioSessionManager2_Release(manager);
    CoTaskMemFree(mix);
    return 0;
}
