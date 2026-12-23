/* DirectSound's devices: the exports of dsound.dll by name and ordinal,
   GetDeviceID, DirectSoundCreate and DirectSoundCreate8 with every kind of
   GUID and with bad arguments (and what each error leaves in the caller's
   pointer), the enumeration callbacks, the arguments the capture and
   full-duplex functions refuse, and an IDirectSound's GetCaps,
   GetSpeakerConfig, VerifyCertification, SetCooperativeLevel and Compact.

   Left out, because it depends on the PC: the names, modules and GUIDs of
   the real devices and how many there are, the speaker configuration's
   value (the sound card's), and everything that needs a microphone
   (DSDEVID_DefaultCapture, the capture enumeration's entries, working
   capture objects). Left out because it crashes on Windows: pointers that
   are neither NULL nor valid. Nothing is played here. */
// libs: dsound dxguid user32 ole32
#define COBJMACROS
#include <windows.h>
#include <mmsystem.h>
#include <dsound.h>
#include <stdio.h>
#include <string.h>

static const GUID unknown = {0x12345678, 0x1234, 0x1234, {1, 2, 3, 4, 5, 6, 7, 8}};
static const GUID zero;

#define UNTOUCHED ((void *)(ULONG_PTR)0x1111)

static const char *state(void *p)
{
    return p == UNTOUCHED ? "untouched" : p ? "set" : "NULL";
}

static void show(const char *what, HRESULT h)
{
    printf("%s: %08lx\n", what, (unsigned long)h);
}

static void exports(void)
{
    static const struct {
        const char *name;
        int ordinal;
    } list[] = {
        {"DirectSoundCreate", 1},
        {"DirectSoundEnumerateA", 2},
        {"DirectSoundEnumerateW", 3},
        {"DllCanUnloadNow", 4},
        {"DllGetClassObject", 5},
        {"DirectSoundCaptureCreate", 6},
        {"DirectSoundCaptureEnumerateA", 7},
        {"DirectSoundCaptureEnumerateW", 8},
        {"GetDeviceID", 9},
        {"DirectSoundFullDuplexCreate", 10},
        {"DirectSoundCreate8", 11},
        {"DirectSoundCaptureCreate8", 12},
    };
    HMODULE m = GetModuleHandleA("dsound.dll");
    printf("== exports (dsound.dll loaded: %s)\n", m ? "yes" : "no");
    for (int i = 0; i < (int)(sizeof list / sizeof list[0]); i++) {
        FARPROC a = GetProcAddress(m, list[i].name);
        FARPROC b = GetProcAddress(m, (LPCSTR)(ULONG_PTR)list[i].ordinal);
        printf("%s: %s, ordinal %d %s\n", list[i].name, a ? "found" : "missing", list[i].ordinal, a && a == b ? "is it" : "is not it");
    }
    printf("ordinal 13: %s\n", GetProcAddress(m, (LPCSTR)13) ? "found" : "missing");
}

/* The enumeration: entry 0 is printed, of the others only what every PC
   has in common. */
struct seen {
    int count, stop_at, odd;
    GUID guids[32];
};

static BOOL CALLBACK on_device_a(LPGUID g, LPCSTR text, LPCSTR module, LPVOID ctx)
{
    struct seen *s = ctx;
    if (s->count == 0)
        printf("  first: GUID %s, '%s', module '%s'\n", g ? "given" : "NULL", text, module);
    else if (!g || !text[0] || !module[0])
        s->odd++;
    if (g && s->count < 32)
        s->guids[s->count] = *g;
    s->count++;
    return s->count != s->stop_at;
}

static BOOL CALLBACK on_device_w(LPGUID g, LPCWSTR text, LPCWSTR module, LPVOID ctx)
{
    struct seen *s = ctx;
    if (s->count == 0)
        printf("  first: GUID %s, '%ls', module '%ls'\n", g ? "given" : "NULL", text, module);
    else if (!g || !text[0] || !module[0])
        s->odd++;
    if (g && s->count < 32)
        s->guids[s->count] = *g;
    s->count++;
    return s->count != s->stop_at;
}

static struct seen all;

static int listed(const GUID *g)
{
    for (int i = 1; i < all.count && i < 32; i++)
        if (!memcmp(&all.guids[i], g, sizeof *g))
            return 1;
    return 0;
}

static void enumeration(void)
{
    struct seen s;
    HRESULT h;
    printf("== enumeration\n");
    memset(&s, 0, sizeof s);
    h = DirectSoundEnumerateA(on_device_a, &s);
    printf("DirectSoundEnumerateA: %08lx, more than the first: %s, odd ones: %d\n", (unsigned long)h, s.count > 1 ? "yes" : "no", s.odd);
    memset(&all, 0, sizeof all);
    h = DirectSoundEnumerateW(on_device_w, &all);
    printf("DirectSoundEnumerateW: %08lx, as many as A: %s, odd ones: %d\n", (unsigned long)h, all.count == s.count ? "yes" : "no", all.odd);
    memset(&s, 0, sizeof s);
    s.stop_at = 1;
    h = DirectSoundEnumerateA(on_device_a, &s);
    printf("A, FALSE from the first: %08lx, called %d times\n", (unsigned long)h, s.count);
    memset(&s, 0, sizeof s);
    s.stop_at = 2;
    h = DirectSoundEnumerateW(on_device_w, &s);
    printf("W, FALSE from the second: %08lx, called %d times\n", (unsigned long)h, s.count);
    h = DirectSoundEnumerateA(NULL, NULL);
    show("DirectSoundEnumerateA(NULL)", h);
    h = DirectSoundEnumerateW(NULL, NULL);
    show("DirectSoundEnumerateW(NULL)", h);
    h = DirectSoundCaptureEnumerateA(NULL, NULL);
    show("DirectSoundCaptureEnumerateA(NULL)", h);
    h = DirectSoundCaptureEnumerateW(NULL, NULL);
    show("DirectSoundCaptureEnumerateW(NULL)", h);
}

static void device_ids(void)
{
    static const struct {
        const char *name;
        const GUID *guid;
    } list[] = {
        {"NULL", NULL},
        {"GUID_NULL", &zero},
        {"DSDEVID_DefaultPlayback", &DSDEVID_DefaultPlayback},
        {"DSDEVID_DefaultVoicePlayback", &DSDEVID_DefaultVoicePlayback},
        {"unknown", &unknown},
        {"an enumerated one", &all.guids[1]},
    };
    printf("== GetDeviceID, DirectSoundCreate and DirectSoundCreate8\n");
    for (int i = 0; i < (int)(sizeof list / sizeof list[0]); i++) {
        GUID out, filled;
        memset(&filled, 0xcc, sizeof filled);
        out = filled;
        HRESULT h = GetDeviceID(list[i].guid, &out);
        printf("%s: GetDeviceID %08lx (%s)", list[i].name, (unsigned long)h,
               !memcmp(&out, &filled, sizeof out) ? "untouched" : listed(&out) ? "an enumerated device" : "something else");
        IDirectSound *d = UNTOUCHED;
        h = DirectSoundCreate(list[i].guid, &d, NULL);
        printf(", Create %08lx (%s)", (unsigned long)h, state(d));
        if (!h)
            IDirectSound_Release(d);
        IDirectSound8 *e = UNTOUCHED;
        h = DirectSoundCreate8(list[i].guid, &e, NULL);
        printf(", Create8 %08lx (%s)\n", (unsigned long)h, state(e));
        if (!h)
            IDirectSound8_Release(e);
    }
    GUID out;
    show("GetDeviceID(NULL, NULL)", GetDeviceID(NULL, NULL));
    show("GetDeviceID(default, NULL)", GetDeviceID(&DSDEVID_DefaultPlayback, NULL));
    GUID again;
    GetDeviceID(&DSDEVID_DefaultPlayback, &out);
    HRESULT h = GetDeviceID(&out, &again);
    printf("GetDeviceID of the default's own GUID: %08lx, the same: %s\n", (unsigned long)h, !memcmp(&out, &again, sizeof out) ? "yes" : "no");
}

static void bad_arguments(void)
{
    printf("== bad arguments\n");
    IDirectSound8 *real = NULL, *d;
    IDirectSound *o;
    HRESULT h = DirectSoundCreate8(NULL, &real, NULL);
    IUnknown *outer = (IUnknown *)real;
    show("DirectSoundCreate(NULL, NULL, NULL)", DirectSoundCreate(NULL, NULL, NULL));
    show("DirectSoundCreate8(NULL, NULL, NULL)", DirectSoundCreate8(NULL, NULL, NULL));
    show("DirectSoundCreate8(unknown, NULL, NULL)", DirectSoundCreate8(&unknown, NULL, NULL));
    show("DirectSoundCreate8(NULL, NULL, outer)", DirectSoundCreate8(NULL, NULL, outer));
    o = UNTOUCHED;
    h = DirectSoundCreate(NULL, &o, outer);
    printf("DirectSoundCreate(NULL, , outer): %08lx %s\n", (unsigned long)h, state(o));
    d = UNTOUCHED;
    h = DirectSoundCreate8(NULL, &d, outer);
    printf("DirectSoundCreate8(NULL, , outer): %08lx %s\n", (unsigned long)h, state(d));
    d = UNTOUCHED;
    h = DirectSoundCreate8(&unknown, &d, outer);
    printf("DirectSoundCreate8(unknown, , outer): %08lx %s\n", (unsigned long)h, state(d));

    show("DirectSoundCaptureCreate(NULL, NULL, NULL)", DirectSoundCaptureCreate(NULL, NULL, NULL));
    show("DirectSoundCaptureCreate8(NULL, NULL, NULL)", DirectSoundCaptureCreate8(NULL, NULL, NULL));
    IDirectSoundCapture *c = UNTOUCHED;
    h = DirectSoundCaptureCreate(NULL, &c, outer);
    printf("DirectSoundCaptureCreate(NULL, , outer): %08lx %s\n", (unsigned long)h, state(c));
    c = UNTOUCHED;
    h = DirectSoundCaptureCreate8(&unknown, (void *)&c, outer);
    printf("DirectSoundCaptureCreate8(unknown, , outer): %08lx %s\n", (unsigned long)h, state(c));
    c = UNTOUCHED;
    h = DirectSoundCaptureCreate(&unknown, &c, NULL);
    printf("DirectSoundCaptureCreate(unknown): %08lx %s\n", (unsigned long)h, state(c));
    c = UNTOUCHED;
    h = DirectSoundCaptureCreate8(&DSDEVID_DefaultPlayback, (void *)&c, NULL);
    printf("DirectSoundCaptureCreate8(a playback device): %08lx %s\n", (unsigned long)h, state(c));

    /* The unknown capture GUID keeps every microphone out of these. */
    WAVEFORMATEX w = {WAVE_FORMAT_PCM, 1, 8000, 16000, 2, 16, 0};
    DSCBUFFERDESC cd;
    DSBUFFERDESC bd;
    memset(&cd, 0, sizeof cd);
    memset(&bd, 0, sizeof bd);
    cd.dwSize = sizeof cd;
    bd.dwSize = sizeof bd;
    IDirectSoundFullDuplex *f = UNTOUCHED;
    IDirectSoundCaptureBuffer8 *cb = UNTOUCHED;
    IDirectSoundBuffer8 *b = UNTOUCHED;
    HWND wnd = GetDesktopWindow();
    show("DirectSoundFullDuplexCreate(NULLs)", DirectSoundFullDuplexCreate(NULL, NULL, NULL, NULL, NULL, 0, NULL, NULL, NULL, NULL));
    h = DirectSoundFullDuplexCreate(&unknown, NULL, NULL, NULL, wnd, DSSCL_PRIORITY, &f, &cb, &b, NULL);
    printf("full duplex, no descriptions: %08lx %s %s %s\n", (unsigned long)h, state(f), state(cb), state(b));
    h = DirectSoundFullDuplexCreate(&unknown, NULL, &cd, &bd, wnd, DSSCL_PRIORITY, &f, &cb, &b, NULL);
    printf("full duplex, empty descriptions: %08lx %s %s %s\n", (unsigned long)h, state(f), state(cb), state(b));
    cd.dwBufferBytes = bd.dwBufferBytes = 16000;
    cd.lpwfxFormat = bd.lpwfxFormat = &w;
    h = DirectSoundFullDuplexCreate(&unknown, NULL, &cd, &bd, wnd, DSSCL_PRIORITY, &f, &cb, &b, NULL);
    printf("full duplex, unknown capture device: %08lx %s %s %s\n", (unsigned long)h, state(f), state(cb), state(b));
    h = DirectSoundFullDuplexCreate(&unknown, NULL, &cd, &bd, NULL, DSSCL_PRIORITY, &f, &cb, &b, NULL);
    printf("full duplex, no window: %08lx %s\n", (unsigned long)h, state(f));
    h = DirectSoundFullDuplexCreate(&unknown, NULL, &cd, &bd, wnd, 0, &f, &cb, &b, NULL);
    printf("full duplex, level 0: %08lx %s\n", (unsigned long)h, state(f));
    h = DirectSoundFullDuplexCreate(&unknown, NULL, &cd, &bd, wnd, DSSCL_PRIORITY, &f, &cb, &b, outer);
    printf("full duplex, outer: %08lx %s\n", (unsigned long)h, state(f));
    IDirectSound8_Release(real);
}

static void show_caps(const char *what, IDirectSound *d)
{
    DSCAPS c;
    memset(&c, 0xcc, sizeof c);
    c.dwSize = sizeof c;
    HRESULT h = IDirectSound_GetCaps(d, &c);
    printf("GetCaps %s: %08lx size %lu flags %08lx rates %lu..%lu primary %lu\n", what, (unsigned long)h, c.dwSize, c.dwFlags, c.dwMinSecondarySampleRate,
           c.dwMaxSecondarySampleRate, c.dwPrimaryBuffers);
    printf("  mixing %lu %lu %lu free %lu %lu %lu, 3D %lu %lu %lu free %lu %lu %lu\n", c.dwMaxHwMixingAllBuffers, c.dwMaxHwMixingStaticBuffers,
           c.dwMaxHwMixingStreamingBuffers, c.dwFreeHwMixingAllBuffers, c.dwFreeHwMixingStaticBuffers, c.dwFreeHwMixingStreamingBuffers,
           c.dwMaxHw3DAllBuffers, c.dwMaxHw3DStaticBuffers, c.dwMaxHw3DStreamingBuffers, c.dwFreeHw3DAllBuffers, c.dwFreeHw3DStaticBuffers,
           c.dwFreeHw3DStreamingBuffers);
    printf("  memory %lu %lu %lu, rate %lu, CPU %lu, reserved %lu %lu\n", c.dwTotalHwMemBytes, c.dwFreeHwMemBytes, c.dwMaxContigFreeHwMemBytes,
           c.dwUnlockTransferRateHwBuffers, c.dwPlayCpuOverheadSwBuffers, c.dwReserved1, c.dwReserved2);
}

static void level(IDirectSound *d, const char *window, HWND w, DWORD l)
{
    HRESULT h = IDirectSound_SetCooperativeLevel(d, w, l);
    HRESULT c = IDirectSound_Compact(d);
    printf("SetCooperativeLevel(%s, %#lx): %08lx, then Compact: %08lx\n", window, l, (unsigned long)h, (unsigned long)c);
}

static void device(int eight)
{
    IDirectSound *d = NULL;
    HRESULT h;
    if (eight)
        h = DirectSoundCreate8(NULL, (void *)&d, NULL);
    else
        h = DirectSoundCreate(NULL, &d, NULL);
    printf("== a device from DirectSoundCreate%s: %08lx\n", eight ? "8" : "", (unsigned long)h);
    show_caps("before SetCooperativeLevel", d);
    show("GetCaps(NULL)", IDirectSound_GetCaps(d, NULL));
    static const DWORD sizes[] = {0, sizeof(DSCAPS) - 1, sizeof(DSCAPS) + 1, sizeof(DSCAPS) + 4};
    for (int i = 0; i < 4; i++) {
        DWORD raw[sizeof(DSCAPS) / 4 + 4];
        memset(raw, 0, sizeof raw);
        raw[0] = sizes[i];
        h = IDirectSound_GetCaps(d, (DSCAPS *)raw);
        printf("GetCaps with dwSize %lu: %08lx, flags %lx\n", sizes[i], (unsigned long)h, raw[1]);
    }
    DWORD v = 0;
    show("GetSpeakerConfig", IDirectSound_GetSpeakerConfig(d, &v));
    show("GetSpeakerConfig(NULL)", IDirectSound_GetSpeakerConfig(d, NULL));
    if (eight) {
        v = 0x5555;
        h = IDirectSound8_VerifyCertification((IDirectSound8 *)d, &v);
        printf("VerifyCertification: %08lx, %lu\n", (unsigned long)h, v);
        show("VerifyCertification(NULL)", IDirectSound8_VerifyCertification((IDirectSound8 *)d, NULL));
    }
    show("Compact before SetCooperativeLevel", IDirectSound_Compact(d));

    HWND w = CreateWindowA("STATIC", "", WS_OVERLAPPEDWINDOW, 0, 0, 10, 10, NULL, NULL, NULL, NULL);
    HWND child = CreateWindowA("STATIC", "", WS_CHILD, 0, 0, 10, 10, w, NULL, NULL, NULL);
    HWND gone = CreateWindowA("STATIC", "", WS_OVERLAPPEDWINDOW, 0, 0, 10, 10, NULL, NULL, NULL, NULL);
    DestroyWindow(gone);
    level(d, "NULL", NULL, 0);
    level(d, "NULL", NULL, DSSCL_NORMAL);
    level(d, "NULL", NULL, DSSCL_PRIORITY);
    level(d, "hidden", w, 0);
    level(d, "hidden", w, 5);
    level(d, "hidden", w, 8);
    level(d, "hidden", w, 0x80000001);
    level(d, "hidden", w, DSSCL_PRIORITY);
    level(d, "NULL after PRIORITY", NULL, DSSCL_NORMAL);
    level(d, "hidden after PRIORITY", w, 0);
    level(d, "child", child, DSSCL_NORMAL);
    level(d, "not a window", (HWND)(ULONG_PTR)0x1234567, 0);
    level(d, "not a window", (HWND)(ULONG_PTR)0x1234567, DSSCL_PRIORITY);
    level(d, "destroyed", gone, DSSCL_NORMAL);
    level(d, "desktop", GetDesktopWindow(), DSSCL_PRIORITY);
    show_caps("with PRIORITY", d);
    level(d, "hidden", w, DSSCL_PRIORITY);
    DestroyWindow(w);
    show("Compact, the window destroyed", IDirectSound_Compact(d));
    printf("Release: %lu\n", IDirectSound_Release(d));
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    IDirectSound8 *d;
    HRESULT h = DirectSoundCreate8(NULL, &d, NULL);
    if (h == DSERR_NODRIVER) {
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: no sound device\n");
        return 0;
    }
    if (!h)
        IDirectSound8_Release(d);
    exports();
    enumeration();
    device_ids();
    bad_arguments();
    device(0);
    device(1);
    return 0;
}
