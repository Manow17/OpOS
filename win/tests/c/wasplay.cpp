/* Players written the way programs write them, in C++ with counted
   pointers and interface IDs from __uuidof: half a second of silence
   polled with Sleep in the mix format; the same from an event, on a thread
   of its own in the multithreaded apartment, while the thread that made
   the client waits; 16-bit 44.1 kHz with the conversion asked for; and
   four players at once. (IAudioClient3's own streams take no
   AUDCLNT_STREAMFLAGS_NOPERSIST, so they do not run on Windows here.) Each
   prints what came back, how much it wrote, that the clock reached the
   end and that the time it took was near the sound's length. */
// libs: ole32
#include <windows.h>
#include <mmdeviceapi.h>
#include <audioclient.h>
#include <cstdio>
#include <cstring>
#include <utility>

#ifndef AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
#define AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM 0x80000000
#endif
#ifndef AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY
#define AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY 0x08000000
#endif

namespace {

const CLSID ENUMERATOR = {0xBCDE0395, 0xE52F, 0x467C, {0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E}};

template <class T> class Ptr {
    T *p = nullptr;

public:
    Ptr() = default;
    Ptr(const Ptr &) = delete;
    Ptr &operator=(const Ptr &) = delete;
    Ptr(Ptr &&o) noexcept : p(std::exchange(o.p, nullptr)) {}
    ~Ptr()
    {
        if (p)
            p->Release();
    }
    T *operator->() const { return p; }
    T *get() const { return p; }
    void **out() { return reinterpret_cast<void **>(&p); }
    T **put() { return &p; }
};

struct Failed {
    const char *what;
    HRESULT result;
};

void check(const char *what, HRESULT h)
{
    if (FAILED(h))
        throw Failed{what, h};
}

struct Format {
    WAVEFORMATEX *w = nullptr;
    ~Format() { CoTaskMemFree(w); }
};

struct Handle {
    HANDLE h;
    ~Handle() { CloseHandle(h); }
};

double seconds()
{
    LARGE_INTEGER now, rate;
    QueryPerformanceCounter(&now);
    QueryPerformanceFrequency(&rate);
    return static_cast<double>(now.QuadPart) / static_cast<double>(rate.QuadPart);
}

Ptr<IMMDevice> output()
{
    Ptr<IMMDeviceEnumerator> e;
    check("CoCreateInstance", CoCreateInstance(ENUMERATOR, nullptr, CLSCTX_ALL, __uuidof(IMMDeviceEnumerator), e.out()));
    Ptr<IMMDevice> d;
    check("GetDefaultAudioEndpoint", e->GetDefaultAudioEndpoint(eRender, eConsole, d.put()));
    return d;
}

/* What a player did. */
struct Played {
    UINT64 written = 0;
    bool reached = false; /* the clock came to the last frame */
    double took = 0;
};

/* Silence of half a second through an initialized client: the first buffer,
   then whatever fits each time `wait` returns. */
template <class Wait> Played play(IAudioClient *client, const WAVEFORMATEX *w, Wait wait)
{
    Played r;
    const UINT64 total = w->nSamplesPerSec / 2;
    Ptr<IAudioRenderClient> render;
    check("GetService(render)", client->GetService(__uuidof(IAudioRenderClient), render.out()));
    Ptr<IAudioClock> clock;
    check("GetService(clock)", client->GetService(__uuidof(IAudioClock), clock.out()));
    UINT32 size = 0;
    check("GetBufferSize", client->GetBufferSize(&size));
    auto fill = [&] {
        UINT32 padding = 0;
        check("GetCurrentPadding", client->GetCurrentPadding(&padding));
        UINT64 n = size - padding;
        if (n > total - r.written)
            n = total - r.written;
        if (n == 0)
            return;
        BYTE *to = nullptr;
        check("GetBuffer", render->GetBuffer(static_cast<UINT32>(n), &to));
        std::memset(to, 0, static_cast<size_t>(n) * w->nBlockAlign);
        check("ReleaseBuffer", render->ReleaseBuffer(static_cast<UINT32>(n), 0));
        r.written += n;
    };
    fill();
    UINT64 frequency = 0;
    check("GetFrequency", clock->GetFrequency(&frequency));
    const double start = seconds();
    check("Start", client->Start());
    while (r.written < total && seconds() - start < 20) {
        if (!wait(size))
            throw Failed{"waiting", E_FAIL};
        fill();
    }
    /* Everything is written; the clock says when it was heard. */
    while (seconds() - start < 20) {
        UINT64 at = 0;
        check("GetPosition", clock->GetPosition(&at, nullptr));
        if (static_cast<double>(at) / static_cast<double>(frequency) >= 0.4999) {
            r.reached = true;
            break;
        }
        Sleep(5);
    }
    r.took = seconds() - start;
    check("Stop", client->Stop());
    return r;
}

void say(const char *who, const WAVEFORMATEX *w, const Played &r)
{
    printf("%s: half a second written: %d, heard to the end: %d, in 0.4 to 5 seconds: %d\n", who, r.written == w->nSamplesPerSec / 2, r.reached,
           r.took > 0.4 && r.took < 5);
}

void polled(IMMDevice *d)
{
    Ptr<IAudioClient> client;
    check("Activate", d->Activate(__uuidof(IAudioClient), CLSCTX_ALL, nullptr, client.out()));
    Format mix;
    check("GetMixFormat", client->GetMixFormat(&mix.w));
    check("Initialize", client->Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_NOPERSIST, 2000000, 0, mix.w, nullptr));
    const DWORD rate = mix.w->nSamplesPerSec;
    say("polled", mix.w, play(client.get(), mix.w, [rate](UINT32 size) {
            Sleep(size * 1000 / rate / 2);
            return true;
        }));
}

struct Job {
    IMMDevice *device;
    const char *who;
    Format format;
    Played played;
    Failed failed;
};

DWORD WINAPI event_thread(void *arg)
{
    Job &job = *static_cast<Job *>(arg);
    const HRESULT com = CoInitializeEx(nullptr, COINIT_MULTITHREADED);
    try {
        Ptr<IAudioClient> client;
        check("Activate", job.device->Activate(__uuidof(IAudioClient), CLSCTX_ALL, nullptr, client.out()));
        check("GetMixFormat", client->GetMixFormat(&job.format.w));
        check("Initialize", client->Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_NOPERSIST, 0, 0,
                                               job.format.w, nullptr));
        Handle event{CreateEventW(nullptr, FALSE, FALSE, nullptr)};
        check("SetEventHandle", client->SetEventHandle(event.h));
        job.played = play(client.get(), job.format.w, [&](UINT32) { return WaitForSingleObject(event.h, 5000) == WAIT_OBJECT_0; });
    } catch (const Failed &f) {
        job.failed = f;
    }
    if (SUCCEEDED(com))
        CoUninitialize();
    return 0;
}

/* Players on threads of their own, the device made by this one. */
void by_event(IMMDevice *d, int players)
{
    static const char *const NAMES[] = {"event 1", "event 2", "event 3", "event 4"};
    Job jobs[4] = {};
    HANDLE threads[4] = {};
    for (int i = 0; i < players; i++) {
        jobs[i].device = d;
        jobs[i].who = NAMES[i];
        threads[i] = CreateThread(nullptr, 0, event_thread, &jobs[i], 0, nullptr);
    }
    WaitForMultipleObjects(static_cast<DWORD>(players), threads, TRUE, INFINITE);
    for (int i = 0; i < players; i++) {
        CloseHandle(threads[i]);
        if (jobs[i].failed.what)
            printf("%s: %s failed %08lx\n", jobs[i].who, jobs[i].failed.what, static_cast<unsigned long>(jobs[i].failed.result));
        else
            say(jobs[i].who, jobs[i].format.w, jobs[i].played);
    }
}

void converted(IMMDevice *d)
{
    Ptr<IAudioClient> client;
    check("Activate", d->Activate(__uuidof(IAudioClient), CLSCTX_ALL, nullptr, client.out()));
    WAVEFORMATEX w = {WAVE_FORMAT_PCM, 2, 44100, 176400, 4, 16, 0};
    check("Initialize", client->Initialize(AUDCLNT_SHAREMODE_SHARED,
                                           AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY | AUDCLNT_STREAMFLAGS_NOPERSIST,
                                           1000000, 0, &w, nullptr));
    say("44.1 kHz", &w, play(client.get(), &w, [](UINT32) {
            Sleep(30);
            return true;
        }));
}

} // namespace

int main()
{
    setvbuf(stdout, nullptr, _IONBF, 0);
    CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);
    try {
        Ptr<IMMDevice> d = output();
        polled(d.get());
        by_event(d.get(), 1);
        converted(d.get());
        by_event(d.get(), 4);
    } catch (const Failed &f) {
        if (f.result == HRESULT_FROM_WIN32(ERROR_NOT_FOUND))
            fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: no sound output here\n");
        else
            printf("%s failed %08lx\n", f.what, static_cast<unsigned long>(f.result));
    }
    CoUninitialize();
    return 0;
}
