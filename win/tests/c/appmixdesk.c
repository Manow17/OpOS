/* Drives Mixdesk (audio/tests/apps/mixdesk.c), the DirectSound mixer,
   from outside (helpers/appdrive.h). It writes WAV files of zeros first:
   48 kHz stereo, 44.1 kHz mono with a chunk before its samples, 22.05 kHz
   stereo of three seconds (which Mixdesk streams), and one that is no WAV
   file. Then it moves the sliders by the messages a drag and a click on
   an arrow send (WM_HSCROLL) and by keys given to the slider, mutes, stops
   and plays files, lets the long one play past the end of its buffer
   twice, reads the controls back, and closes the window from its menu. A
   second run is with -l 1. Prints what the program says it did, with the
   volumes, pans and status bits it read back from DirectSound. */
// app: mixdesk
// libs: user32
#define _CRT_SECURE_NO_WARNINGS
#include "helpers/appdrive.h"
#include "../../../audio/tests/apps/mixdesk.h"

static const char *const FILES[4] = {"mix-a.wav", "mix-b.wav", "mix-long.wav", "mix-bad.wav"};

/* On Windows a PC without sound output, or one so busy that the program's
   thread did not run for most of a second, says nothing about DirectSound.
   (Only Windows may say so: from OpOS the line is a difference.) */
static int filter(char *l)
{
    if (strstr(l, "DirectSoundCreate8 failed: 88780078")) {
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: no sound device\n");
        ExitProcess(0);
    }
    if (strstr(l, "underrun"))
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: the PC was too busy (%s)\n", l);
    return 1;
}

/* The path of a file beside this program. */
static const char *beside(const char *name)
{
    static char path[MAX_PATH];
    char suffix[32];
    ad_where(path, suffix);
    strcat(path, name);
    return path;
}

static void write_file(const char *name, const void *head, DWORD n, DWORD zeros)
{
    static const char zero[4096];
    DWORD done;
    HANDLE f = CreateFileA(beside(name), GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, NULL);
    if (f == INVALID_HANDLE_VALUE) {
        printf("FAILED: cannot write %s: error %lu\n", name, GetLastError());
        exit(1);
    }
    WriteFile(f, head, n, &done, NULL);
    for (; zeros > 0; zeros -= done)
        if (!WriteFile(f, zero, zeros < sizeof zero ? zeros : sizeof zero, &done, NULL) || done == 0)
            break;
    CloseHandle(f);
}

/* A WAV file of `ms` milliseconds of silence, with a chunk of 5 bytes
   before its samples if `extra`. */
static void write_wav(const char *name, DWORD rate, WORD channels, DWORD ms, int extra)
{
    struct {
        char riff[4];
        DWORD riff_size;
        char wave[4], fmt[4];
        DWORD fmt_size;
        WORD tag, channels;
        DWORD rate, per_second;
        WORD frame, bits;
    } h = {{'R', 'I', 'F', 'F'}, 0, {'W', 'A', 'V', 'E'}, {'f', 'm', 't', ' '}, 16, 1, 0, 0, 0, 0, 16};
    char head[128];
    DWORD n = sizeof h, bytes = rate * ms / 1000 * channels * 2;
    h.channels = channels;
    h.rate = rate;
    h.frame = (WORD)(channels * 2);
    h.per_second = rate * h.frame;
    h.riff_size = sizeof h - 8 + (extra ? 14 : 0) + 8 + bytes;
    memcpy(head, &h, sizeof h);
    if (extra) {
        memcpy(head + n, "note\5\0\0\0hello\0", 14); /* padded to an even length */
        n += 14;
    }
    memcpy(head + n, "data", 4);
    memcpy(head + n + 4, &bytes, 4);
    write_file(name, head, n + 8, bytes);
}

static void start(App *a, const char *args)
{
    ad_run(a, "mixdesk", args);
    a->filter = filter;
    printf("started mixdesk %s\n", args);
}

static HWND win;

static HWND control(int strip, int id)
{
    return GetDlgItem(win, STRIP(strip) + id);
}

static void menu(int id)
{
    PostMessageA(win, WM_COMMAND, MAKEWPARAM(id, 0), 0);
}

/* What a slider sends as it is dragged to `pos`, or for another code. */
static void slider(int strip, int id, int code, int pos)
{
    PostMessageA(win, WM_HSCROLL, MAKEWPARAM(code, pos), (LPARAM)control(strip, id));
}

/* A key for a slider, which makes the message of it itself. */
static void key(int strip, int id, UINT vk)
{
    LPARAM scan = 1 | (LPARAM)MapVirtualKeyA(vk, MAPVK_VK_TO_VSC) << 16 | 1 << 24;
    PostMessageA(control(strip, id), WM_KEYDOWN, vk, scan);
    PostMessageA(control(strip, id), WM_KEYUP, vk, scan | (LPARAM)0xC0000000);
}

/* A click on the Mute box: it turns its check mark and tells the window. */
static void mute(int strip, int on)
{
    SendMessageA(control(strip, ID_MUTE), BM_SETCHECK, on ? BST_CHECKED : BST_UNCHECKED, 0);
    ad_press(win, STRIP(strip) + ID_MUTE);
}

static const char *text(int strip, int id, char *to)
{
    to[0] = 0;
    SendMessageA(control(strip, id), WM_GETTEXT, 32, (LPARAM)to);
    return to;
}

/* The controls of the three strips. */
static void show(void)
{
    char name[32], volume[32], pan[32], button[32];
    int i;
    for (i = 0; i < 3; i++) {
        int v = (int)SendMessageA(control(i, ID_VOLUME), SBM_GETPOS, 0, 0);
        int p = (int)SendMessageA(control(i, ID_PAN), SBM_GETPOS, 0, 0);
        int m = (int)SendMessageA(control(i, ID_MUTE), BM_GETCHECK, 0, 0);
        text(i, ID_NAME, name);
        text(i, ID_VOLUME_TEXT, volume);
        text(i, ID_PAN_TEXT, pan);
        text(i, ID_PLAY, button);
        printf("  %s: volume %d (%s), pan %d (%s), mute %d, button \"%s\"\n", name, v, volume, p, pan, m, button);
    }
    printf("  a fourth strip: %s\n", control(3, ID_NAME) ? "yes" : "no");
}

int main(void)
{
    App a;
    DWORD started;
    int i;
    write_wav(FILES[0], 48000, 2, 500, 0);
    write_wav(FILES[1], 44100, 1, 300, 1);
    write_wav(FILES[2], 22050, 2, 3000, 0);
    write_file(FILES[3], "This is no sound.\r\n", 19, 0);

    start(&a, "mix-a.wav mix-b.wav mix-bad.wav mix-long.wav");
    ad_expect(&a, "playing mix-long.wav");
    win = ad_window(&a, "MixdeskWindow", "Mixdesk", NULL);
    show();

    printf("-- the volume dragged, by its arrow, by keys, to its ends\n");
    slider(0, ID_VOLUME, SB_THUMBTRACK, 55);
    ad_expect(&a, "volume of mix-a.wav");
    slider(0, ID_VOLUME, SB_THUMBTRACK, 50);
    slider(0, ID_VOLUME, SB_THUMBPOSITION, 50);
    slider(0, ID_VOLUME, SB_ENDSCROLL, 0);
    ad_expect(&a, "volume of mix-a.wav");
    slider(0, ID_VOLUME, SB_LINELEFT, 0);
    ad_expect(&a, "volume of mix-a.wav");
    key(0, ID_VOLUME, VK_RIGHT);
    ad_expect(&a, "volume of mix-a.wav");
    key(0, ID_VOLUME, VK_PRIOR);
    ad_expect(&a, "volume of mix-a.wav");
    slider(2, ID_VOLUME, SB_LEFT, 0);
    ad_expect(&a, "volume of mix-long.wav");
    slider(2, ID_VOLUME, SB_RIGHT, 0);
    ad_expect(&a, "volume of mix-long.wav");

    printf("-- the pan\n");
    slider(0, ID_PAN, SB_THUMBPOSITION, 10);
    ad_expect(&a, "pan of mix-a.wav");
    slider(1, ID_PAN, SB_PAGERIGHT, 0);
    ad_expect(&a, "pan of mix-b.wav");
    key(1, ID_PAN, VK_END);
    ad_expect(&a, "pan of mix-b.wav");
    slider(2, ID_PAN, SB_LEFT, 0);
    ad_expect(&a, "pan of mix-long.wav");
    slider(2, ID_PAN, SB_THUMBPOSITION, PAN_MIDDLE);
    ad_expect(&a, "pan of mix-long.wav");

    printf("-- mute, and the volume meanwhile\n");
    mute(1, 1);
    ad_expect(&a, "muted mix-b.wav");
    slider(1, ID_VOLUME, SB_THUMBPOSITION, 40);
    ad_expect(&a, "volume of mix-b.wav");
    show();
    mute(1, 0);
    ad_expect(&a, "unmuted mix-b.wav");

    printf("-- one stopped and played, while the long one goes on\n");
    ad_press(win, STRIP(0) + ID_PLAY);
    ad_expect(&a, "stopped mix-a.wav");
    show();
    ad_press(win, STRIP(0) + ID_PLAY);
    ad_expect(&a, "playing mix-a.wav");
    Sleep(2500);

    printf("-- Mixer: Stop All, Play All, Exit\n");
    menu(IDM_STOP_ALL);
    ad_expect(&a, "stopped mix-long.wav");
    show();
    menu(IDM_PLAY_ALL);
    ad_expect(&a, "playing mix-long.wav");
    menu(IDM_EXIT);
    ad_finish(&a);

    printf("-- one second\n");
    start(&a, "-l 1 mix-a.wav mix-long.wav");
    started = GetTickCount();
    ad_expect(&a, "stopped mix-long.wav");
    printf("after a second or more: %s\n", GetTickCount() - started >= 950 ? "yes" : "no");
    ad_finish(&a);

    for (i = 0; i < 4; i++)
        DeleteFileA(beside(FILES[i]));
    return 0;
}
