/* The audio client library (opos-audioclient) from a program's side: a
   48 kHz stream of 16-bit stereo silence, kept filled on its event, is taken
   at the pace of the clock, and a stopped one stands still.

   It goes through audioses.dll's OpOSStream* exports, which are OpOS's own.
   Windows has no such thing to compare with, so there this program prints
   what a run without any failure prints: the comparison passes only if
   every step worked in OpOS. So that OpOS cannot pass by lacking the
   exports, their absence counts as Windows only where iphlpapi.dll has no
   OpOSConfigureInterface, another export of OpOS's own.

   Nothing printed depends on the timing; a failure says what it saw.
   Piece 22 removes this program together with the exports. */
#include <windows.h>
#include <stdio.h>

#define RATE 48000
#define RING 4800 /* 100 ms: a loaded host must not starve the stream */
#define FRAME 4
#define EVENTS 50

typedef LONG(WINAPI *open_fn)(DWORD rate, DWORD channels, DWORD bits, DWORD ring, void **stream);
typedef LONG(WINAPI *event_fn)(void *stream, HANDLE event);
typedef LONG(WINAPI *plain_fn)(void *stream);
typedef DWORD(WINAPI *write_fn)(void *stream, const void *data, DWORD frames, DWORD frame);
typedef DWORD(WINAPI *padding_fn)(void *stream);
typedef void(WINAPI *position_fn)(void *stream, ULONGLONG *frames, ULONGLONG *time);
typedef void(WINAPI *close_fn)(void *stream);

static open_fn s_open;
static event_fn s_event;
static plain_fn s_start, s_stop;
static write_fn s_write;
static padding_fn s_padding;
static position_fn s_position;
static close_fn s_close;

static const char zeros[RING * FRAME];

/* The steps, in the order they are printed. */
enum { OPENED, REFUSED, FILLED, STARTED, EVENTS_CAME, KEPT_FILLED, PACE, STOPPED, STANDS_STILL, STEPS };
static const char *const names[STEPS] = {
    "open", "a wrong format is refused", "fill the ring", "start", "the event comes", "every frame is counted once",
    "frames are taken at the clock's pace", "stop", "a stopped stream stands still",
};
static int done[STEPS];
static char seen[STEPS][100];

static FARPROC find(HMODULE m, const char *name, int *missing)
{
    FARPROC p = GetProcAddress(m, name);
    if (p == NULL)
        ++*missing;
    return p;
}

static int in_opos(void)
{
    HMODULE m = LoadLibraryA("iphlpapi.dll");
    return m != NULL && GetProcAddress(m, "OpOSConfigureInterface") != NULL;
}

static void play(void)
{
    void *s = NULL, *none = NULL;
    HANDLE event = CreateEventA(NULL, FALSE, FALSE, NULL);
    ULONGLONG written, first, first_time, last, last_time, again, again_time, due;
    DWORD padding;
    LONG r;
    int i, came = 0;

    r = s_open(RATE, 2, 16, RING, &s);
    done[OPENED] = r == 0 && s != NULL;
    sprintf(seen[OPENED], "%08lx", (unsigned long)r);
    if (!done[OPENED])
        return;
    r = s_open(1, 2, 16, RING, &none);
    done[REFUSED] = r == (LONG)0xC000000D && none == NULL;
    sprintf(seen[REFUSED], "%08lx", (unsigned long)r);

    r = s_event(s, event);
    written = s_write(s, zeros, RING, FRAME);
    padding = s_padding(s);
    done[FILLED] = r == 0 && written == RING && padding == RING && s_write(s, zeros, 1, FRAME) == 0;
    sprintf(seen[FILLED], "event %08lx, %lu written, padding %lu", (unsigned long)r, (unsigned long)written, (unsigned long)padding);

    r = s_start(s);
    done[STARTED] = r == 0;
    sprintf(seen[STARTED], "%08lx", (unsigned long)r);
    s_position(s, &first, &first_time);
    for (i = 0; i < EVENTS; i++) {
        if (WaitForSingleObject(event, 2000) != WAIT_OBJECT_0)
            break;
        came++;
        written += s_write(s, zeros, RING, FRAME);
    }
    done[EVENTS_CAME] = came == EVENTS;
    sprintf(seen[EVENTS_CAME], "%d of %d", came, EVENTS);

    r = s_stop(s);
    done[STOPPED] = r == 0;
    sprintf(seen[STOPPED], "%08lx", (unsigned long)r);
    Sleep(50); /* what was taken is heard to its end */
    s_position(s, &last, &last_time);
    padding = s_padding(s);
    done[KEPT_FILLED] = last + padding == written;
    sprintf(seen[KEPT_FILLED], "%lu heard, %lu left, %lu written", (unsigned long)last, (unsigned long)padding, (unsigned long)written);

    /* Never faster than the clock (but for the period under way), and not
       much slower: where the host holds this program up for longer than the
       ring lasts, some of the time is silence. */
    due = (last_time - first_time) * RATE / 10000000;
    done[PACE] = last_time > first_time && last - first <= due + RATE / 100 && last - first >= due / 2;
    sprintf(seen[PACE], "%lu frames where %lu were due", (unsigned long)(last - first), (unsigned long)due);

    Sleep(50);
    s_position(s, &again, &again_time);
    done[STANDS_STILL] = again == last && s_padding(s) == padding;
    sprintf(seen[STANDS_STILL], "%lu heard, then %lu", (unsigned long)last, (unsigned long)again);
    s_close(s);
    CloseHandle(event);
}

int main(void)
{
    HMODULE m = LoadLibraryA("audioses.dll");
    int i, missing = 0;

    if (m == NULL) {
        printf("no audioses.dll: error %lu\n", (unsigned long)GetLastError());
        return 1;
    }
    s_open = (open_fn)(void *)find(m, "OpOSStreamOpen", &missing);
    s_event = (event_fn)(void *)find(m, "OpOSStreamSetEvent", &missing);
    s_start = (plain_fn)(void *)find(m, "OpOSStreamStart", &missing);
    s_stop = (plain_fn)(void *)find(m, "OpOSStreamStop", &missing);
    s_write = (write_fn)(void *)find(m, "OpOSStreamWrite", &missing);
    s_padding = (padding_fn)(void *)find(m, "OpOSStreamPadding", &missing);
    s_position = (position_fn)(void *)find(m, "OpOSStreamPosition", &missing);
    s_close = (close_fn)(void *)find(m, "OpOSStreamClose", &missing);

    if (missing == 0) {
        play();
    } else if (in_opos()) {
        printf("%d of the OpOSStream exports are missing\n", missing);
        return 1;
    } else {
        for (i = 0; i < STEPS; i++)
            done[i] = 1; /* Windows: what OpOS has to print */
    }
    for (i = 0; i < STEPS; i++) {
        if (done[i])
            printf("%s: ok\n", names[i]);
        else
            printf("%s: FAILED (%s)\n", names[i], seen[i]);
    }
    return 0;
}
