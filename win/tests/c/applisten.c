/* Drives Listen (audio/tests/apps/listen.c), the console WAV player on
   WASAPI: writes WAV files of zeros and some that are no good, has the
   player play them one by one, in lists and with -l, and prints what it
   says and its exit codes. That it plays to the end shows in the time it
   takes, of which only "long enough" is printed. */
// app: listen
// libs: user32
#define _CRT_SECURE_NO_WARNINGS
#include "helpers/appdrive.h"
#include <mmreg.h>

static char dir[MAX_PATH], suffix[32];
static const char *saved[32];
static int files;

/* ---------------------------------------------------------- the files ---- */

static const BYTE zeros[64000];
static BYTE file[sizeof zeros + 256];
static DWORD length;

static void put(const void *bytes, DWORD n)
{
    memcpy(file + length, bytes, n);
    length += n;
}

static void begin(void)
{
    length = 0;
    put("RIFF\0\0\0\0WAVE", 12);
}

static void chunk(const char *id, const void *bytes, DWORD n)
{
    put(id, 4);
    put(&n, 4);
    put(bytes, n);
    put(zeros, n & 1);
}

static void format(WORD tag, WORD channels, DWORD rate, WORD bits)
{
    PCMWAVEFORMAT w;
    w.wf.wFormatTag = tag;
    w.wf.nChannels = channels;
    w.wf.nSamplesPerSec = rate;
    w.wf.nBlockAlign = (WORD)(channels * bits / 8);
    w.wf.nAvgBytesPerSec = rate * w.wf.nBlockAlign;
    w.wBitsPerSample = bits;
    chunk("fmt ", &w, sizeof w);
}

static void path_of(char *path, const char *name)
{
    sprintf(path, "%s%s", dir, name);
}

static void save(const char *name)
{
    char path[2 * MAX_PATH];
    DWORD done = 0, riff = length - 8;
    HANDLE f;
    if (memcmp(file, "RIFF", 4) == 0)
        memcpy(file + 4, &riff, 4);
    path_of(path, name);
    f = CreateFileA(path, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, NULL);
    if (f == INVALID_HANDLE_VALUE || !WriteFile(f, file, length, &done, NULL) || done != length) {
        printf("FAILED: %s cannot be written: error %lu\n", name, GetLastError());
        exit(1);
    }
    CloseHandle(f);
    saved[files++] = name;
}

/* The usual file: a format, then samples. */
static void wav(const char *name, WORD tag, WORD channels, DWORD rate, WORD bits, DWORD frames)
{
    begin();
    format(tag, channels, rate, bits);
    chunk("data", zeros, frames * channels * bits / 8);
    save(name);
}

/* The samples before the format, which is an extensible one, and chunks of
   odd sizes between. */
static void unusual(const char *name)
{
    static const GUID pcm = {1, 0, 0x10, {0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71}};
    WAVEFORMATEXTENSIBLE x;
    memset(&x, 0, sizeof x);
    x.Format.wFormatTag = WAVE_FORMAT_EXTENSIBLE;
    x.Format.nChannels = 2;
    x.Format.nSamplesPerSec = 48000;
    x.Format.nAvgBytesPerSec = 192000;
    x.Format.nBlockAlign = 4;
    x.Format.wBitsPerSample = 16;
    x.Format.cbSize = 22;
    x.Samples.wValidBitsPerSample = 16;
    x.dwChannelMask = 3;
    x.SubFormat = pcm;
    begin();
    chunk("LIST", "INFOabc", 7);
    chunk("data", zeros, 4800 * 4);
    chunk("note", "x", 1);
    chunk("fmt ", &x, sizeof x);
    save(name);
}

/* A data chunk that says it is as long as can be. */
static void unfinished(const char *name)
{
    static const DWORD endless = 0xFFFFFFFF;
    begin();
    format(1, 2, 48000, 16);
    put("data", 4);
    put(&endless, 4);
    put(zeros, 4800 * 4 + 3);
    save(name);
}

static void good_files(void)
{
    wav("listen48.wav", WAVE_FORMAT_PCM, 2, 48000, 16, 16000);
    wav("listen44.wav", WAVE_FORMAT_PCM, 1, 44100, 16, 14700);
    wav("listen22.wav", WAVE_FORMAT_PCM, 2, 22050, 16, 7350);
    unusual("listenodd.wav");
    unfinished("listenlong.wav");
}

static void bad_files(void)
{
    begin();
    format(WAVE_FORMAT_PCM, 2, 48000, 16);
    length = 30; /* in the middle of the format */
    save("listencut.wav");
    begin();
    format(WAVE_FORMAT_PCM, 2, 48000, 16);
    save("listennodata.wav");
    begin();
    chunk("data", zeros, 400);
    save("listennofmt.wav");
    length = 0;
    put("This is no sound at all.", 24);
    save("listentext.wav");
    length = 0;
    save("listenempty.wav");
    wav("listennone.wav", WAVE_FORMAT_PCM, 2, 48000, 16, 0);
    wav("listenadpcm.wav", WAVE_FORMAT_ADPCM, 2, 48000, 4, 1000);
    wav("listenfloat.wav", WAVE_FORMAT_IEEE_FLOAT, 2, 48000, 32, 1000);
    wav("listen8.wav", WAVE_FORMAT_PCM, 1, 11025, 8, 1000);
    wav("listensix.wav", WAVE_FORMAT_PCM, 6, 48000, 16, 1000);
}

/* --------------------------------------------------------- the player ---- */

/* Leaves out how often the buffer ran dry, which is the PC's doing. A PC
   whose sound output is missing or taken away compares nothing. */
static int filter(char *line)
{
    static const char *const no_output[] = {"there is no sound output", "the sound output went away", "has the sound output to itself"};
    for (int i = 0; i < 3; i++)
        if (strstr(line, no_output[i]) != NULL)
            fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: %s\n", line);
    return strstr(line, "ran dry") == NULL;
}

/* Runs the player with these arguments to its end; how long that took. */
static DWORD play(const char *args)
{
    App a;
    DWORD start = GetTickCount();
    printf("-- listen %s\n", args);
    ad_run(&a, "listen", args);
    a.filter = filter;
    ad_finish(&a);
    fflush(stdout);
    return GetTickCount() - start;
}

int main(void)
{
    char path[2 * MAX_PATH];
    DWORD took;
    ad_where(dir, suffix);
    good_files();
    play("listen48.wav");
    play("listen44.wav");
    play("listen22.wav");
    play("listenodd.wav");
    play("listenlong.wav");
    play("listen48.wav listen44.wav listen22.wav");
    took = play("-l 1 listen48.wav");
    printf("took a second: %s\n", took >= 900 ? "yes" : "no");
    play("-l 1 listen44.wav listen22.wav");

    bad_files();
    play("listencut.wav");
    play("listennodata.wav");
    play("listennofmt.wav");
    play("listentext.wav");
    play("listenempty.wav");
    play("listennone.wav");
    play("listenadpcm.wav");
    play("listenfloat.wav");
    play("listen8.wav");
    play("listensix.wav");
    play("listenmissing.wav");
    play("listenmissing.wav listen48.wav listennone.wav listen22.wav");

    play("");
    play("-l");
    play("-l 5");
    play("-l 0 listen48.wav");
    play("-l soon listen48.wav");
    for (int i = 0; i < files; i++) {
        path_of(path, saved[i]);
        DeleteFileA(path);
    }
    return 0;
}
