/* ActivateAudioInterfaceAsync: the class of outputs and a device's own
   interface path, which interfaces each gives, paths that lead nowhere, a
   handler that is not agile, missing arguments, the operation object and
   its result asked again later, letting go of it early, and the counts of
   the handler's references.
   Not compared: how long it takes, and what GetActivateResult says before
   the handler was called (a race). Nothing is played. */
// libs: ole32 mmdevapi
#include "helpers/wasapi.h"

WAS_ID(ID_Operation, 0x72A22D78, 0xCDE4, 0x431D, 0xB8, 0xCC, 0x84, 0x3A, 0x71, 0x19, 0x9B, 0x6D);
WAS_ID(ID_Handler, 0x41D949AB, 0x9862, 0x444A, 0x80, 0xF6, 0xC2, 0x61, 0x33, 0x4D, 0xA5, 0xEB);

#define FILLED ((void *)(ULONG_PTR)0x55)
#define OUTPUTS L"{E6327CAD-DCEC-4949-AE8A-991E976A79D2}"

typedef struct {
    IActivateAudioInterfaceCompletionHandler itf;
    LONG refs, calls;
    int agile;
    HRESULT answer; /* what ActivateCompleted returns */
    HANDLE done;
    DWORD thread;
    void *operation;
    HRESULT got, result;
    void *object;
} Handler;

static HRESULT STDMETHODCALLTYPE query(IActivateAudioInterfaceCompletionHandler *t, REFIID iid, void **out)
{
    Handler *h = (Handler *)t;
    if (!IsEqualGUID(iid, &ID_IUnknown) && !IsEqualGUID(iid, &ID_Handler) && !(h->agile && IsEqualGUID(iid, &ID_IAgileObject))) {
        *out = NULL;
        return E_NOINTERFACE;
    }
    InterlockedIncrement(&h->refs);
    *out = t;
    return S_OK;
}
static ULONG STDMETHODCALLTYPE add_ref(IActivateAudioInterfaceCompletionHandler *t)
{
    return InterlockedIncrement(&((Handler *)t)->refs);
}
static ULONG STDMETHODCALLTYPE release(IActivateAudioInterfaceCompletionHandler *t)
{
    return InterlockedDecrement(&((Handler *)t)->refs);
}
static HRESULT STDMETHODCALLTYPE completed(IActivateAudioInterfaceCompletionHandler *t, IActivateAudioInterfaceAsyncOperation *op)
{
    Handler *h = (Handler *)t;
    h->thread = GetCurrentThreadId();
    h->operation = op;
    h->got = op->lpVtbl->GetActivateResult(op, &h->result, (IUnknown **)&h->object);
    InterlockedIncrement(&h->calls);
    SetEvent(h->done);
    return h->answer;
}
static IActivateAudioInterfaceCompletionHandlerVtbl table = {query, add_ref, release, completed};

static void prepare(Handler *h)
{
    memset(h, 0, sizeof *h);
    h->itf.lpVtbl = &table;
    h->refs = 1;
    h->agile = 1;
    h->result = h->got = E_FAIL;
    h->object = FILLED;
    h->done = CreateEventW(NULL, TRUE, FALSE, NULL);
}

/* The last references go on Windows's thread, a moment after the call. */
static LONG settled(Handler *h)
{
    for (int i = 0; i < 1000 && h->refs != 1; i++)
        Sleep(10);
    return h->refs;
}

static void drop(void *p)
{
    if (p && p != FILLED)
        IUnknown_Release((IUnknown *)p);
}

static const char *left(const void *p)
{
    return !p ? "null" : p == FILLED ? "untouched" : "set";
}

static void activate(const char *what, LPCWSTR path, const GUID *iid)
{
    Handler h;
    IActivateAudioInterfaceAsyncOperation *op = NULL;
    prepare(&h);
    HRESULT r = ActivateAudioInterfaceAsync(path, iid, NULL, &h.itf, &op);
    printf("%s: %s, operation %s\n", what, hr(r), left(op));
    if (r == S_OK) {
        DWORD w = WaitForSingleObject(h.done, 30000);
        printf("  called: %d, on another thread: %d, with the same operation: %d, result %s %s, object %s\n",
               w == WAIT_OBJECT_0, h.thread != GetCurrentThreadId(), h.operation == op, hr(h.got), hr(h.result), left(h.object));
        void *again = FILLED;
        HRESULT result = E_FAIL;
        r = op->lpVtbl->GetActivateResult(op, &result, (IUnknown **)&again);
        printf("  asked again: %s %s, same object: %d\n", hr(r), hr(result), again == h.object);
        if (h.object && h.object != FILLED) {
            void *q = NULL;
            r = IUnknown_QueryInterface((IUnknown *)h.object, iid, &q);
            printf("  it is what was asked for: %s\n", hr(r));
            drop(q);
        }
        drop(again);
        drop(h.object);
        drop(op);
        LONG refs = settled(&h);
        printf("  calls: %ld, handler's count at the end: %ld\n", h.calls, refs);
    }
    CloseHandle(h.done);
}

static void refused(void)
{
    Handler h;
    void *op = FILLED;
    prepare(&h);
    h.agile = 0;
    HRESULT r = ActivateAudioInterfaceAsync(OUTPUTS, &ID_IAudioClient, NULL, &h.itf, (void *)&op);
    printf("handler not agile: %s, operation %s\n", hr(r), left(op));
    h.agile = 1;
    r = ActivateAudioInterfaceAsync(NULL, &ID_IAudioClient, NULL, &h.itf, (void *)&op);
    printf("no path: %s\n", hr(r));
    r = ActivateAudioInterfaceAsync(OUTPUTS, &ID_IAudioClient, NULL, NULL, (void *)&op);
    printf("no handler: %s\n", hr(r));
    r = ActivateAudioInterfaceAsync(OUTPUTS, &ID_IAudioClient, NULL, &h.itf, NULL);
    printf("no operation: %s\n", hr(r));
    r = ActivateAudioInterfaceAsync(NULL, &ID_IAudioClient, NULL, NULL, NULL);
    printf("nothing: %s\n", hr(r));
    LONG refs = settled(&h);
    printf("calls: %ld, handler's count: %ld\n", h.calls, refs);
    CloseHandle(h.done);
}

static void operation(void)
{
    Handler h;
    IActivateAudioInterfaceAsyncOperation *op = NULL;
    prepare(&h);
    h.answer = E_FAIL; /* is ignored */
    HRESULT r = ActivateAudioInterfaceAsync(OUTPUTS, &ID_IAudioClient, NULL, &h.itf, &op);
    if (r != S_OK) {
        printf("no operation: %s\n", hr(r));
        return;
    }
    void *a = FILLED, *b = FILLED;
    HRESULT ra = op->lpVtbl->QueryInterface(op, &ID_Operation, &a), rb = op->lpVtbl->QueryInterface(op, &ID_IAudioClient, &b);
    printf("operation as itself: %s, as a client: %s, %s\n", hr(ra), hr(rb), left(b));
    drop(a);
    drop(op); /* the caller's; the call still comes */
    DWORD w = WaitForSingleObject(h.done, 30000);
    LONG refs = settled(&h);
    printf("let go early: called: %d, %s %s, handler's count: %ld\n", w == WAIT_OBJECT_0, hr(h.got), hr(h.result), refs);
    if (h.object && h.object != FILLED) {
        WAVEFORMATEX *mix = NULL;
        r = IAudioClient_GetMixFormat((IAudioClient *)h.object, &mix);
        printf("the client works: %s\n", hr(r));
        CoTaskMemFree(mix);
        ULONG last = IAudioClient_Release((IAudioClient *)h.object);
        printf("its last release: %lu\n", last);
    }
    CloseHandle(h.done);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    Handler h;
    void *op = FILLED;
    prepare(&h);
    HRESULT r = ActivateAudioInterfaceAsync(OUTPUTS, &ID_IAudioClient, NULL, &h.itf, (void *)&op);
    printf("before CoInitialize: %s, operation %s, calls %ld\n", hr(r), left(op), h.calls);

    CoInitializeEx(NULL, COINIT_MULTITHREADED);
    if (!was_open())
        return 1;
    activate("outputs", OUTPUTS, &ID_IAudioClient);
    activate("outputs in small letters", L"{e6327cad-dcec-4949-ae8a-991e976a79d2}", &ID_IAudioClient);
    activate("outputs, IAudioClient3", OUTPUTS, &ID_IAudioClient3);
    activate("outputs, IAudioEndpointVolume", OUTPUTS, &ID_IAudioEndpointVolume);
    activate("outputs, wrong interface", OUTPUTS, &ID_IMMDevice);

    LPWSTR id = NULL;
    IMMDevice_GetId(was_dev, &id);
    if (id && wcslen(id) < 100) {
        WCHAR path[200] = L"\\\\?\\SWD#MMDEVAPI#";
        wcscat(path, id);
        activate("a path without its class", path, &ID_IAudioClient);
        wcscat(path, L"#{e6327cad-dcec-4949-ae8a-991e976a79d2}");
        activate("the device's path", path, &ID_IAudioClient);
        activate("the device's path, IAudioEndpointVolume", path, &ID_IAudioEndpointVolume);
        activate("the device's path, wrong interface", path, &ID_IMMDevice);
        activate("the device's id", id, &ID_IAudioClient);
    }
    CoTaskMemFree(id);
    activate("another class", L"{00000000-0000-0000-0000-000000000000}", &ID_IAudioClient);
    activate("text", L"speakers", &ID_IAudioClient);
    activate("text, wrong interface", L"speakers", &ID_IMMDevice);
    activate("empty", L"", &ID_IAudioClient);
    refused();
    operation();
    IMMDevice_Release(was_dev);
    IMMDeviceEnumerator_Release(was_enum);
    CoUninitialize();
    return 0;
}
