/* What waveOut tells its program, and when: WOM_OPEN, WOM_DONE and
   WOM_CLOSE to a function, a window, a thread and an event; on which thread
   the function runs; the header's flags
   and the handle at that time; waveOutReset giving all headers back in
   order before it returns, playing or paused; a callback that writes the
   next buffer. Only silence is played. */
// libs: winmm user32
#include <windows.h>
#include <mmsystem.h>
#include <stdio.h>
#include <string.h>

#define HEADERS 6

static WAVEFORMATEX format = {WAVE_FORMAT_PCM, 2, 44100, 176400, 4, 16, 0};
static char silence[17640]; /* 100 ms */
static WAVEHDR d[HEADERS];
static HWAVEOUT h;

static CRITICAL_SECTION lock;
static char text[8192];
static int used;
static DWORD main_thread, other_thread;
static volatile LONG done, rewrites;

static const char *message(UINT m)
{
    return m == WOM_OPEN ? "WOM_OPEN" : m == WOM_CLOSE ? "WOM_CLOSE" : m == WOM_DONE ? "WOM_DONE" : "?";
}

static const char *which(DWORD_PTR p)
{
    static const char *const names[] = {"0", "1", "2", "3", "4", "5"};
    for (int i = 0; i < HEADERS; i++)
        if (p == (DWORD_PTR)&d[i])
            return names[i];
    return p ? "unknown" : "none";
}

static void CALLBACK told(HWAVEOUT from, UINT m, DWORD_PTR instance, DWORD_PTR one, DWORD_PTR two)
{
    DWORD id = GetCurrentThreadId();
    WAVEHDR *p = (WAVEHDR *)one;
    EnterCriticalSection(&lock);
    if (id != main_thread && !other_thread)
        other_thread = id;
    used += sprintf(text + used, "    %s, header %s", message(m), which(one));
    if (p)
        used += sprintf(text + used, ", flags %lx", (unsigned long)p->dwFlags);
    used += sprintf(text + used, ", on %s, instance %x, second %x, the handle is %s\n", id == main_thread ? "the calling thread" : id == other_thread ? "the device's thread" : "a third thread", (unsigned)instance, (unsigned)two, from == h ? "known" : from ? "new" : "NULL");
    LeaveCriticalSection(&lock);
    if (m == WOM_DONE && rewrites > 0) {
        rewrites--;
        UINT r = waveOutWrite(from, p, sizeof *p);
        if (r)
            printf("    waveOutWrite in the callback: %u\n", r);
    }
    if (m == WOM_DONE)
        InterlockedIncrement(&done);
}

static void show(const char *what)
{
    EnterCriticalSection(&lock);
    text[used] = 0;
    printf("  %s\n%s", what, text);
    used = 0;
    LeaveCriticalSection(&lock);
}

static void wait_done(LONG n)
{
    for (int i = 0; i < 1000 && done < n; i++)
        Sleep(5);
    if (done < n)
        printf("    %ld of %ld came back\n", (long)done, (long)n);
    done = 0;
}

static void prepare(void)
{
    memset(d, 0, sizeof d);
    for (int i = 0; i < HEADERS; i++) {
        d[i].lpData = silence;
        d[i].dwBufferLength = sizeof silence / 5;
        waveOutPrepareHeader(h, &d[i], sizeof d[i]);
    }
}

static void unprepare(void)
{
    for (int i = 0; i < HEADERS; i++) {
        UINT r = waveOutUnprepareHeader(h, &d[i], sizeof d[i]);
        if (r)
            printf("    unprepare %d: %u\n", i, r);
    }
}

static void function(void)
{
    UINT r;
    printf("a function\n");
    h = NULL;
    r = waveOutOpen(&h, 0, &format, (DWORD_PTR)told, 0x42, CALLBACK_FUNCTION);
    printf("  open: %u\n", r);
    show("so far");
    prepare();
    for (int i = 0; i < 3; i++)
        waveOutWrite(h, &d[i], sizeof d[i]);
    wait_done(3);
    show("played");

    waveOutPause(h);
    for (int i = 0; i < HEADERS; i++)
        waveOutWrite(h, &d[i], sizeof d[i]);
    Sleep(150);
    show("paused");
    r = waveOutReset(h);
    printf("  reset: %u, back at once: %ld\n", r, (long)done);
    show("by then");
    done = 0;

    /* The reset ended the pause as well. */
    waveOutWrite(h, &d[0], sizeof d[0]);
    wait_done(1);
    show("written after the reset");

    for (int i = 0; i < HEADERS; i++)
        d[i].dwBufferLength = sizeof silence;
    waveOutWrite(h, &d[0], sizeof d[0]);
    waveOutWrite(h, &d[1], sizeof d[1]);
    waveOutWrite(h, &d[2], sizeof d[2]);
    r = waveOutReset(h);
    printf("  reset while playing: %u, back at once: %ld\n", r, (long)done);
    show("by then");
    done = 0;
    r = waveOutReset(h);
    printf("  reset of an empty queue: %u\n", r);
    show("by then");

    for (int i = 0; i < HEADERS; i++)
        d[i].dwBufferLength = sizeof silence / 5;
    rewrites = 3;
    waveOutWrite(h, &d[0], sizeof d[0]);
    wait_done(4);
    show("written again by the callback, three times");
    unprepare();
    r = waveOutClose(h);
    printf("  close: %u\n", r);
    show("by then");
}

/* The messages of ours in this thread's queue. (Windows posts others.) */
static void messages(HWND window, int n)
{
    MSG m;
    int wakes = 0;
    for (int i = 0, last = 0; i < 1000 && !last; i++) {
        last = n <= 0; /* one more look, for what comes after the last */
        while (PeekMessageW(&m, NULL, 0, 0, PM_REMOVE)) {
            /* What winmm sends a thread besides, for mmTaskBlock. */
            wakes += m.message == WM_USER && m.hwnd == NULL && !m.wParam && !m.lParam;
            if (m.message < WOM_OPEN || m.message > WOM_DONE)
                continue;
            printf("    %s to %s, wParam %s, lParam %s\n", message(m.message), m.hwnd == NULL ? "the thread" : m.hwnd == window ? "the window" : "another window", (HWAVEOUT)m.wParam == h ? "the handle" : "another", which(m.lParam));
            n--;
        }
        Sleep(5);
    }
    if (n)
        printf("    %d missing\n", n);
    if (wakes)
        printf("    and %d times WM_USER\n", wakes);
}

static void posted(const char *what, HWND window, DWORD_PTR to, DWORD kind)
{
    UINT r;
    printf("%s\n", what);
    r = waveOutOpen(&h, 0, &format, to, 0x42, kind);
    printf("  open: %u\n", r);
    messages(window, 1);
    prepare();
    waveOutWrite(h, &d[0], sizeof d[0]);
    waveOutWrite(h, &d[1], sizeof d[1]);
    messages(window, 2);
    waveOutPause(h);
    waveOutWrite(h, &d[2], sizeof d[2]);
    waveOutWrite(h, &d[3], sizeof d[3]);
    waveOutReset(h);
    printf("  reset\n");
    messages(window, 2);
    unprepare();
    r = waveOutClose(h);
    printf("  close: %u\n", r);
    messages(window, 1);
}

static void event(void)
{
    HANDLE e = CreateEventW(NULL, FALSE, FALSE, NULL);
    UINT r;
    DWORD set;
    printf("an event\n");
    r = waveOutOpen(&h, 0, &format, (DWORD_PTR)e, 0, CALLBACK_EVENT);
    set = WaitForSingleObject(e, 0);
    printf("  open: %u, set %s\n", r, set == WAIT_OBJECT_0 ? "yes" : "no");
    prepare();
    r = waveOutWrite(h, &d[0], sizeof d[0]);
    set = WaitForSingleObject(e, 5000);
    printf("  write: %u, set %s, flags then %lx\n", r, set == WAIT_OBJECT_0 ? "yes" : "no", (unsigned long)d[0].dwFlags);
    unprepare();
    r = waveOutClose(h);
    set = WaitForSingleObject(e, 0);
    printf("  close: %u, set %s\n", r, set == WAIT_OBJECT_0 ? "yes" : "no");
    CloseHandle(e);
}

int main(void)
{
    MSG m;
    setvbuf(stdout, NULL, _IONBF, 0);
    if (waveOutGetNumDevs() == 0)
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: no sound output here\n");
    InitializeCriticalSection(&lock);
    main_thread = GetCurrentThreadId();
    PeekMessageW(&m, NULL, 0, 0, PM_NOREMOVE); /* makes the queue */
    function();
    HWND window = CreateWindowExW(0, L"STATIC", L"", 0, 0, 0, 0, 0, HWND_MESSAGE, NULL, NULL, NULL);
    posted("a window", window, (DWORD_PTR)window, CALLBACK_WINDOW);
    DestroyWindow(window);
    posted("a thread", NULL, main_thread, CALLBACK_THREAD);
    event();
    return 0;
}
