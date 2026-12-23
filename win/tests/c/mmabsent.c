/* winmm's functions for devices that are not there: recording, MIDI in and
   out, MIDI streams, auxiliary devices and mixers, asked with ids and
   handles that nobody has; which argument is looked at first, which flags
   exist, what is written although the call fails. Then the installable
   drivers, with DriverCallback telling a window, a thread, a function and
   an event, and winmm's "tasks".

   The number of devices is the PC's own business and is not compared: in
   OpOS it is 0 for all five kinds. What would sound or set a volume on
   Windows is in mmoposonly.c. */
// libs: winmm user32
#include <windows.h>
#include <mmsystem.h>
#include <stdio.h>
#include <string.h>

#define NOBODY 9999
#define HANDLE_OF(type) ((type)(UINT_PTR)0x1234)

/* The call and what it answers. */
#define SHOW(call) printf("  %-70s %u\n", #call, (unsigned)(call))

/* Which of the 32 flags change the answer from "no such device". */
#define EACH_FLAG(name, call)              \
    do {                                   \
        int bit;                           \
        printf("  %s, by flag:", name);    \
        for (bit = 0; bit < 32; bit++) {   \
            DWORD flag = 1u << bit;        \
            unsigned r = (unsigned)(call); \
            if (r != MMSYSERR_BADDEVICEID) \
                printf(" %d:%u", bit, r);  \
        }                                  \
        printf("\n");                      \
    } while (0)

/* What an open that fails leaves in the handle, which was 5. */
#define LEAVES(handle, call)                                                    \
    do {                                                                        \
        unsigned r;                                                             \
        handle = (void *)5;                                                     \
        r = (unsigned)(call);                                                   \
        printf("  %-70s %u, handle %d\n", #call, r, (int)(UINT_PTR)(handle));   \
    } while (0)

/* Done, prepared, first or in the queue, last, in the queue or a stream,
   and some that do not exist. */
static const DWORD header_flags[] = {0, 1, 2, 3, 4, 6, 7, 8, 0x10, 0x12, 0x20, 0x22, 0x40, 0x42, 0x80000002};
#define COUNT(a) ((int)(sizeof(a) / sizeof *(a)))

static void recording(void)
{
    WAVEINCAPSA a;
    WAVEINCAPSW w;
    WAVEFORMATEX f = {WAVE_FORMAT_PCM, 2, 44100, 176400, 4, 16, 0};
    WAVEHDR d;
    HWAVEIN h, bad = HANDLE_OF(HWAVEIN);
    MMTIME t;
    UINT id = 55;
    int i;

    printf("recording:\n");
    SHOW(waveInGetDevCapsA(NOBODY, &a, sizeof a));
    SHOW(waveInGetDevCapsW(NOBODY, &w, sizeof w));
    SHOW(waveInGetDevCapsA(NOBODY, NULL, sizeof a));
    SHOW(waveInGetDevCapsW(NOBODY, NULL, sizeof w));
    SHOW(waveInGetDevCapsA(NOBODY, &a, 0));
    SHOW(waveInGetDevCapsW(NOBODY, NULL, 0));
    LEAVES(h, waveInOpen(&h, NOBODY, &f, 0, 0, 0));
    LEAVES(h, waveInOpen(&h, NOBODY, NULL, 0, 0, 0));
    LEAVES(h, waveInOpen(&h, NOBODY, &f, 0, 0, WAVE_FORMAT_QUERY));
    LEAVES(h, waveInOpen(&h, NOBODY, &f, 0x1234, 0, CALLBACK_WINDOW));
    SHOW(waveInOpen(&h, NOBODY, &f, 0, 0, CALLBACK_WINDOW));
    SHOW(waveInOpen(&h, NOBODY, &f, 0x1234, 0, CALLBACK_THREAD));
    SHOW(waveInOpen(&h, NOBODY, &f, 0, 0, CALLBACK_FUNCTION));
    SHOW(waveInOpen(NULL, NOBODY, &f, 0, 0, 0));
    SHOW(waveInOpen(NULL, NOBODY, &f, 0, 0, WAVE_FORMAT_QUERY));
    EACH_FLAG("waveInOpen", waveInOpen(&h, NOBODY, &f, 0, 0, flag));
    SHOW(waveInClose(NULL));
    SHOW(waveInClose(bad));
    SHOW(waveInStart(bad));
    SHOW(waveInStop(bad));
    SHOW(waveInReset(bad));
    SHOW(waveInGetPosition(bad, &t, sizeof t));
    SHOW(waveInGetPosition(bad, &t, 0));
    SHOW(waveInGetPosition(bad, NULL, sizeof t));
    SHOW(waveInGetID(bad, &id));
    SHOW(waveInGetID(bad, NULL));
    SHOW(waveInMessage(bad, 0x7fff, 0, 0));
    printf("  id still %u\n", id);
    memset(&d, 0, sizeof d);
    SHOW(waveInPrepareHeader(bad, NULL, sizeof d));
    SHOW(waveInUnprepareHeader(bad, &d, sizeof d - 1));
    SHOW(waveInAddBuffer(bad, &d, 0));
    printf("  a header's flags: prepare, add, unprepare (and the flags after it)\n");
    for (i = 0; i < COUNT(header_flags); i++) {
        printf("  %lx:", header_flags[i]);
        d.dwFlags = header_flags[i];
        printf(" %u", waveInPrepareHeader(bad, &d, sizeof d));
        printf(" (%lx)", d.dwFlags);
        d.dwFlags = header_flags[i];
        printf(" %u", waveInAddBuffer(bad, &d, sizeof d));
        printf(" (%lx)", d.dwFlags);
        d.dwFlags = header_flags[i];
        printf(" %u", waveInUnprepareHeader(bad, &d, sizeof d));
        printf(" (%lx)\n", d.dwFlags);
    }
}

static void midi_in(void)
{
    MIDIINCAPSA a;
    MIDIINCAPSW w;
    MIDIHDR d;
    HMIDIIN h, bad = HANDLE_OF(HMIDIIN);
    UINT id = 55;
    int i;

    printf("MIDI in:\n");
    SHOW(midiInGetDevCapsA(NOBODY, &a, sizeof a));
    SHOW(midiInGetDevCapsW(NOBODY, &w, sizeof w));
    SHOW(midiInGetDevCapsA(NOBODY, NULL, sizeof a));
    SHOW(midiInGetDevCapsW(NOBODY, &w, 0));
    LEAVES(h, midiInOpen(&h, NOBODY, 0, 0, 0));
    LEAVES(h, midiInOpen(&h, NOBODY, 0x1234, 0, CALLBACK_WINDOW));
    LEAVES(h, midiInOpen(&h, NOBODY, 0, 0, 2));
    SHOW(midiInOpen(&h, NOBODY, 0, 0, CALLBACK_FUNCTION));
    SHOW(midiInOpen(NULL, NOBODY, 0, 0, 2));
    EACH_FLAG("midiInOpen", midiInOpen(&h, NOBODY, 0, 0, flag));
    SHOW(midiInClose(NULL));
    SHOW(midiInClose(bad));
    SHOW(midiInStart(bad));
    SHOW(midiInStop(bad));
    SHOW(midiInReset(bad));
    SHOW(midiInGetID(bad, &id));
    SHOW(midiInGetID(bad, NULL));
    SHOW(midiInMessage(bad, 0, 0, 0));
    memset(&d, 0, sizeof d);
    SHOW(midiInPrepareHeader(bad, NULL, sizeof d));
    SHOW(midiInPrepareHeader(bad, &d, 44));
    SHOW(midiInPrepareHeader(bad, &d, 43));
    SHOW(midiInUnprepareHeader(bad, &d, 43));
    SHOW(midiInAddBuffer(bad, &d, 43));
    printf("  a header's flags: prepare, add, unprepare (and the flags after it)\n");
    for (i = 0; i < COUNT(header_flags); i++) {
        printf("  %lx:", header_flags[i]);
        d.dwFlags = header_flags[i];
        printf(" %u", midiInPrepareHeader(bad, &d, sizeof d));
        printf(" (%lx)", d.dwFlags);
        d.dwFlags = header_flags[i];
        printf(" %u", midiInAddBuffer(bad, &d, sizeof d));
        printf(" (%lx)", d.dwFlags);
        d.dwFlags = header_flags[i];
        printf(" %u", midiInUnprepareHeader(bad, &d, sizeof d));
        printf(" (%lx)\n", d.dwFlags);
    }
}

static void midi_out(void)
{
    static WORD patches[MIDIPATCHSIZE];
    MIDIOUTCAPSA a;
    MIDIOUTCAPSW w;
    MIDIHDR d;
    HMIDIOUT h, bad = HANDLE_OF(HMIDIOUT);
    DWORD volume = 7;
    UINT id = 55;

    printf("MIDI out:\n");
    SHOW(midiOutGetDevCapsA(NOBODY, &a, sizeof a));
    SHOW(midiOutGetDevCapsW(NOBODY, &w, sizeof w));
    SHOW(midiOutGetDevCapsA(NOBODY, NULL, sizeof a));
    SHOW(midiOutGetDevCapsW(NOBODY, &w, 0));
    LEAVES(h, midiOutOpen(&h, NOBODY, 0, 0, 0));
    LEAVES(h, midiOutOpen(&h, NOBODY, 0x1234, 0, CALLBACK_WINDOW));
    LEAVES(h, midiOutOpen(&h, NOBODY, 0x1234, 0, CALLBACK_WINDOW | 1));
    SHOW(midiOutOpen(NULL, NOBODY, 0, 0, 1));
    EACH_FLAG("midiOutOpen", midiOutOpen(&h, NOBODY, 0, 0, flag));
    SHOW(midiOutClose(NULL));
    SHOW(midiOutClose(bad));
    SHOW(midiOutReset(bad));
    SHOW(midiOutGetID(bad, &id));
    SHOW(midiOutGetID(bad, NULL));
    SHOW(midiOutGetVolume((HMIDIOUT)NOBODY, &volume));
    SHOW(midiOutGetVolume((HMIDIOUT)NOBODY, NULL));
    memset(&d, 0, sizeof d);
    SHOW(midiOutPrepareHeader(bad, &d, sizeof d));
    SHOW(midiOutPrepareHeader(bad, NULL, 0));
    SHOW(midiOutUnprepareHeader(bad, &d, sizeof d));
    SHOW(midiOutUnprepareHeader(bad, NULL, 0));
    SHOW(midiOutCachePatches(bad, 0, patches, MIDI_CACHE_ALL));
    SHOW(midiOutCachePatches(bad, 0, NULL, 9));
    SHOW(midiOutCachePatches(bad, 0, patches, 9));
    SHOW(midiOutCacheDrumPatches(bad, 0, patches, MIDI_CACHE_ALL));
    SHOW(midiOutCacheDrumPatches(bad, 0, NULL, 9));
    SHOW(midiOutCacheDrumPatches(bad, 0, patches, 9));
}

static void streams(void)
{
    HMIDISTRM h, bad = HANDLE_OF(HMIDISTRM);
    MIDIPROPTEMPO tempo = {sizeof tempo, 0};
    MMTIME t;
    UINT id = NOBODY;

    printf("MIDI streams:\n");
    LEAVES(h, midiStreamOpen(&h, &id, 1, 0x1234, 0, CALLBACK_WINDOW));
    printf("  id %d\n", (int)id);
    LEAVES(h, midiStreamOpen(&h, &id, 1, 0, 0, 0));
    printf("  id %d\n", (int)id);
    id = NOBODY;
    SHOW(midiStreamOpen(NULL, &id, 1, 0, 0, 0));
    SHOW(midiStreamOpen(&h, NULL, 1, 0, 0, 0));
    SHOW(midiStreamOpen(&h, &id, 0, 0, 0, 0));
    SHOW(midiStreamOpen(&h, &id, 2, 0, 0, 0));
    EACH_FLAG("midiStreamOpen", (id = NOBODY, midiStreamOpen(&h, &id, 1, 0, 0, flag)));
    SHOW(midiStreamClose(NULL));
    SHOW(midiStreamClose(bad));
    SHOW(midiStreamProperty(bad, (BYTE *)&tempo, MIDIPROP_GET | MIDIPROP_TEMPO));
    SHOW(midiStreamProperty(bad, NULL, 0));
    SHOW(midiStreamPosition(bad, &t, sizeof t));
    SHOW(midiStreamPosition(bad, NULL, 0));
    SHOW(midiStreamPause(bad));
    SHOW(midiStreamRestart(bad));
    SHOW(midiStreamStop(bad));
    SHOW(midiConnect(HANDLE_OF(HMIDI), HANDLE_OF(HMIDIOUT), NULL));
    SHOW(midiDisconnect(HANDLE_OF(HMIDI), HANDLE_OF(HMIDIOUT), NULL));
}

static void auxiliary(void)
{
    AUXCAPSA a;
    AUXCAPSW w;
    DWORD volume = 7;

    printf("auxiliary devices:\n");
    SHOW(auxGetDevCapsA(NOBODY, &a, sizeof a));
    SHOW(auxGetDevCapsW(NOBODY, &w, sizeof w));
    SHOW(auxGetDevCapsA(NOBODY, NULL, sizeof a));
    SHOW(auxGetDevCapsW(NOBODY, &w, 0));
    SHOW(auxGetVolume(NOBODY, &volume));
    SHOW(auxGetVolume(NOBODY, NULL));
    SHOW(auxOutMessage(NOBODY, 0x7fff, 0, 0));
}

/* ---------------------------------------------------------- mixers */

/* The answers to queries 0 to 15. */
#define EACH_QUERY(call)                     \
    do {                                     \
        DWORD query;                         \
        printf("  %s:", #call);              \
        for (query = 0; query < 16; query++) \
            printf(" %u", (unsigned)(call)); \
        printf("\n");                        \
    } while (0)

static void mixers(void)
{
    MIXERCAPSA a;
    MIXERCAPSW w;
    HMIXER h, bad = HANDLE_OF(HMIXER);
    HMIXEROBJ none = (HMIXEROBJ)NOBODY;
    MIXERLINEA line_a;
    MIXERLINEW line;
    MIXERCONTROLA control_a;
    MIXERCONTROLW control;
    MIXERLINECONTROLSA controls_a;
    MIXERLINECONTROLSW controls;
    MIXERCONTROLDETAILS details;
    static BYTE values[1024];
    UINT id;
    DWORD i;

    printf("mixers:\n");
    SHOW(mixerGetDevCapsA(NOBODY, &a, sizeof a));
    SHOW(mixerGetDevCapsW(NOBODY, &w, sizeof w));
    SHOW(mixerGetDevCapsA(NOBODY, NULL, sizeof a));
    SHOW(mixerGetDevCapsW(NOBODY, &w, 0));
    LEAVES(h, mixerOpen(&h, NOBODY, 0, 0, 0));
    LEAVES(h, mixerOpen(&h, NOBODY, 0x1234, 0, CALLBACK_WINDOW));
    LEAVES(h, mixerOpen(&h, NOBODY, 0, 0, 1));
    SHOW(mixerOpen(NULL, NOBODY, 0, 0, 1));
    SHOW(mixerOpen(&h, NOBODY, 0x1234, 0, CALLBACK_FUNCTION));
    SHOW(mixerOpen(&h, NOBODY, 0x1234, 0, CALLBACK_THREAD));
    EACH_FLAG("mixerOpen", mixerOpen(&h, NOBODY, 0, 0, flag));
    SHOW(mixerClose(NULL));
    SHOW(mixerClose(bad));
    SHOW(mixerMessage(bad, 0x4000, 0, 0));

    printf("  mixerGetID, by kind of object:");
    for (i = 0; i < 16; i++) {
        id = 5;
        printf(" %u", mixerGetID(none, &id, i << 28));
        printf("%s", id == 5 ? " (id kept)" : id == (UINT)-1 ? "" : " (an id)");
    }
    printf("\n");
    SHOW(mixerGetID(none, NULL, 0));
    SHOW(mixerGetID(none, NULL, 1));
    EACH_FLAG("mixerGetID", mixerGetID(none, &id, flag));

    memset(&line_a, 0, sizeof line_a);
    memset(&line, 0, sizeof line);
    line_a.cbStruct = sizeof line_a;
    line.cbStruct = sizeof line;
    SHOW(mixerGetLineInfoA(none, &line_a, 0));
    SHOW(mixerGetLineInfoW(none, &line, 0));
    SHOW(mixerGetLineInfoW(none, NULL, 0));
    SHOW(mixerGetLineInfoW(HANDLE_OF(HMIXEROBJ), &line, MIXER_OBJECTF_HMIXER));
    printf("  the fields of a line (destination, source, id, component) after each query:\n");
    for (i = 0; i < 6; i++) {
        unsigned r;
        line_a.dwDestination = line_a.dwSource = line_a.dwLineID = line_a.dwComponentType = 1;
        line.dwDestination = line.dwSource = line.dwLineID = line.dwComponentType = 1;
        r = mixerGetLineInfoA(none, &line_a, i);
        printf("  A %u: %d %d %d %d", r, (int)line_a.dwDestination, (int)line_a.dwSource, (int)line_a.dwLineID, (int)line_a.dwComponentType);
        r = mixerGetLineInfoW(none, &line, i);
        printf("; W %u: %d %d %d %d\n", r, (int)line.dwDestination, (int)line.dwSource, (int)line.dwLineID, (int)line.dwComponentType);
    }
    line.dwComponentType = 9; /* there is none */
    line.dwLineID = 1;
    printf("  of no such component: %u", mixerGetLineInfoW(none, &line, MIXER_GETLINEINFOF_COMPONENTTYPE));
    printf(", id %d\n", (int)line.dwLineID);
    EACH_QUERY((line.dwComponentType = 0, mixerGetLineInfoW(none, &line, query)));
    EACH_FLAG("mixerGetLineInfo", mixerGetLineInfoW(none, &line, flag));
    printf("  by component type:");
    for (i = 0; i < 0x1010; i = i == 9 ? 0xfff : i + 1) {
        line.dwComponentType = line_a.dwComponentType = i;
        printf(" %u", mixerGetLineInfoW(none, &line, MIXER_GETLINEINFOF_COMPONENTTYPE));
        printf("%u", mixerGetLineInfoA(none, &line_a, MIXER_GETLINEINFOF_COMPONENTTYPE));
    }
    printf("\n  by target type:");
    for (i = 0; i < 8; i++) {
        line.Target.dwType = line_a.Target.dwType = i;
        printf(" %u", mixerGetLineInfoW(none, &line, MIXER_GETLINEINFOF_TARGETTYPE));
        printf("%u", mixerGetLineInfoA(none, &line_a, MIXER_GETLINEINFOF_TARGETTYPE));
    }
    printf("\n");
    line.cbStruct--;
    line_a.cbStruct--;
    SHOW(mixerGetLineInfoA(none, &line_a, 0));
    SHOW(mixerGetLineInfoW(none, &line, 7));

    memset(&controls_a, 0, sizeof controls_a);
    memset(&controls, 0, sizeof controls);
    controls_a.cbStruct = sizeof controls_a;
    controls_a.cControls = 1;
    controls_a.cbmxctrl = sizeof control_a;
    controls_a.pamxctrl = &control_a;
    controls.cbStruct = sizeof controls;
    controls.cControls = 1;
    controls.cbmxctrl = sizeof control;
    controls.pamxctrl = &control;
    SHOW(mixerGetLineControlsA(none, &controls_a, 0));
    SHOW(mixerGetLineControlsW(none, NULL, 0));
    SHOW(mixerGetLineControlsW(HANDLE_OF(HMIXEROBJ), &controls, MIXER_OBJECTF_HMIXER));
    printf("  the fields of the controls (line, control) after each query:\n");
    for (i = 0; i < 4; i++) {
        unsigned r;
        controls_a.dwLineID = controls_a.dwControlID = controls.dwLineID = controls.dwControlID = 1;
        r = mixerGetLineControlsA(none, &controls_a, i);
        printf("  A %u: %d %d", r, (int)controls_a.dwLineID, (int)controls_a.dwControlID);
        r = mixerGetLineControlsW(none, &controls, i);
        printf("; W %u: %d %d\n", r, (int)controls.dwLineID, (int)controls.dwControlID);
    }
    EACH_QUERY(mixerGetLineControlsW(none, &controls, query));
    EACH_FLAG("mixerGetLineControls", mixerGetLineControlsW(none, &controls, flag));
    controls.cControls = 0;
    printf("  none wanted:\n");
    EACH_QUERY(mixerGetLineControlsW(none, &controls, query));
    controls.cControls = 1;
    controls.cbmxctrl--;
    controls_a.cbmxctrl--;
    printf("  controls too short:\n");
    SHOW(mixerGetLineControlsA(none, &controls_a, 0));
    SHOW(mixerGetLineControlsW(none, &controls, 0));
    controls.cbmxctrl++;
    controls.pamxctrl = NULL;
    printf("  no room for them, then a structure too short:\n");
    SHOW(mixerGetLineControlsW(none, &controls, 0));
    controls.pamxctrl = &control;
    controls.cbStruct--;
    SHOW(mixerGetLineControlsW(none, &controls, 9));

    memset(&details, 0, sizeof details);
    details.cbStruct = sizeof details;
    details.cChannels = 1;
    details.cbDetails = 4;
    details.paDetails = values;
    SHOW(mixerGetControlDetailsA(none, &details, 0));
    SHOW(mixerGetControlDetailsW(none, NULL, 0));
    SHOW(mixerGetControlDetailsW(HANDLE_OF(HMIXEROBJ), &details, MIXER_OBJECTF_HMIXER));
    EACH_QUERY(mixerGetControlDetailsW(none, &details, query));
    details.paDetails = NULL;
    printf("  no room for the values, then a structure too short:\n");
    SHOW(mixerGetControlDetailsW(none, &details, 0));
    details.paDetails = values;
    details.cbStruct--;
    SHOW(mixerGetControlDetailsW(none, &details, 9));
    details.cbStruct++;
    /* A value is a DWORD; the text of a list's entry 72 bytes, or 136. */
    for (i = 0; i < 18; i++) {
        static const DWORD bytes[] = {0, 1, 3, 4, 5, 72, 73, 135, 136, 137, 200};
        DWORD query = i / 9;
        details.cChannels = i / 3 % 3;
        details.cMultipleItems = i % 3;
        printf("  %s, %lu channels, %lu items, by size:", query ? "texts" : "values", details.cChannels, details.cMultipleItems);
        for (id = 0; id < sizeof bytes / sizeof *bytes; id++) {
            details.cbDetails = bytes[id];
            printf(" %u", mixerGetControlDetailsA(none, &details, query));
            printf("/%u", mixerGetControlDetailsW(none, &details, query));
        }
        printf("\n");
    }
}

/* --------------------------------------------------------- drivers */

/* mmddk.h's, which not every compiler has. */
#ifndef DCB_WINDOW
#define DCB_WINDOW 1
#define DCB_TASK 2
#define DCB_FUNCTION 3
#define DCB_EVENT 5
#endif

static LRESULT CALLBACK window_proc(HWND w, UINT m, WPARAM one, LPARAM two)
{
    if (m == MM_WOM_DONE)
        printf("    the window: %x %x %x\n", m, (int)one, (int)two);
    return DefWindowProcA(w, m, one, two);
}

static void CALLBACK told(HDRVR h, UINT m, DWORD_PTR user, DWORD_PTR one, DWORD_PTR two)
{
    printf("    the function: %x %x %x %x %x\n", (int)(UINT_PTR)h, m, (int)user, (int)one, (int)two);
}

static void drivers(void)
{
    HDRVR bad = HANDLE_OF(HDRVR);
    WNDCLASSA c;
    HWND w;
    HANDLE e = CreateEventA(NULL, TRUE, FALSE, NULL);
    DWORD_PTR to[8];
    MSG m;
    UINT i;
    LRESULT r, before = -1;

    printf("drivers:\n");
    SHOW(OpenDriver(L"opos-no-such-driver.dll", NULL, 0) != NULL);
    SHOW(OpenDriver(L"opos-no-such-driver", L"Drivers32", 0) != NULL);
    SHOW(OpenDriver(NULL, NULL, 0) != NULL);
    SHOW(CloseDriver(NULL, 0, 0));
    SHOW(CloseDriver(bad, 0, 0));
    SHOW(SendDriverMessage(bad, DRV_LOAD, 0, 0));
    SHOW(DrvGetModuleHandle(bad) != NULL);
    SHOW(GetDriverModuleHandle(NULL) != NULL);
    printf("  DefDriverProc:");
    for (i = 0; i < 0x10000; i++) {
        r = DefDriverProc(0, bad, i, 1, 2);
        if (r != before)
            printf(" from %x %d", i, (int)r);
        before = r;
    }
    printf("\n");

    memset(&c, 0, sizeof c);
    c.lpfnWndProc = window_proc;
    c.lpszClassName = "mmabsent";
    c.hInstance = GetModuleHandleA(NULL);
    RegisterClassA(&c);
    w = CreateWindowA("mmabsent", "", 0, 0, 0, 1, 1, HWND_MESSAGE, NULL, c.hInstance, NULL);
    memset(to, 0, sizeof to);
    to[0] = to[4] = to[6] = to[7] = (DWORD_PTR)told;
    to[DCB_WINDOW] = (DWORD_PTR)w;
    to[DCB_TASK] = GetCurrentThreadId();
    to[DCB_FUNCTION] = (DWORD_PTR)told;
    to[DCB_EVENT] = (DWORD_PTR)e;
    for (i = 0; i < 16; i++) {
        BOOL done = DriverCallback(to[i & 7], i, HANDLE_OF(HDRVR), MM_WOM_DONE, 0x2222, 0x3333, 0x4444);
        printf("  DriverCallback, kind %u: %d\n", i, done);
        while (PeekMessageA(&m, NULL, 0, 0, PM_REMOVE))
            if (m.hwnd)
                DispatchMessageA(&m);
            else
                printf("    the thread: %x %x %x\n", m.message, (int)m.wParam, (int)m.lParam);
        if (WaitForSingleObject(e, 0) == WAIT_OBJECT_0)
            printf("    the event\n");
        ResetEvent(e);
    }
    SHOW(DriverCallback((DWORD_PTR)told, CALLBACK_FUNCTION, bad, MM_WOM_DONE, 0, 0, 0));
    SHOW(DriverCallback(0, DCB_FUNCTION, bad, MM_WOM_DONE, 0, 0, 0));
    SHOW(DriverCallback(0x1234, DCB_WINDOW, bad, MM_WOM_DONE, 0, 0, 0));
    SHOW(DriverCallback(0x7fff1234, DCB_TASK, bad, MM_WOM_DONE, 0, 0, 0));
    SHOW(DriverCallback(0x1234, DCB_EVENT, bad, MM_WOM_DONE, 0, 0, 0));
    DestroyWindow(w);
    CloseHandle(e);
}

/* ----------------------------------------------------------- tasks */

/* Not all of these are in the headers of every compiler. */
typedef UINT(WINAPI *Create)(LPTHREAD_START_ROUTINE, HANDLE *, DWORD_PTR);
typedef void(WINAPI *Block)(DWORD);
typedef BOOL(WINAPI *Wake)(DWORD);
typedef void(WINAPI *Yield)(void);
typedef DWORD(WINAPI *Number)(void);

static Block block;
static Number current;

static volatile LONG steps;
static volatile DWORD id;

static DWORD WINAPI task(LPVOID started)
{
    MSG m;
    PeekMessageA(&m, NULL, WM_USER, WM_USER, PM_NOREMOVE); /* makes its queue */
    id = current();
    steps = 1;
    SetEvent((HANDLE)started);
    block(id);
    steps = 2;
    return 0;
}

static void tasks(void)
{
    HMODULE winmm = GetModuleHandleA("winmm");
    Create create = (Create)(void *)GetProcAddress(winmm, "mmTaskCreate");
    Wake wake = (Wake)(void *)GetProcAddress(winmm, "mmTaskSignal");
    Yield yield = (Yield)(void *)GetProcAddress(winmm, "mmTaskYield");
    Number version = (Number)(void *)GetProcAddress(winmm, "mmsystemGetVersion");
    HANDLE ended = NULL, started = CreateEventA(NULL, FALSE, FALSE, NULL);
    UINT r;
    DWORD waited;

    block = (Block)(void *)GetProcAddress(winmm, "mmTaskBlock");
    current = (Number)(void *)GetProcAddress(winmm, "mmGetCurrentTask");
    if (!create || !block || !wake || !yield || !current || !version) {
        printf("a function is missing\n");
        return;
    }
    printf("tasks:\n");
    printf("  the multimedia version: %x\n", (unsigned)version());
    printf("  the current task is the thread: %d\n", current() == GetCurrentThreadId());
    yield();
    /* The handle is not the thread's: an event that its end sets. */
    r = create(task, &ended, (DWORD_PTR)started);
    printf("  created: %u, a handle %d", r, ended != NULL);
    printf(", of a thread %d\n", GetThreadId(ended) != 0);
    WaitForSingleObject(started, 5000);
    waited = WaitForSingleObject(ended, 100);
    printf("  blocked: %d, step %ld\n", waited == WAIT_TIMEOUT, steps);
    printf("  signalled: %d", wake(id));
    waited = WaitForSingleObject(ended, 5000);
    printf(", ended: %d, step %ld", waited == WAIT_OBJECT_0, steps);
    printf(", and again: %d\n", WaitForSingleObject(ended, 0) == WAIT_OBJECT_0);
    CloseHandle(ended);
    r = create(task, NULL, (DWORD_PTR)started);
    WaitForSingleObject(started, 5000);
    printf("  without a handle: %u, signalled %d\n", r, wake(id));
    printf("  a task that is not there: %d\n", wake(0x7fff1234));
    CloseHandle(started);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    recording();
    midi_in();
    midi_out();
    streams();
    auxiliary();
    mixers();
    drivers();
    tasks();
    return 0;
}
