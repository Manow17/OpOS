/* What a WASAPI program sees when the mixer cannot be kept alive: its
   streams are lost. A thread ends audiodg.exe whenever it is there, until
   the kernel gives it up; meanwhile a render client and a loopback client
   run on their events, as programs do. Runs in OpOS only.

   The render client must be woken, then be told
   AUDCLNT_E_DEVICE_INVALIDATED by every method that needs the device; the
   loopback client gets what it has first. A new client plays again.

   Prints "wasapilost: done" at the end, or what is wrong and ends with 1. */
// opos only: it ends the mixer
// libs: ole32
#include "../../../win/tests/c/helpers/wasapi.h"

static int wrong;
#define CHECK(ok)                                                            \
    do {                                                                     \
        if (!(ok)) {                                                         \
            printf("wasapilost: WRONG at line %d: %s\n", __LINE__, #ok);     \
            wrong = 1;                                                       \
        }                                                                    \
    } while (0)

/* ----------------------------------------------------------- the mixer -- */

typedef LONG(NTAPI *Query)(ULONG, void *, ULONG, ULONG *);
static Query query;
static unsigned char list[1 << 20];

/* The mixer's process id, 0 if there is none: SystemProcessInformation's
   entries have the name's length at 0x38, its place at 0x40, the id at
   0x50. */
static DWORD mixer(void)
{
    static const WCHAR name[] = L"audiodg.exe";
    ULONG used = 0, next;
    if (query(5, list, sizeof list, &used) != 0)
        return 0;
    unsigned char *e = list;
    do {
        USHORT length = *(USHORT *)(e + 0x38);
        if (length == sizeof name - 2 && memcmp(*(WCHAR **)(e + 0x40), name, length) == 0)
            return *(DWORD *)(e + 0x50);
        next = *(ULONG *)e;
        e += next;
    } while (next != 0);
    return 0;
}

static volatile LONG enough;
static int ended;

static DWORD WINAPI end_mixers(void *unused)
{
    (void)unused;
    while (!enough) {
        DWORD id = mixer();
        HANDLE p = id != 0 ? OpenProcess(PROCESS_TERMINATE | SYNCHRONIZE, FALSE, id) : NULL;
        if (p != NULL) {
            ended += TerminateProcess(p, 1) != 0;
            WaitForSingleObject(p, 5000);
            CloseHandle(p);
        }
        Sleep(5);
    }
    return 0;
}

/* --------------------------------------------------------- the clients -- */

static HRESULT fill(IAudioClient *c, IAudioRenderClient *r, UINT32 size)
{
    UINT32 padding = 0;
    BYTE *p;
    HRESULT h = IAudioClient_GetCurrentPadding(c, &padding);
    if (h != S_OK || padding == size)
        return h;
    h = IAudioRenderClient_GetBuffer(r, size - padding, &p);
    return h != S_OK ? h : IAudioRenderClient_ReleaseBuffer(r, size - padding, AUDCLNT_BUFFERFLAGS_SILENT);
}

static IAudioClient *client(DWORD flags, HANDLE event, const GUID *service, void **out)
{
    WAVEFORMATEX w = was_format(3, 2, 48000, 32);
    IAudioClient *c = was_client();
    CHECK(was_init(c, AUDCLNT_STREAMFLAGS_EVENTCALLBACK | flags, 2000000, 0, &w) == S_OK);
    CHECK(IAudioClient_SetEventHandle(c, event) == S_OK);
    CHECK(IAudioClient_GetService(c, service, out) == S_OK);
    return c;
}

int main(void)
{
    HANDLE event = CreateEventW(NULL, FALSE, FALSE, NULL), captured = CreateEventW(NULL, FALSE, FALSE, NULL);
    IAudioRenderClient *render = NULL;
    IAudioCaptureClient *capture = NULL;
    IAudioClock *clock = NULL;
    UINT32 size = 0, n = 0;
    UINT64 at = 0;
    BYTE *p;
    setvbuf(stdout, NULL, _IONBF, 0);
    query = (Query)(void *)GetProcAddress(GetModuleHandleW(L"ntdll.dll"), "NtQuerySystemInformation");
    CoInitializeEx(NULL, COINIT_MULTITHREADED);
    if (!was_open())
        return 1;

    IAudioClient *c = client(0, event, &ID_IAudioRenderClient, (void **)&render);
    IAudioClient *l = client(AUDCLNT_STREAMFLAGS_LOOPBACK, captured, &ID_IAudioCaptureClient, (void **)&capture);
    if (wrong)
        return 1;
    CHECK(IAudioClient_GetService(c, &ID_IAudioClock, (void **)&clock) == S_OK);
    IAudioClient_GetBufferSize(c, &size);
    CHECK(fill(c, render, size) == S_OK);
    CHECK(IAudioClient_Start(l) == S_OK && IAudioClient_Start(c) == S_OK);
    CHECK(WaitForSingleObject(captured, 10000) == WAIT_OBJECT_0);
    CHECK(mixer() != 0);

    /* The loop of a program that plays: it only looks when it is woken. */
    HANDLE t = CreateThread(NULL, 0, end_mixers, NULL, 0, NULL);
    HRESULT h = S_OK;
    ULONGLONG t0 = GetTickCount64();
    while (h == S_OK && GetTickCount64() - t0 < 60000) {
        if (WaitForSingleObject(event, 30000) != WAIT_OBJECT_0) {
            CHECK(!"the event of a lost stream");
            break;
        }
        h = fill(c, render, size);
    }
    enough = 1;
    WaitForSingleObject(t, INFINITE);
    printf("wasapilost: lost after %d mixers were ended\n", ended);
    CHECK(h == AUDCLNT_E_DEVICE_INVALIDATED);

    CHECK(IAudioClient_GetCurrentPadding(c, &n) == AUDCLNT_E_DEVICE_INVALIDATED);
    p = (BYTE *)&p;
    CHECK(IAudioRenderClient_GetBuffer(render, 1, &p) == AUDCLNT_E_DEVICE_INVALIDATED && p == NULL);
    CHECK(IAudioClock_GetPosition(clock, &at, NULL) == AUDCLNT_E_DEVICE_INVALIDATED);

    /* What is left in the loopback buffer, 200 ms at most, then the same. */
    int packets = 0;
    while ((h = IAudioCaptureClient_GetNextPacketSize(capture, &n)) == S_OK && n != 0 && packets++ < 100) {
        DWORD flags;
        CHECK(IAudioCaptureClient_GetBuffer(capture, &p, &n, &flags, NULL, NULL) == S_OK);
        CHECK(IAudioCaptureClient_ReleaseBuffer(capture, n) == S_OK);
    }
    CHECK(h == AUDCLNT_E_DEVICE_INVALIDATED);
    CHECK(IAudioClient_Stop(c) == S_OK && IAudioClient_Stop(l) == S_OK);
    IAudioCaptureClient_Release(capture);
    IAudioClock_Release(clock);
    IAudioRenderClient_Release(render);
    CHECK(IAudioClient_Release(c) == 0 && IAudioClient_Release(l) == 0);

    /* What a program does then: a new client, which brings a new mixer. */
    c = client(0, event, &ID_IAudioRenderClient, (void **)&render);
    ResetEvent(event);
    CHECK(fill(c, render, size) == S_OK);
    CHECK(IAudioClient_Start(c) == S_OK);
    for (int i = 0; i < 20 && !wrong; i++) {
        CHECK(WaitForSingleObject(event, 10000) == WAIT_OBJECT_0);
        CHECK(fill(c, render, size) == S_OK);
    }
    CHECK(IAudioClient_Stop(c) == S_OK);
    IAudioRenderClient_Release(render);
    IAudioClient_Release(c);
    printf(wrong ? "wasapilost: something was wrong\n" : "wasapilost: done\n");
    return wrong;
}
