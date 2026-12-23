/* Mixdesk: plays several WAV files at once through DirectSound.

     mixdesk [-l seconds] file.wav ...

   The window has a strip for each file (up to 8): its name, sliders for
   volume and pan, a Mute box and a button that plays and stops it. The
   files are 16-bit PCM, mono or stereo, of any rate. They all start
   together and repeat without a gap until they are stopped or the window
   closes; with -l it closes by itself after so many seconds.

   Each file has a secondary buffer. A file of up to two seconds is in it
   whole, and DirectSound repeats it. Of a longer one the buffer holds a
   second: every 100 ms a thread puts the next samples where the play
   cursor has been, so the buffer is nearly full at all times and the
   thread may come 0.8 seconds late. The primary buffer plays all the
   time: the mixer runs already when the files start, and takes them all
   in at its next pass.

   What it does it says on its standard output ("mixdesk: ..."), when it
   has one, with the values and status bits it reads back. */
// libs: dsound user32 gdi32 avrt
// subsystem: windows
#define _CRT_SECURE_NO_WARNINGS
#include <windows.h>
#include <mmsystem.h>
#include <dsound.h>
#include <avrt.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "mixdesk.h"

#define CLASS_NAME "MixdeskWindow"
#define TIMER_ID 1
#define WHOLE_SECONDS 2 /* longer files are streamed */
#define REFILL_MS 100

#define ROW_TOP 32
#define ROW_HEIGHT 32
#define WIDTH 716

typedef struct {
    const char *name;
    HANDLE file;
    DWORD data, size; /* where the samples are in the file, bytes */
    DWORD next;       /* the next of them to go into the buffer */
    WAVEFORMATEX format;
    IDirectSoundBuffer *buffer;
    DWORD bytes; /* of the buffer */
    DWORD at;    /* where in the buffer the next samples go */
    DWORD refilled;
    BOOL streamed, playing, muted;
    int volume, pan; /* the sliders' places */
} Strip;

static HWND win, last_focus;
static HFONT font;
static IDirectSound8 *ds;
static IDirectSoundBuffer *primary;
static Strip strips[STRIP_MAX];
static int count;
/* Guards the buffers' contents and `playing` between the window and the
   thread that refills. */
static CRITICAL_SECTION lock;
static HANDLE closing;

static void say(const char *fmt, ...)
{
    char line[600];
    DWORD done;
    int n;
    va_list a;
    HANDLE out = GetStdHandle(STD_OUTPUT_HANDLE);
    if (out == NULL || out == INVALID_HANDLE_VALUE)
        return;
    strcpy(line, "mixdesk: ");
    va_start(a, fmt);
    n = vsnprintf(line + 9, sizeof line - 12, fmt, a);
    va_end(a);
    if (n < 0 || n > (int)sizeof line - 12)
        n = (int)sizeof line - 12;
    n += 9;
    line[n++] = '\r';
    line[n++] = '\n';
    WriteFile(out, line, n, &done, NULL);
}

static BOOL works(const char *what, HRESULT h)
{
    if (h == DS_OK)
        return TRUE;
    say("%s failed: %08lx", what, (unsigned long)h);
    return FALSE;
}

/* ------------------------------------------------------------- files --- */

static BOOL read_at(HANDLE file, DWORD at, void *to, DWORD bytes)
{
    DWORD got = 0;
    return SetFilePointer(file, at, NULL, FILE_BEGIN) == at && ReadFile(file, to, bytes, &got, NULL) && got == bytes;
}

/* Finds the format and the samples of a WAV file: "RIFF", its size,
   "WAVE", then chunks of a name, a size and as many bytes (made even).
   Returns NULL, or what is wrong with the file. */
static const char *open_wav(Strip *s, const char *path)
{
    struct {
        char name[4];
        DWORD size;
    } chunk;
    char head[12];
    WAVEFORMATEX *f = &s->format;
    DWORD at = sizeof head, end;
    s->file = CreateFileA(path, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, NULL);
    if (s->file == INVALID_HANDLE_VALUE)
        return "it cannot be opened";
    end = GetFileSize(s->file, NULL);
    if (!read_at(s->file, 0, head, sizeof head) || memcmp(head, "RIFF", 4) != 0 || memcmp(head + 8, "WAVE", 4) != 0)
        return "it is not a WAV file";
    for (;;) {
        if (!read_at(s->file, at, &chunk, sizeof chunk))
            return "it has no samples";
        at += sizeof chunk;
        if (memcmp(chunk.name, "data", 4) == 0)
            break;
        if (memcmp(chunk.name, "fmt ", 4) == 0 && (chunk.size < 16 || !read_at(s->file, at, f, 16)))
            return "its format cannot be read";
        if (chunk.size >= end - at)
            return "it has no samples";
        at += chunk.size + chunk.size % 2;
    }
    if (f->wFormatTag != WAVE_FORMAT_PCM || f->wBitsPerSample != 16 || f->nChannels < 1 || f->nChannels > 2 ||
        f->nSamplesPerSec < DSBFREQUENCY_MIN || f->nSamplesPerSec > DSBFREQUENCY_MAX)
        return "it is not 16-bit PCM, mono or stereo";
    f->nBlockAlign = (WORD)(f->nChannels * 2);
    f->nAvgBytesPerSec = f->nSamplesPerSec * f->nBlockAlign;
    f->cbSize = 0;
    s->data = at;
    s->size = chunk.size < end - at ? chunk.size : end - at;
    s->size -= s->size % f->nBlockAlign;
    return s->size == 0 ? "it has no samples" : NULL;
}

/* The next `bytes` of the file's samples, from the first again after the
   last. */
static void next_samples(Strip *s, BYTE *to, DWORD bytes)
{
    while (bytes > 0) {
        DWORD part = bytes < s->size - s->next ? bytes : s->size - s->next;
        if (!read_at(s->file, s->data + s->next, to, part))
            memset(to, 0, part);
        s->next = (s->next + part) % s->size;
        to += part;
        bytes -= part;
    }
}

/* ----------------------------------------------------------- buffers --- */

static BOOL open_sound(void)
{
    WAVEFORMATEX f = {WAVE_FORMAT_PCM, 2, 48000, 48000 * 4, 4, 16, 0};
    DSBUFFERDESC d;
    memset(&d, 0, sizeof d);
    d.dwSize = sizeof d;
    d.dwFlags = DSBCAPS_PRIMARYBUFFER;
    if (!works("DirectSoundCreate8", DirectSoundCreate8(NULL, &ds, NULL)) ||
        !works("SetCooperativeLevel", IDirectSound8_SetCooperativeLevel(ds, win, DSSCL_PRIORITY)) ||
        !works("CreateSoundBuffer (primary)", IDirectSound8_CreateSoundBuffer(ds, &d, &primary, NULL)) ||
        !works("SetFormat", IDirectSoundBuffer_SetFormat(primary, &f)) ||
        !works("GetFormat", IDirectSoundBuffer_GetFormat(primary, &f, sizeof f, NULL)) ||
        !works("Play (primary)", IDirectSoundBuffer_Play(primary, 0, 0, DSBPLAY_LOOPING)))
        return FALSE;
    say("mixing at %lu Hz, %d bits, %d channels", f.nSamplesPerSec, f.wBitsPerSample, f.nChannels);
    return TRUE;
}

static void close_strip(Strip *s)
{
    if (s->buffer)
        IDirectSoundBuffer_Release(s->buffer);
    if (s->file != INVALID_HANDLE_VALUE)
        CloseHandle(s->file);
}

/* Takes in a file as the next strip. */
static void add_strip(const char *path)
{
    Strip *s = &strips[count];
    const char *slash = strrchr(path, '\\'), *wrong;
    DSBUFFERDESC d;
    memset(s, 0, sizeof *s);
    s->name = slash ? slash + 1 : path;
    s->volume = VOLUME_FULL;
    s->pan = PAN_MIDDLE;
    wrong = open_wav(s, path);
    if (wrong) {
        say("cannot play %s: %s", s->name, wrong);
        close_strip(s);
        return;
    }
    s->streamed = s->size / WHOLE_SECONDS > s->format.nAvgBytesPerSec;
    s->bytes = s->streamed ? s->format.nAvgBytesPerSec : s->size;
    memset(&d, 0, sizeof d);
    d.dwSize = sizeof d;
    d.dwFlags = DSBCAPS_CTRLVOLUME | DSBCAPS_CTRLPAN | DSBCAPS_GLOBALFOCUS | DSBCAPS_GETCURRENTPOSITION2;
    d.dwBufferBytes = s->bytes;
    d.lpwfxFormat = &s->format;
    if (!works("CreateSoundBuffer", IDirectSound8_CreateSoundBuffer(ds, &d, &s->buffer, NULL))) {
        close_strip(s);
        return;
    }
    say("opened %s: %lu Hz, %s, %d ms, %s", s->name, s->format.nSamplesPerSec, s->format.nChannels == 2 ? "stereo" : "mono",
        MulDiv(s->size, 1000, s->format.nAvgBytesPerSec), s->streamed ? "streamed" : "whole");
    count++;
}

/* Puts the next samples into the next `bytes` of the buffer. */
static HRESULT fill(Strip *s, DWORD bytes)
{
    void *p1, *p2;
    DWORD n1, n2;
    HRESULT h = IDirectSoundBuffer_Lock(s->buffer, s->at, bytes, &p1, &n1, &p2, &n2, 0);
    if (h != DS_OK)
        return h;
    next_samples(s, p1, n1);
    next_samples(s, p2, n2);
    s->at = (s->at + bytes) % s->bytes;
    return IDirectSoundBuffer_Unlock(s->buffer, p1, n1, p2, n2);
}

/* Stops a buffer, gets its memory back if it was lost, and fills it from
   the file's start. */
static HRESULT cue(Strip *s)
{
    DWORD status = 0;
    HRESULT h = DS_OK;
    IDirectSoundBuffer_Stop(s->buffer);
    IDirectSoundBuffer_GetStatus(s->buffer, &status);
    if (status & DSBSTATUS_BUFFERLOST)
        h = IDirectSoundBuffer_Restore(s->buffer);
    if (h == DS_OK)
        h = IDirectSoundBuffer_SetCurrentPosition(s->buffer, 0);
    if (h != DS_OK)
        return h;
    s->next = s->at = 0;
    return fill(s, s->bytes);
}

static HRESULT play(Strip *s)
{
    s->refilled = GetTickCount();
    return IDirectSoundBuffer_Play(s->buffer, 0, 0, DSBPLAY_LOOPING);
}

/* A turn of the thread for a strip that plays. */
static void tend(Strip *s)
{
    DWORD status = 0, cursor, write, now, ahead, due;
    IDirectSoundBuffer_GetStatus(s->buffer, &status);
    if (status & DSBSTATUS_BUFFERLOST) {
        /* While the program that took it keeps it, this fails: next time. */
        if (cue(s) == DS_OK && play(s) == DS_OK)
            say("restored %s", s->name);
        return;
    }
    if (!s->streamed || IDirectSoundBuffer_GetCurrentPosition(s->buffer, &cursor, &write) != DS_OK)
        return;
    now = GetTickCount();
    /* The last refill ended where the play cursor was then, a buffer
       ahead: has the mixer gone past that? */
    ahead = (write + s->bytes - cursor) % s->bytes;
    if ((ULONGLONG)(now - s->refilled) * s->format.nAvgBytesPerSec / 1000 + ahead >= s->bytes)
        say("underrun of %s: %lu ms without a refill", s->name, now - s->refilled);
    s->refilled = now;
    due = (cursor + s->bytes - s->at) % s->bytes;
    if (due > 0)
        fill(s, due);
}

static DWORD WINAPI keep_filled(void *unused)
{
    DWORD task = 0;
    int i;
    (void)unused;
    /* A busy PC must not empty the buffers. */
    AvSetMmThreadCharacteristicsW(L"Playback", &task);
    while (WaitForSingleObject(closing, REFILL_MS) == WAIT_TIMEOUT) {
        EnterCriticalSection(&lock);
        for (i = 0; i < count; i++)
            if (strips[i].playing)
                tend(&strips[i]);
        LeaveCriticalSection(&lock);
    }
    return 0;
}

/* ----------------------------------------------------------- actions --- */

static HWND control(Strip *s, int id)
{
    return GetDlgItem(win, STRIP((int)(s - strips)) + id);
}

static void say_status(const char *what, Strip *s)
{
    DWORD status = 0;
    IDirectSoundBuffer_GetStatus(s->buffer, &status);
    say("%s %s, status %lx", what, s->name, status);
}

/* Plays `n` strips from their files' starts, together: all are filled
   first, and nothing comes between the calls that start them. */
static void start(Strip *s, int n)
{
    HRESULT result[STRIP_MAX];
    HANDLE me = GetCurrentThread();
    int i, priority = GetThreadPriority(me);
    EnterCriticalSection(&lock);
    for (i = 0; i < n; i++)
        result[i] = cue(&s[i]);
    SetThreadPriority(me, THREAD_PRIORITY_TIME_CRITICAL);
    for (i = 0; i < n; i++)
        if (result[i] == DS_OK)
            result[i] = play(&s[i]);
    SetThreadPriority(me, priority);
    /* A buffer that is lost plays as soon as the thread gets it back. */
    for (i = 0; i < n; i++)
        s[i].playing = result[i] == DS_OK || result[i] == DSERR_BUFFERLOST;
    LeaveCriticalSection(&lock);
    for (i = 0; i < n; i++) {
        SetWindowTextA(control(&s[i], ID_PLAY), s[i].playing ? "Stop" : "Play");
        if (works("Play", result[i]))
            say_status("playing", &s[i]);
    }
}

static void stop(Strip *s, int n)
{
    BOOL played[STRIP_MAX];
    int i;
    EnterCriticalSection(&lock);
    for (i = 0; i < n; i++) {
        played[i] = s[i].playing;
        s[i].playing = FALSE;
        IDirectSoundBuffer_Stop(s[i].buffer);
    }
    LeaveCriticalSection(&lock);
    for (i = 0; i < n; i++) {
        if (played[i]) {
            SetWindowTextA(control(&s[i], ID_PLAY), "Play");
            say_status("stopped", &s[i]);
        }
    }
}

/* The volume the slider stands for, in hundredths of a decibel. */
static LONG slider_volume(const Strip *s)
{
    return s->volume == 0 ? DSBVOLUME_MIN : (s->volume - VOLUME_FULL) * 100;
}

static void set_volume(Strip *s)
{
    char text[16];
    works("SetVolume", IDirectSoundBuffer_SetVolume(s->buffer, s->muted ? DSBVOLUME_MIN : slider_volume(s)));
    if (s->volume == 0)
        strcpy(text, "silent");
    else
        sprintf(text, "%d dB", s->volume - VOLUME_FULL);
    SetWindowTextA(control(s, ID_VOLUME_TEXT), text);
}

static void set_pan(Strip *s)
{
    char text[16];
    int off = s->pan - PAN_MIDDLE;
    LONG pan = off == -PAN_MIDDLE ? DSBPAN_LEFT : off == PAN_MIDDLE ? DSBPAN_RIGHT : off * 100;
    works("SetPan", IDirectSoundBuffer_SetPan(s->buffer, pan));
    if (off == 0)
        strcpy(text, "middle");
    else if (abs(off) == PAN_MIDDLE)
        strcpy(text, off < 0 ? "left" : "right");
    else
        sprintf(text, "%c %d dB", off < 0 ? 'L' : 'R', abs(off));
    SetWindowTextA(control(s, ID_PAN_TEXT), text);
}

/* Moves a slider as its WM_HSCROLL asks; returns its place. */
static int slide(HWND bar, WPARAM wp, int page)
{
    int low, high, pos = GetScrollPos(bar, SB_CTL);
    GetScrollRange(bar, SB_CTL, &low, &high);
    switch (LOWORD(wp)) {
    case SB_LINELEFT:
        pos--;
        break;
    case SB_LINERIGHT:
        pos++;
        break;
    case SB_PAGELEFT:
        pos -= page;
        break;
    case SB_PAGERIGHT:
        pos += page;
        break;
    case SB_LEFT:
        pos = low;
        break;
    case SB_RIGHT:
        pos = high;
        break;
    case SB_THUMBTRACK:
    case SB_THUMBPOSITION:
        pos = HIWORD(wp);
        break;
    default:
        return pos;
    }
    pos = pos < low ? low : pos > high ? high : pos;
    SetScrollPos(bar, SB_CTL, pos, TRUE);
    return pos;
}

/* The strip that has the control `id`, or NULL; `id` becomes ID_... */
static Strip *strip_of(int *id)
{
    int i = (*id - STRIP(0)) / 10;
    if (*id < STRIP(0) || i >= count)
        return NULL;
    *id -= STRIP(i);
    return &strips[i];
}

static void scrolled(HWND bar, WPARAM wp)
{
    int id = GetDlgCtrlID(bar), pos;
    LONG now = 0;
    Strip *s = strip_of(&id);
    if (s == NULL)
        return;
    pos = slide(bar, wp, id == ID_VOLUME ? VOLUME_PAGE : PAN_PAGE);
    if (id == ID_VOLUME && pos != s->volume) {
        s->volume = pos;
        set_volume(s);
        IDirectSoundBuffer_GetVolume(s->buffer, &now);
        if (s->muted)
            say("volume of %s %ld when it is not muted", s->name, slider_volume(s));
        else
            say("volume of %s %ld", s->name, now);
    } else if (id == ID_PAN && pos != s->pan) {
        s->pan = pos;
        set_pan(s);
        IDirectSoundBuffer_GetPan(s->buffer, &now);
        say("pan of %s %ld", s->name, now);
    }
}

static void command(HWND h, int id)
{
    LONG now = 0;
    Strip *s;
    switch (id) {
    case IDM_PLAY_ALL:
        start(strips, count);
        return;
    case IDM_STOP_ALL:
        stop(strips, count);
        return;
    case IDM_EXIT:
        DestroyWindow(h);
        return;
    }
    s = strip_of(&id);
    if (s && id == ID_MUTE) {
        s->muted = SendMessageA(control(s, ID_MUTE), BM_GETCHECK, 0, 0) == BST_CHECKED;
        set_volume(s);
        IDirectSoundBuffer_GetVolume(s->buffer, &now);
        say("%s %s, volume %ld", s->muted ? "muted" : "unmuted", s->name, now);
    } else if (s && id == ID_PLAY) {
        if (s->playing)
            stop(s, 1);
        else
            start(s, 1);
    }
}

/* ------------------------------------------------------------ window --- */

static HWND add(const char *class, const char *text, DWORD style, int x, int y, int w, int h, int id)
{
    HWND c = CreateWindowExA(0, class, text, WS_CHILD | WS_VISIBLE | style, x, y, w, h, win, (HMENU)(INT_PTR)id, GetModuleHandleA(NULL), NULL);
    SendMessageA(c, WM_SETFONT, (WPARAM)font, FALSE);
    return c;
}

static void add_controls(int i)
{
    const DWORD label = SS_LEFTNOWORDWRAP | SS_NOPREFIX;
    int y = ROW_TOP + i * ROW_HEIGHT, id = STRIP(i);
    HWND bar;
    add("STATIC", strips[i].name, label, 12, y + 4, 140, 16, id + ID_NAME);
    bar = add("SCROLLBAR", "", SBS_HORZ | WS_TABSTOP, 160, y + 3, 170, 17, id + ID_VOLUME);
    SetScrollRange(bar, SB_CTL, 0, VOLUME_FULL, FALSE);
    SetScrollPos(bar, SB_CTL, strips[i].volume, TRUE);
    add("STATIC", "", label, 338, y + 4, 50, 16, id + ID_VOLUME_TEXT);
    bar = add("SCROLLBAR", "", SBS_HORZ | WS_TABSTOP, 396, y + 3, 120, 17, id + ID_PAN);
    SetScrollRange(bar, SB_CTL, 0, 2 * PAN_MIDDLE, FALSE);
    SetScrollPos(bar, SB_CTL, strips[i].pan, TRUE);
    add("STATIC", "", label, 524, y + 4, 50, 16, id + ID_PAN_TEXT);
    add("BUTTON", "Mute", BS_AUTOCHECKBOX | WS_TABSTOP, 582, y + 2, 56, 19, id + ID_MUTE);
    add("BUTTON", "Play", BS_PUSHBUTTON | WS_TABSTOP, 644, y, 60, 24, id + ID_PLAY);
    set_volume(&strips[i]);
    set_pan(&strips[i]);
}

static void fill_window(void)
{
    RECT r = {0, 0, WIDTH, 0};
    int i;
    if (count > 0) {
        add("STATIC", "Volume", SS_LEFT, 160, 10, 100, 16, 0);
        add("STATIC", "Pan", SS_LEFT, 396, 10, 100, 16, 0);
    } else {
        add("STATIC", "Nothing to play. Start it with 16-bit PCM files: mixdesk [-l seconds] file.wav ...", SS_LEFT, 12, 24, WIDTH - 24, 16, 0);
        say("nothing to play");
    }
    for (i = 0; i < count; i++)
        add_controls(i);
    r.bottom = ROW_TOP + (count > 0 ? count : 1) * ROW_HEIGHT + 8;
    AdjustWindowRect(&r, (DWORD)GetWindowLongA(win, GWL_STYLE), TRUE);
    SetWindowPos(win, NULL, 0, 0, r.right - r.left, r.bottom - r.top, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
}

static LRESULT CALLBACK window_proc(HWND h, UINT msg, WPARAM wp, LPARAM lp)
{
    switch (msg) {
    case WM_HSCROLL:
        if (lp != 0)
            scrolled((HWND)lp, wp);
        return 0;
    case WM_COMMAND:
        command(h, LOWORD(wp));
        return 0;
    case WM_TIMER:
        if (wp == TIMER_ID)
            DestroyWindow(h);
        return 0;
    /* The control with the focus gets it back with the window. */
    case WM_ACTIVATE:
        if (LOWORD(wp) == WA_INACTIVE && IsChild(h, GetFocus()))
            last_focus = GetFocus();
        break;
    case WM_SETFOCUS:
        SetFocus(last_focus ? last_focus : GetNextDlgTabItem(h, NULL, FALSE));
        return 0;
    case WM_DESTROY:
        stop(strips, count);
        PostQuitMessage(0);
        return 0;
    }
    return DefWindowProcA(h, msg, wp, lp);
}

static BOOL make_window(HINSTANCE instance)
{
    WNDCLASSA wc;
    memset(&wc, 0, sizeof wc);
    wc.lpfnWndProc = window_proc;
    wc.hInstance = instance;
    wc.hIcon = LoadIconA(NULL, (LPCSTR)IDI_APPLICATION);
    wc.hCursor = LoadCursorA(NULL, (LPCSTR)IDC_ARROW);
    wc.hbrBackground = (HBRUSH)(COLOR_BTNFACE + 1);
    wc.lpszMenuName = MAKEINTRESOURCEA(IDR_MENU);
    wc.lpszClassName = CLASS_NAME;
    font = CreateFontA(-12, 0, 0, 0, FW_NORMAL, FALSE, FALSE, FALSE, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, DEFAULT_QUALITY,
                       DEFAULT_PITCH | FF_SWISS, "Segoe UI");
    if (RegisterClassA(&wc))
        win = CreateWindowExA(0, CLASS_NAME, "Mixdesk", WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN, CW_USEDEFAULT,
                              CW_USEDEFAULT, WIDTH, 200, NULL, NULL, instance, NULL);
    if (win == NULL)
        say("the window cannot be made: error %lu", GetLastError());
    return win != NULL;
}

int WINAPI WinMain(HINSTANCE instance, HINSTANCE prev, LPSTR cmdline, int show)
{
    HANDLE thread;
    MSG m;
    int i, seconds = 0;
    (void)prev;
    (void)cmdline;
    if (!make_window(instance) || !open_sound())
        return 1;
    for (i = 1; i < __argc; i++) {
        if (strcmp(__argv[i], "-l") == 0 && i + 1 < __argc)
            seconds = atoi(__argv[++i]);
        else if (count < STRIP_MAX)
            add_strip(__argv[i]);
        else
            say("no strip is left for %s", __argv[i]);
    }
    fill_window();
    InitializeCriticalSection(&lock);
    closing = CreateEventA(NULL, TRUE, FALSE, NULL);
    thread = CreateThread(NULL, 0, keep_filled, NULL, 0, NULL);
    if (closing == NULL || thread == NULL) {
        say("the thread cannot be started: error %lu", GetLastError());
        return 1;
    }
    ShowWindow(win, show);
    UpdateWindow(win);
    start(strips, count);
    if (seconds > 0)
        SetTimer(win, TIMER_ID, (UINT)seconds * 1000, NULL);
    while (GetMessageA(&m, NULL, 0, 0) > 0) {
        if (!IsDialogMessageA(win, &m)) {
            TranslateMessage(&m);
            DispatchMessageA(&m);
        }
    }
    SetEvent(closing);
    WaitForSingleObject(thread, INFINITE);
    CloseHandle(thread);
    CloseHandle(closing);
    for (i = 0; i < count; i++)
        close_strip(&strips[i]);
    IDirectSoundBuffer_Release(primary);
    IDirectSound8_Release(ds);
    DeleteCriticalSection(&lock);
    DeleteObject(font);
    say("exit %d", (int)m.wParam);
    return (int)m.wParam;
}
