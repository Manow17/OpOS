/* Plays into the audio mixer without any audio DLL: opens the kernel's
   audio devices itself, writes the rings of its streams by hand and says
   what the mixer told it. The harness (xtask/src/sound/mixer.rs) knows the
   same samples and looks for them in the recording. Runs in OpOS only.

     mixplay exact     one stream, 3 s
     mixplay sum       five streams at once, some at half volume
     mixplay harm      a stream while other programs misbehave ("bad ...")
     mixplay hogs      a stream while busy threads want every processor
     mixplay idle      1 s, silence for 16 s, 1 s
     mixplay latency   from the write of a period to its being heard

   Prints a line "mixplay: ..." for every fact a check needs and
   "mixplay: done" at the end; what fails is printed with its status and
   ends the program with 1. */
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/* ---------------------------------------- win/abi/src/audio.rs, in C ---- */

typedef unsigned char u8;
typedef unsigned int u32;
typedef unsigned long long u64;

#define CODE(f) ((0x8001u << 16) | ((f) << 2) | 3)
#define OUTPUTS CODE(1)
#define START CODE(3)
#define STOP CODE(4)
#define FORMAT CODE(16)
#define EVENT CODE(17)
#define VOLUME CODE(19)
#define INFO CODE(20)
#define SET_MASTER CODE(33)
#define SET_SESSION CODE(34)

#define RATE 48000
#define PERIOD 480
#define MAX_OUTPUTS 8
#define MAX_CHANNELS 8
#define KIND_NULL 0
#define SAMPLE_I16 2
#define SAMPLE_F32 5
#define RING_DATA 4096
#define RUNNING 1

typedef struct { u32 id, kind, plugged, rates, bits; int quietest, loudest; u32 reserved; WCHAR name[64]; } Output;
typedef struct { u32 serial, count; Output outputs[MAX_OUTPUTS]; } Outputs;
typedef struct { u32 rate, channels, mask, sample, ring, flags; u8 session[16]; } StreamFormat;
typedef struct { u64 section; u32 bytes, frame, id, reserved; } StreamOpened;
typedef struct { volatile LONG64 written; u64 pad[7]; volatile LONG64 read; } Ring;
typedef struct { u64 played, time, starved; u32 state, reserved; } StreamInfo;
typedef struct { float volume; u32 muted; } Level;
typedef struct { u8 id[16]; u32 process, reserved; Level level; } SessionLevel;

#define SIZE(type, size) typedef char size_of_##type[sizeof(type) == (size) ? 1 : -1]
SIZE(Output, 160);
SIZE(Outputs, 1288);
SIZE(StreamFormat, 40);
SIZE(StreamOpened, 24);
SIZE(Ring, 72);
SIZE(StreamInfo, 32);
SIZE(Level, 8);
SIZE(SessionLevel, 32);

/* ------------------------------------------------ ntdll, by hand ---- */

typedef LONG Status;
typedef struct { USHORT length, room; WCHAR *text; } Name;
typedef struct { ULONG length; HANDLE root; Name *name; ULONG attributes; void *security, *quality; } Attributes;
typedef struct { ULONG_PTR status, information; } Result;

static Status(NTAPI *create_file)(HANDLE *, ACCESS_MASK, Attributes *, Result *, LARGE_INTEGER *, ULONG, ULONG, ULONG, ULONG, void *, ULONG);
static Status(NTAPI *control_file)(HANDLE, HANDLE, void *, void *, Result *, ULONG, void *, ULONG, void *, ULONG);

/* The programs `harm` started: they must not outlive it. */
static HANDLE children[4];

static void give_up(void)
{
    for (int i = 0; i < 4; i++)
        if (children[i])
            TerminateProcess(children[i], 1);
    ExitProcess(1);
}

static void fail(const char *what, Status s)
{
    printf("mixplay: FAILED %s: status %#010lx\n", what, (unsigned long)s);
    give_up();
}

static void fail_error(const char *what)
{
    printf("mixplay: FAILED %s: error %lu\n", what, GetLastError());
    give_up();
}

static void waits_for(const char *what)
{
    printf("OPOS-WAITS: %s\n", what);
    ExitProcess(0);
}

static Status open_device(WCHAR *path, HANDLE *h)
{
    Name name;
    Attributes a;
    Result r;
    name.length = name.room = (USHORT)(wcslen(path) * sizeof(WCHAR));
    name.text = path;
    memset(&a, 0, sizeof a);
    a.length = sizeof a;
    a.name = &name;
    a.attributes = 0x40; /* OBJ_CASE_INSENSITIVE */
    /* FILE_OPEN, FILE_SYNCHRONOUS_IO_NONALERT. */
    return create_file(h, GENERIC_READ | GENERIC_WRITE | SYNCHRONIZE, &a, &r, NULL, 0, FILE_SHARE_READ | FILE_SHARE_WRITE, 1, 0x20, NULL, 0);
}

static void ask(const char *what, HANDLE h, u32 code, void *in, u32 in_bytes, void *out, u32 out_bytes)
{
    Result r;
    Status s = control_file(h, NULL, NULL, NULL, &r, code, in, in_bytes, out, out_bytes);
    if (s != 0)
        fail(what, s);
}

/* The time INFO is told in: QueryPerformanceCounter's, in 100 ns. */
static u64 now(void)
{
    LARGE_INTEGER t, f;
    QueryPerformanceCounter(&t);
    QueryPerformanceFrequency(&f);
    u64 q = (u64)t.QuadPart, hz = (u64)f.QuadPart;
    return q / hz * 10000000 + q % hz * 10000000 / hz;
}

/* ------------------------------------------------------- samples ---- */

/* xorshift32, written the same way in the harness. Its state is never 0,
   so no frame is silence. */
typedef struct { u32 x; } Noise;

static Noise noise(u32 seed)
{
    Noise n;
    n.x = seed * 0x9E3779B9u;
    return n;
}

/* The next frame: left in the low half, right in the high one. */
static u32 next(Noise *n)
{
    n->x ^= n->x << 13;
    n->x ^= n->x >> 17;
    n->x ^= n->x << 5;
    return n->x;
}

/* ------------------------------------------------------- streams ---- */

static HANDLE control;

typedef struct {
    HANDLE device, event;
    Ring *ring;
    u8 *data;
    u32 frames, frame; /* of the ring; bytes of one */
    u64 written;
} Stream;

/* A stream, stopped, with its auto-reset event. */
static void open_stream(Stream *s, u32 channels, u32 sample, u32 ring, const u8 *session)
{
    StreamFormat f;
    StreamOpened o;
    Status st = open_device(L"\\Device\\Audio\\Stream", &s->device);
    if (st != 0)
        fail("opening a stream", st);
    memset(&f, 0, sizeof f);
    f.rate = RATE;
    f.channels = channels;
    f.sample = sample;
    f.ring = ring;
    if (session)
        memcpy(f.session, session, sizeof f.session);
    ask("FORMAT", s->device, FORMAT, &f, sizeof f, &o, sizeof o);
    s->ring = MapViewOfFile((HANDLE)(ULONG_PTR)o.section, FILE_MAP_READ | FILE_MAP_WRITE, 0, 0, o.bytes);
    if (!s->ring)
        fail_error("mapping a ring");
    CloseHandle((HANDLE)(ULONG_PTR)o.section);
    s->data = (u8 *)s->ring + RING_DATA;
    s->frames = ring;
    s->frame = o.frame;
    s->written = 0;
    s->event = CreateEventA(NULL, FALSE, FALSE, NULL);
    if (!s->event)
        fail_error("CreateEvent");
    u64 event = (u64)(ULONG_PTR)s->event;
    ask("EVENT", s->device, EVENT, &event, sizeof event, NULL, 0);
}

static void set_volume(Stream *s, float volume)
{
    float v[MAX_CHANNELS];
    for (int i = 0; i < MAX_CHANNELS; i++)
        v[i] = volume;
    ask("VOLUME", s->device, VOLUME, v, sizeof v, NULL, 0);
}

static void start(Stream *s)
{
    ask("START", s->device, START, NULL, 0, NULL, 0);
}

static void close_stream(Stream *s)
{
    ask("STOP", s->device, STOP, NULL, 0, NULL, 0);
    CloseHandle(s->device);
    UnmapViewOfFile(s->ring);
    CloseHandle(s->event);
}

/* Waits for the mixer's next period. */
static void wait_period(Stream *s)
{
    DWORD r = WaitForSingleObject(s->event, 5000);
    if (r != WAIT_OBJECT_0)
        fail("no event from the mixer in 5 s: the wait", (Status)r);
}

static u64 frames_read(Stream *s)
{
    LONG64 r = s->ring->read;
    MemoryBarrier();
    return (u64)r;
}

static StreamInfo info(Stream *s)
{
    StreamInfo i;
    ask("INFO", s->device, INFO, NULL, 0, &i, sizeof i);
    if (i.state != RUNNING)
        fail("the stream does not run any more: its state", (Status)i.state);
    return i;
}

/* Whether a whole period fits into the ring. */
static int room(Stream *s)
{
    return s->frames - (s->written - frames_read(s)) >= PERIOD;
}

/* Gives the mixer the frames before `written`; they are in the ring. */
static void commit(Stream *s, u64 written)
{
    s->written = written;
    InterlockedExchange64(&s->ring->written, (LONG64)written);
}

/* Puts one period of stereo noise behind what is written. */
static void put_period(Stream *s, Noise *n)
{
    for (u32 i = 0; i < PERIOD; i++)
        ((u32 *)s->data)[(s->written + i) % s->frames] = next(n);
}

/* ------------------------------------------------- playing noise ---- */

typedef struct {
    u32 seed, frames, ring;
    float volume;
    HANDLE begun;           /* set once the first frame is in the mix */
    volatile LONG64 played; /* as INFO last told */
    u64 starved;            /* frames of silence in the midst of it */
} Sound;

/* Plays a sound, a period for each event, until all of it is in the mix; the
   card plays that whatever becomes of the stream. After a late wake it
   writes all that fits: an auto-reset event does not count. */
static void play(Sound *p)
{
    Stream s;
    Noise n = noise(p->seed);
    open_stream(&s, 2, SAMPLE_I16, p->ring, NULL);
    if (p->volume != 1.0f)
        set_volume(&s, p->volume);
    for (int started = 0; p->played < p->frames; started = 1) {
        if (started)
            wait_period(&s);
        while (s.written < p->frames && room(&s)) {
            put_period(&s, &n);
            commit(&s, s.written + PERIOD);
        }
        if (!started) {
            start(&s);
            continue;
        }
        StreamInfo i = info(&s);
        /* After the last frame silence is right. */
        if (frames_read(&s) < p->frames)
            p->starved = i.starved;
        p->played = (LONG64)i.played;
        if (p->begun && i.played > 0)
            SetEvent(p->begun);
    }
    close_stream(&s);
}

static void report(const char *mode, Sound *p)
{
    printf("mixplay: %s seed=%u frames=%u played=%lld starved=%llu\n", mode, p->seed, p->frames, (long long)p->played, p->starved);
}

static Sound sound(u32 seed, u32 frames, u32 ring)
{
    Sound p;
    memset(&p, 0, sizeof p);
    p.seed = seed;
    p.frames = frames;
    p.ring = ring;
    p.volume = 1.0f;
    return p;
}

static DWORD WINAPI player(void *p)
{
    play(p);
    return 0;
}

/* These scenarios are about the mixer's deadlines, not this program's: it
   may come up to 200 ms late. `latency` has the short ring. */
#define LONG_RING (20 * PERIOD)

static void exact(void)
{
    Sound p = sound(1, 3 * RATE, LONG_RING);
    play(&p);
    report("exact", &p);
}

static void idle(void)
{
    Sound a = sound(5, RATE, LONG_RING), b = sound(6, RATE, LONG_RING);
    play(&a);
    report("idle", &a);
    u64 t = now();
    Sleep(16000);
    printf("mixplay: idle rested_ms=%llu\n", (now() - t) / 10000);
    play(&b);
    report("idle", &b);
}

/* ----------------------------------------------------------- sum ---- */

/* The streams start on different periods, and from the sum alone nobody
   can tell which. So each begins with a marker that is heard alone: a
   tenth of a second of noise in a slot of its own of half a second, then
   the noise that is summed. Four tenths of a second is how far apart they
   may start. */
#define STREAMS 5
#define SLOT 24000
#define MARKER 4800
#define TOGETHER (STREAMS * SLOT)
#define SUM_FRAMES (TOGETHER + 2 * RATE)

static void sum(void)
{
    static const u8 session[16] = { 0x6f, 0x70, 0x6f, 0x73, 0x6d, 0x69, 0x78, 0x40, 0x81, 1, 2, 3, 4, 5, 6, 7 };
    Stream s[STREAMS];
    for (u32 k = 0; k < STREAMS; k++) {
        int mono = k == 1;
        open_stream(&s[k], mono ? 1 : 2, SAMPLE_I16, SUM_FRAMES, k == 3 ? session : NULL);
        if (k == 2)
            set_volume(&s[k], 0.5f);
        if (k == 3) {
            SessionLevel l;
            memset(&l, 0, sizeof l);
            memcpy(l.id, session, sizeof l.id);
            l.process = GetCurrentProcessId();
            l.level.volume = 0.5f;
            ask("SET_SESSION", control, SET_SESSION, &l, sizeof l, NULL, 0);
        }
        Noise marker = noise(0x100 + k), mixed = noise(0x200 + k);
        for (u32 i = 0; i < SUM_FRAMES; i++) {
            u32 f = i >= TOGETHER ? next(&mixed) : i >= k * SLOT && i < k * SLOT + MARKER ? next(&marker) : 0;
            if (!mono)
                ((u32 *)s[k].data)[i] = f;
            else if (f)
                ((short *)s[k].data)[i] = (short)(f | 1); /* the left half alone may be 0 */
            else
                ((short *)s[k].data)[i] = 0;
        }
        commit(&s[k], SUM_FRAMES);
    }
    for (int k = 0; k < STREAMS; k++)
        start(&s[k]);
    for (int k = 0; k < STREAMS;) {
        wait_period(&s[k]);
        if (info(&s[k]).played >= SUM_FRAMES)
            k++;
    }
    for (int k = 0; k < STREAMS; k++)
        close_stream(&s[k]);
    printf("mixplay: sum streams=%d frames=%d\n", STREAMS, SUM_FRAMES);
}

/* ---------------------------------------------------------- harm ---- */

static const char *const BAD[4] = { "killed", "silent", "deaf", "nonsense" };

static HANDLE ready_event(const char *kind)
{
    char name[64];
    sprintf(name, "mixplay-ready-%s", kind);
    HANDLE h = CreateEventA(NULL, TRUE, FALSE, name);
    if (!h)
        fail_error("CreateEvent for a bad program");
    return h;
}

/* Writes what makes no sense into the counters and the ring, for ever.
   Half of the time it leaves the mixer's own counter alone, so that the
   mixer finds frames to read, and those are nonsense. They are floats:
   "not a number" times a volume of 0 would still spoil the whole mix. */
static void nonsense(Stream *s, HANDLE ready)
{
    Noise n = noise(99);
    u32 words = s->frames * 2;
    for (u32 round = 0;; round++) {
        for (int i = 0; i < 64; i++) {
            u32 at = next(&n) % words;
            ((volatile u32 *)s->data)[at] = i & 7 ? next(&n) : 0x7FC00000u; /* a NaN */
        }
        u32 x = next(&n);
        u64 read = (u64)s->ring->read, written;
        switch (x >> 29) {
        case 0: written = (u64)x << 32 | next(&n); break;
        case 1: written = ~0ull; break;
        case 2: written = 0; break;
        case 3: written = read - x % (2 * s->frames); break;
        default: written = read + 1 + x % s->frames; break;
        }
        s->ring->written = (LONG64)written;
        if (GetTickCount() >> 9 & 1)
            s->ring->read = (LONG64)((u64)next(&n) << 32 | x);
        if (round == 1000)
            SetEvent(ready);
    }
}

/* This program again as one that harms. Its volume is 0: nothing of it may
   be heard. `harm` ends it. */
static void bad(const char *kind)
{
    HANDLE ready = ready_event(kind);
    if (!strcmp(kind, "killed")) {
        Sound p = sound(90, 60 * RATE, LONG_RING);
        p.volume = 0;
        p.begun = ready;
        play(&p);
        return;
    }
    Stream s;
    open_stream(&s, 2, !strcmp(kind, "nonsense") ? SAMPLE_F32 : SAMPLE_I16, LONG_RING, NULL);
    set_volume(&s, 0);
    start(&s);
    if (!strcmp(kind, "nonsense"))
        nonsense(&s, ready);
    if (!strcmp(kind, "silent")) {
        /* Never writes and never waits. */
        SetEvent(ready);
        Sleep(60000);
        return;
    }
    /* "deaf": plays by the clock; the event stays set all the time. */
    Noise n = noise(91);
    for (int i = 0; i < 6000; i++) {
        while (room(&s)) {
            put_period(&s, &n);
            commit(&s, s.written + PERIOD);
        }
        if (frames_read(&s) > 0)
            SetEvent(ready);
        Sleep(10);
    }
}

static void harm(void)
{
    Sound p = sound(3, 4 * RATE, LONG_RING);
    HANDLE ready[4];
    char self[MAX_PATH], line[MAX_PATH + 32];
    if (!GetModuleFileNameA(NULL, self, sizeof self))
        fail_error("GetModuleFileName");
    for (int i = 0; i < 4; i++)
        ready[i] = ready_event(BAD[i]);
    p.begun = CreateEventA(NULL, TRUE, FALSE, NULL);
    HANDLE t = CreateThread(NULL, 0, player, &p, 0, NULL);
    if (!t || WaitForSingleObject(p.begun, 10000) != WAIT_OBJECT_0)
        fail_error("the victim did not start");
    for (int i = 0; i < 4; i++) {
        STARTUPINFOA si;
        PROCESS_INFORMATION pi;
        memset(&si, 0, sizeof si);
        si.cb = sizeof si;
        sprintf(line, "\"%s\" bad %s", self, BAD[i]);
        if (!CreateProcessA(NULL, line, NULL, NULL, FALSE, 0, NULL, NULL, &si, &pi))
            fail_error("starting a bad program");
        CloseHandle(pi.hThread);
        children[i] = pi.hProcess;
    }
    if (WaitForMultipleObjects(4, ready, TRUE, 20000) != WAIT_OBJECT_0)
        fail_error("a bad program did not get ready in 20 s");
    /* All four play. The first dies in the midst of it. */
    LONG64 all = p.played;
    Sleep(300);
    if (WaitForSingleObject(children[0], 0) != WAIT_TIMEOUT)
        fail("the program to be killed ended by itself", 0);
    if (!TerminateProcess(children[0], 7))
        fail_error("TerminateProcess");
    LONG64 killed = p.played;
    WaitForSingleObject(t, INFINITE);
    for (int i = 1; i < 4; i++) {
        if (WaitForSingleObject(children[i], 0) != WAIT_TIMEOUT)
            fail("a bad program ended by itself", i);
        TerminateProcess(children[i], 7);
    }
    /* The kernel says when each has ended: not into the line below. */
    WaitForMultipleObjects(4, children, TRUE, INFINITE);
    printf("mixplay: harm all_at=%lld killed_at=%lld of=%u\n", (long long)all, (long long)killed, p.frames);
    report("harm", &p);
}

/* ---------------------------------------------------------- hogs ---- */

#define MOST_HOGS 64

static volatile LONG hogs_stop;
static struct { volatile u64 rounds; u64 pad[7]; } worked[MOST_HOGS];

static DWORD WINAPI hog(void *which)
{
    while (!hogs_stop)
        worked[(ULONG_PTR)which].rounds++;
    return 0;
}

static void hogs(void)
{
    /* 15, the most an ordinary program can ask for. This thread and the
       player have it too, or they would not see the end. */
    if (!SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL)) {
        if (GetLastError() == ERROR_CALL_NOT_IMPLEMENTED)
            waits_for("the scheduler's priorities (piece 2)");
        fail_error("SetThreadPriority");
    }
    SYSTEM_INFO si;
    GetSystemInfo(&si);
    int n = (int)si.dwNumberOfProcessors;
    if (n > MOST_HOGS / 2)
        n = MOST_HOGS / 2;

    /* All of it is in the ring before the hogs come: what they may not
       delay is the mixer. This program they may. */
    Sound p = sound(4, 5 * RATE, 5 * RATE);
    p.begun = CreateEventA(NULL, TRUE, FALSE, NULL);
    HANDLE t = CreateThread(NULL, 0, player, &p, CREATE_SUSPENDED, NULL);
    if (!t || !SetThreadPriority(t, THREAD_PRIORITY_TIME_CRITICAL) || ResumeThread(t) == (DWORD)-1)
        fail_error("starting the player");
    if (WaitForSingleObject(p.begun, 10000) != WAIT_OBJECT_0)
        fail_error("the stream did not start");
    HANDLE threads[MOST_HOGS];
    for (int i = 0; i < 2 * n; i++) {
        threads[i] = CreateThread(NULL, 0, hog, (void *)(ULONG_PTR)i, CREATE_SUSPENDED, NULL);
        if (!threads[i] || !SetThreadPriority(threads[i], i < n ? THREAD_PRIORITY_NORMAL : THREAD_PRIORITY_TIME_CRITICAL))
            fail_error("making a hog");
    }
    for (int i = 0; i < 2 * n; i++)
        ResumeThread(threads[i]);
    LONG64 from = p.played;
    WaitForSingleObject(t, INFINITE);
    hogs_stop = 1;
    WaitForMultipleObjects(2 * n, threads, TRUE, INFINITE);
    int idle_hogs = 0;
    for (int i = n; i < 2 * n; i++)
        idle_hogs += worked[i].rounds == 0;
    printf("mixplay: hogs normal=%d high=%d never_ran=%d from=%lld of=%u\n", n, n, idle_hogs, (long long)from, p.frames);
    report("hogs", &p);
}

/* ------------------------------------------------------- latency ---- */

#define TIMED 300 /* periods */

static int by_size(const void *a, const void *b)
{
    LONG64 x = *(const LONG64 *)a, y = *(const LONG64 *)b;
    return (x > y) - (x < y);
}

/* A ring of two periods kept full, as an event-driven WASAPI program does
   it: a period waits for one other before it is mixed. */
static void latency(void)
{
    static u64 wrote[TIMED];
    static LONG64 late[TIMED];
    Stream s;
    Noise n = noise(7);
    StreamInfo i;
    u32 heard = 0, done = 0;
    u64 starved = 0;
    memset(&i, 0, sizeof i);
    open_stream(&s, 2, SAMPLE_I16, 2 * PERIOD, NULL);
    for (int started = 0; i.played < TIMED * PERIOD; started = 1) {
        if (started)
            wait_period(&s);
        for (; done < TIMED && room(&s); done++) {
            put_period(&s, &n);
            wrote[done] = now();
            commit(&s, s.written + PERIOD);
        }
        if (!started) {
            start(&s);
            continue;
        }
        i = info(&s);
        if (frames_read(&s) < TIMED * PERIOD)
            starved = i.starved;
        /* The last of `played` frames is heard at `time`: count back to
           the first of each period that is new among them. */
        for (; heard < done && i.played > (u64)heard * PERIOD; heard++) {
            u64 since = (i.played - (u64)heard * PERIOD) * 10000000 / RATE;
            late[heard] = (LONG64)(i.time - since - wrote[heard]);
        }
    }
    close_stream(&s);
    /* The first two were written before the start. */
    qsort(late + 2, TIMED - 2, sizeof late[0], by_size);
    printf("OPOS-METRIC audio_latency median_ms=%.2f worst_ms=%.2f least_ms=%.2f periods=%d starved=%llu\n", late[2 + (TIMED - 2) / 2] / 1e4,
           late[TIMED - 1] / 1e4, late[2] / 1e4, TIMED - 2, starved);
}

/* ---------------------------------------------------------- main ---- */

int main(int argc, char **argv)
{
    static Outputs o;
    HANDLE probe;
    const char *mode = argc > 1 ? argv[1] : "";
    setvbuf(stdout, NULL, _IONBF, 0);
    HMODULE ntdll = GetModuleHandleA("ntdll.dll");
    *(void **)&create_file = (void *)GetProcAddress(ntdll, "NtCreateFile");
    *(void **)&control_file = (void *)GetProcAddress(ntdll, "NtDeviceIoControlFile");
    if (!create_file || !control_file)
        fail_error("ntdll's functions");

    Status s = open_device(L"\\Device\\Audio\\Stream", &probe);
    /* No such name, no such path, no path at all, no such device. */
    if (s == (Status)0xC0000034 || s == (Status)0xC000003A || s == (Status)0xC000003B || s == (Status)0xC000000E)
        waits_for("the kernel's audio devices (piece 5)");
    if (s != 0)
        fail("opening a stream", s);
    CloseHandle(probe);
    s = open_device(L"\\Device\\Audio\\Control", &control);
    if (s != 0)
        fail("opening the volumes", s);
    ask("OUTPUTS", control, OUTPUTS, NULL, 0, &o, sizeof o);
    int heard = 0;
    for (u32 i = 0; i < o.count && i < MAX_OUTPUTS; i++)
        heard += o.outputs[i].kind != KIND_NULL;
    if (!heard)
        waits_for("the HD Audio driver (piece 4)");

    if (argc == 3 && !strcmp(mode, "bad")) {
        bad(argv[2]);
        return 0;
    }
    /* The samples are only the same at full volume. */
    Level full = { 1.0f, 0 };
    ask("SET_MASTER", control, SET_MASTER, &full, sizeof full, NULL, 0);
    if (!strcmp(mode, "exact"))
        exact();
    else if (!strcmp(mode, "sum"))
        sum();
    else if (!strcmp(mode, "harm"))
        harm();
    else if (!strcmp(mode, "hogs"))
        hogs();
    else if (!strcmp(mode, "idle"))
        idle();
    else if (!strcmp(mode, "latency"))
        latency();
    else {
        printf("mixplay: FAILED there is no mode \"%s\"\n", mode);
        return 1;
    }
    printf("mixplay: done\n");
    return 0;
}
