/* Event-driven streams (AUDCLNT_STREAMFLAGS_EVENTCALLBACK): SetEventHandle
   and Start in every order, wrong handles, and a render loop that writes
   what there is room for each time the event comes, with events that reset
   themselves and events that do not. Compared with Windows on silent
   streams; how often the event comes only within wide bounds. Not compared:
   whether it still comes after Stop (Windows goes on setting it). */
// libs: ole32
#include "helpers/wasapi.h"

#define SHOW(call)                       \
    do {                                 \
        HRESULT h_ = (call);             \
        printf("  %s: %s\n", #call, hr(h_)); \
    } while (0)
#define EVENTS (AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM)

static WAVEFORMATEX format;

static void loop(const char *what, REFERENCE_TIME duration, BOOL manual)
{
    printf("-- %s\n", what);
    IAudioClient *c = was_client();
    IAudioRenderClient *r = NULL;
    HANDLE ev = CreateEventA(NULL, manual, FALSE, NULL);
    UINT32 size = 0, room = 0, pad = 0;
    SHOW(was_init(c, EVENTS, duration, 0, &format));
    SHOW(IAudioClient_SetEventHandle(c, ev));
    SHOW(IAudioClient_GetService(c, &ID_IAudioRenderClient, (void **)&r));
    IAudioClient_GetBufferSize(c, &size);
    BYTE *p = NULL;
    HRESULT h = IAudioRenderClient_GetBuffer(r, size, &p);
    HRESULT g = IAudioRenderClient_ReleaseBuffer(r, size, AUDCLNT_BUFFERFLAGS_SILENT);
    printf("  filled: %s, %s\n", hr(h), hr(g));
    printf("  set before Start: %d\n", WaitForSingleObject(ev, 50) == WAIT_OBJECT_0);
    ULONGLONG t0 = GetTickCount64();
    SHOW(IAudioClient_Start(c));
    int came = 0, failed = 0, wrote = 0;
    for (int i = 0; i < 50; i++) {
        if (WaitForSingleObject(ev, 5000) != WAIT_OBJECT_0)
            break;
        came++;
        if (manual)
            ResetEvent(ev);
        failed |= IAudioClient_GetCurrentPadding(c, &pad) != S_OK;
        room = size - pad;
        if (room == 0)
            continue;
        failed |= IAudioRenderClient_GetBuffer(r, room, &p) != S_OK;
        failed |= IAudioRenderClient_ReleaseBuffer(r, room, AUDCLNT_BUFFERFLAGS_SILENT) != S_OK;
        wrote += room;
    }
    ULONGLONG took = GetTickCount64() - t0;
    printf("  events: %d, failed: %d, wrote more than the buffer: %d\n", came, failed, wrote > (int)size);
    printf("  not faster than half a period: %d\n", took >= 250);
    SHOW(IAudioClient_Stop(c));
    SHOW(IAudioClient_Reset(c));
    ResetEvent(ev);
    SHOW(IAudioClient_Start(c));
    printf("  comes again: %d\n", WaitForSingleObject(ev, 5000) == WAIT_OBJECT_0);
    SHOW(IAudioClient_Stop(c));
    IAudioRenderClient_Release(r);
    printf("  last reference: %lu left\n", IAudioClient_Release(c));
    CloseHandle(ev);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    CoInitializeEx(NULL, COINIT_MULTITHREADED);
    if (!was_open())
        return 0;
    format = was_format(3, 2, 48000, 32);
    HANDLE ev = CreateEventA(NULL, FALSE, FALSE, NULL), other = CreateEventA(NULL, FALSE, FALSE, NULL);

    printf("-- a stream without events\n");
    IAudioClient *c = was_client();
    SHOW(IAudioClient_SetEventHandle(c, ev));
    SHOW(IAudioClient_SetEventHandle(c, NULL));
    SHOW(was_init(c, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, 1000000, 0, &format));
    SHOW(IAudioClient_SetEventHandle(c, ev));
    SHOW(IAudioClient_SetEventHandle(c, NULL));
    SHOW(IAudioClient_Start(c));
    printf("  set: %d\n", WaitForSingleObject(ev, 50) == WAIT_OBJECT_0);
    SHOW(IAudioClient_Stop(c));
    IAudioClient_Release(c);

    printf("-- a stream with events\n");
    c = was_client();
    SHOW(was_init(c, EVENTS, 0, 0, &format));
    SHOW(IAudioClient_Start(c));
    SHOW(IAudioClient_Stop(c));
    SHOW(IAudioClient_Reset(c));
    SHOW(IAudioClient_SetEventHandle(c, NULL));
    SHOW(IAudioClient_SetEventHandle(c, (HANDLE)(ULONG_PTR)0x7FFF0));
    SHOW(IAudioClient_Start(c));
    SHOW(IAudioClient_SetEventHandle(c, ev));
    SHOW(IAudioClient_SetEventHandle(c, ev));
    SHOW(IAudioClient_SetEventHandle(c, other));
    SHOW(IAudioClient_SetEventHandle(c, NULL));
    SHOW(IAudioClient_Start(c));
    SHOW(IAudioClient_SetEventHandle(c, other));
    printf("  the first one comes: %d\n", WaitForSingleObject(ev, 5000) == WAIT_OBJECT_0);
    printf("  the other does not: %d\n", WaitForSingleObject(other, 50) == WAIT_TIMEOUT);
    SHOW(IAudioClient_Stop(c));
    IAudioClient_Release(c);

    printf("-- the program's handle closed\n");
    HANDLE again = NULL;
    DuplicateHandle(GetCurrentProcess(), other, GetCurrentProcess(), &again, 0, FALSE, DUPLICATE_SAME_ACCESS);
    c = was_client();
    SHOW(was_init(c, EVENTS, 0, 0, &format));
    SHOW(IAudioClient_SetEventHandle(c, other));
    CloseHandle(other);
    SHOW(IAudioClient_Start(c));
    printf("  still comes: %d\n", WaitForSingleObject(again, 5000) == WAIT_OBJECT_0);
    SHOW(IAudioClient_Stop(c));
    IAudioClient_Release(c);
    CloseHandle(again);
    CloseHandle(ev);

    loop("the smallest buffer", 0, FALSE);
    loop("100 ms, an event reset by hand", 1000000, TRUE);
    return 0;
}
