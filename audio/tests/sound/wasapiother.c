/* A session of another process: it is announced, plays, and expires when
   its process ends. What is checked here was measured on Windows 11 with
   this program's first form (wasevnt.c): "active" at Start; "inactive" and
   then "expired" when a process ends with its stream running; the states
   0, 1 and 2; two references while a callback is registered, one after.

   The stream is silence. It waits for the kernel's audio: without it every
   process has sessions of its own.
   Prints "wasapiother: done" at the end, or what is wrong and ends with 1. */
// libs: ole32
#include "../../../win/tests/c/helpers/wasapi.h"
#include "helpers/audiodev.h"

static const GUID CHILDS = {0x0b0e5d10, 0x2303, 0x4222, {0x81, 1, 2, 3, 4, 5, 6, 7}};

static int wrong;
#define CHECK(ok)                                                            \
    do {                                                                     \
        if (!(ok)) {                                                         \
            printf("wasapiother: WRONG at line %d: %s\n", __LINE__, #ok);    \
            wrong = 1;                                                       \
        }                                                                    \
    } while (0)

/* An event both processes know. */
static HANDLE signal_named(const char *what, unsigned long parent)
{
    char name[64];
    snprintf(name, sizeof name, "opos-wasapiother-%s-%lu", what, parent);
    return CreateEventA(NULL, TRUE, FALSE, name);
}

static int child(unsigned long parent)
{
    IAudioClient *client = was_client();
    WAVEFORMATEX *mix = NULL;
    HANDLE play = signal_named("play", parent), end = signal_named("end", parent);
    IAudioClient_GetMixFormat(client, &mix);
    if (IAudioClient_Initialize(client, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_NOPERSIST, 2000000, 0, mix, &CHILDS) != S_OK)
        return 1;
    WaitForSingleObject(play, 20000);
    if (IAudioClient_Start(client) != S_OK)
        return 2;
    WaitForSingleObject(end, 20000);
    return 0; /* with the stream running */
}

/* ----------------------------------------------- the session's events -- */

static LONG refs = 1;
static LONG states;
static char told[64];

static HRESULT STDMETHODCALLTYPE ev_query(IAudioSessionEvents *t, REFIID iid, void **out)
{
    (void)iid;
    InterlockedIncrement(&refs);
    *out = t;
    return S_OK;
}
static ULONG STDMETHODCALLTYPE ev_add_ref(IAudioSessionEvents *t) { (void)t; return InterlockedIncrement(&refs); }
static ULONG STDMETHODCALLTYPE ev_release(IAudioSessionEvents *t) { (void)t; return InterlockedDecrement(&refs); }
static HRESULT STDMETHODCALLTYPE ev_text(IAudioSessionEvents *t, LPCWSTR s, LPCGUID c) { (void)t, (void)s, (void)c; return S_OK; }
static HRESULT STDMETHODCALLTYPE ev_volume(IAudioSessionEvents *t, float v, BOOL m, LPCGUID c) { (void)t, (void)v, (void)m, (void)c; return S_OK; }
static HRESULT STDMETHODCALLTYPE ev_channels(IAudioSessionEvents *t, DWORD n, float *v, DWORD w, LPCGUID c) { (void)t, (void)n, (void)v, (void)w, (void)c; return S_OK; }
static HRESULT STDMETHODCALLTYPE ev_group(IAudioSessionEvents *t, LPCGUID g, LPCGUID c) { (void)t, (void)g, (void)c; return S_OK; }
static HRESULT STDMETHODCALLTYPE ev_state(IAudioSessionEvents *t, AudioSessionState s)
{
    (void)t;
    /* One call after the other: nothing else writes. */
    strcat(told, s == AudioSessionStateActive ? "active " : s == AudioSessionStateInactive ? "inactive " : "expired ");
    InterlockedIncrement(&states);
    return S_OK;
}
static HRESULT STDMETHODCALLTYPE ev_gone(IAudioSessionEvents *t, AudioSessionDisconnectReason r) { (void)t, (void)r; return S_OK; }
static IAudioSessionEventsVtbl events_table = {ev_query, ev_add_ref, ev_release, ev_text, ev_text, ev_volume, ev_channels, ev_group, ev_state, ev_gone};
static IAudioSessionEvents events = {&events_table};

/* ------------------------------------------------------- new sessions -- */

static DWORD child_id;
static IAudioSessionControl *volatile announced;

static HRESULT STDMETHODCALLTYPE nw_query(IAudioSessionNotification *t, REFIID iid, void **out)
{
    (void)iid;
    *out = t;
    return S_OK;
}
static ULONG STDMETHODCALLTYPE nw_count(IAudioSessionNotification *t) { (void)t; return 2; }
static HRESULT STDMETHODCALLTYPE nw_created(IAudioSessionNotification *t, IAudioSessionControl *session)
{
    IAudioSessionControl2 *c = NULL;
    DWORD process = 0;
    (void)t;
    IAudioSessionControl_QueryInterface(session, &ID_IAudioSessionControl2, (void **)&c);
    IAudioSessionControl2_GetProcessId(c, &process);
    IAudioSessionControl2_Release(c);
    if (process == child_id && announced == NULL) {
        IAudioSessionControl_AddRef(session);
        announced = session;
    }
    return S_OK;
}
static IAudioSessionNotificationVtbl news_table = {nw_query, nw_count, nw_count, nw_created};
static IAudioSessionNotification news = {&news_table};

/* Waits for so many states (5 s at most), then for one too many. */
static int heard(LONG count, const char *all)
{
    for (int i = 0; i < 500 && states < count; i++)
        Sleep(10);
    Sleep(60);
    if (states == count && strcmp(told, all) == 0)
        return 1;
    printf("wasapiother: told \"%s\", not \"%s\"\n", told, all);
    return 0;
}

static int state(void)
{
    AudioSessionState s = (AudioSessionState)99;
    IAudioSessionControl_GetState(announced, &s);
    return (int)s;
}

int main(int argc, char **argv)
{
    IAudioSessionManager2 *manager = NULL;
    IAudioSessionEnumerator *all = NULL;
    STARTUPINFOA si = {sizeof si};
    PROCESS_INFORMATION pi;
    char path[MAX_PATH], command[MAX_PATH + 32];
    DWORD code = 99;
    setvbuf(stdout, NULL, _IONBF, 0);
    if (!audio_open()) {
        printf("wasapiother: the kernel has no audio devices\n");
        return 1;
    }
    CoInitializeEx(NULL, COINIT_MULTITHREADED);
    if (!was_open())
        return 1;
    if (argc > 2)
        return child(strtoul(argv[2], NULL, 10));

    HANDLE play = signal_named("play", GetCurrentProcessId()), end = signal_named("end", GetCurrentProcessId());
    CHECK(IMMDevice_Activate(was_dev, &ID_IAudioSessionManager2, CLSCTX_ALL, NULL, (void **)&manager) == S_OK);
    /* Windows tells a manager of new sessions once it has enumerated. */
    CHECK(IAudioSessionManager2_GetSessionEnumerator(manager, &all) == S_OK);
    IAudioSessionEnumerator_Release(all);
    GetModuleFileNameA(NULL, path, MAX_PATH);
    snprintf(command, sizeof command, "\"%s\" child %lu", path, GetCurrentProcessId());
    if (!CreateProcessA(path, command, NULL, NULL, FALSE, CREATE_SUSPENDED, NULL, NULL, &si, &pi)) {
        printf("wasapiother: CreateProcess: %lu\n", GetLastError());
        return 1;
    }
    child_id = pi.dwProcessId;
    CHECK(IAudioSessionManager2_RegisterSessionNotification(manager, &news) == S_OK);
    ResumeThread(pi.hThread);
    for (int i = 0; i < 1000 && announced == NULL; i++)
        Sleep(10);
    CHECK(announced != NULL);
    if (announced != NULL) {
        CHECK(IAudioSessionControl_RegisterAudioSessionNotification(announced, &events) == S_OK);
        CHECK(state() == AudioSessionStateInactive && refs == 2);
        SetEvent(play);
        CHECK(heard(1, "active "));
        CHECK(state() == AudioSessionStateActive);
        SetEvent(end);
        CHECK(heard(3, "active inactive expired "));
        CHECK(state() == AudioSessionStateExpired);
        CHECK(IAudioSessionControl_UnregisterAudioSessionNotification(announced, &events) == S_OK && refs == 1);
    }
    SetEvent(play);
    SetEvent(end);
    CHECK(WaitForSingleObject(pi.hProcess, 20000) == WAIT_OBJECT_0);
    CHECK(GetExitCodeProcess(pi.hProcess, &code) && code == 0);
    IAudioSessionManager2_UnregisterSessionNotification(manager, &news);
    printf(wrong ? "wasapiother: something was wrong\n" : "wasapiother: done\n");
    return wrong;
}
