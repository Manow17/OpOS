/* jukebox: plays WAV files one after another through waveOut.

   jukebox [-l seconds] file.wav ...

   Takes 8- and 16-bit PCM, mono or stereo, at any rate the sound output
   takes. With -l each file is repeated without a gap for so many seconds
   (and cut there if it is longer). The files are read with the mmio
   functions while they play: a ring of eight buffers of 50 ms goes round
   between this program and the device, which sets an event whenever it
   gives one back.

   Says what it plays and, at the end of each file, how many samples the
   device has played. Exit code 1 if a file could not be played; the
   others are. */
// libs: winmm avrt
#define _CRT_SECURE_NO_WARNINGS
#include <windows.h>
#include <mmsystem.h>
#include <avrt.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define BUFFERS 8
#define BUFFERS_A_SECOND 20
#define MAX_SECONDS 3600
/* A device that gives no buffer back for so long has stopped. */
#define PATIENCE_MS 10000

/* An open WAV file. A sample here is one for each channel. */
typedef struct {
    HMMIO file;
    WAVEFORMATEX format;
    LONG start;    /* where the samples are in the file */
    DWORD samples; /* how many there are */
    DWORD left;    /* bytes of them not read yet */
} Wav;

static void say(const char *name, const char *text, ...)
{
    va_list args;
    printf("jukebox: %s: ", name);
    va_start(args, text);
    vprintf(text, args);
    va_end(args);
    printf("\n");
    fflush(stdout);
}

static const char *wave_error(MMRESULT r)
{
    static char other[32];
    switch (r) {
    case MMSYSERR_NODRIVER:
    case MMSYSERR_BADDEVICEID:
        return "there is no sound output";
    case MMSYSERR_ALLOCATED:
        return "the sound output is in use";
    case MMSYSERR_NOMEM:
        return "not enough memory";
    case WAVERR_BADFORMAT:
        return "the device does not take this format";
    }
    sprintf(other, "sound output error %u", r);
    return other;
}

/* Finds the format and the samples of the file; returns what is wrong
   with it, or NULL. */
static const char *read_header(Wav *w)
{
    WAVEFORMATEX *f = &w->format;
    MMCKINFO riff, chunk;
    riff.fccType = mmioFOURCC('W', 'A', 'V', 'E');
    if (mmioDescend(w->file, &riff, NULL, MMIO_FINDRIFF))
        return "not a WAV file";
    chunk.ckid = mmioFOURCC('f', 'm', 't', ' ');
    if (mmioDescend(w->file, &chunk, &riff, MMIO_FINDCHUNK))
        return "it has no format";
    if (chunk.cksize < sizeof(PCMWAVEFORMAT) || mmioRead(w->file, (HPSTR)f, sizeof(PCMWAVEFORMAT)) != sizeof(PCMWAVEFORMAT))
        return "its format is cut short";
    if (f->wFormatTag != WAVE_FORMAT_PCM)
        return "it is compressed";
    if ((f->wBitsPerSample != 8 && f->wBitsPerSample != 16) || (f->nChannels != 1 && f->nChannels != 2))
        return "it is not 8 or 16 bits, mono or stereo";
    if (f->nBlockAlign != f->nChannels * f->wBitsPerSample / 8)
        return "its format makes no sense";
    f->nAvgBytesPerSec = f->nSamplesPerSec * f->nBlockAlign;

    mmioAscend(w->file, &chunk, 0);
    chunk.ckid = mmioFOURCC('d', 'a', 't', 'a');
    if (mmioDescend(w->file, &chunk, &riff, MMIO_FINDCHUNK))
        return "it has no samples";
    /* (mmioDescend makes the last chunk of a file that was cut off as
       long as what is left of it.) */
    w->start = (LONG)chunk.dwDataOffset;
    w->samples = chunk.cksize / f->nBlockAlign;
    w->left = w->samples * f->nBlockAlign;
    return NULL;
}

/* Reads the next `bytes` of samples, from the first one again after the
   last. */
static BOOL read_samples(Wav *w, char *to, DWORD bytes)
{
    while (bytes > 0) {
        DWORD n;
        if (w->left == 0) {
            if (mmioSeek(w->file, w->start, SEEK_SET) == -1)
                return FALSE;
            w->left = w->samples * w->format.nBlockAlign;
        }
        n = min(bytes, w->left);
        if (mmioRead(w->file, to, (LONG)n) != (LONG)n)
            return FALSE;
        w->left -= n;
        to += n;
        bytes -= n;
    }
    return TRUE;
}

/* Waits until the device has given buffer `h` back. */
static BOOL wait_for(const WAVEHDR *h, HANDLE returned)
{
    while (!(h->dwFlags & WHDR_DONE))
        if (WaitForSingleObject(returned, PATIENCE_MS) != WAIT_OBJECT_0)
            return FALSE;
    return TRUE;
}

/* Sends the first `total` samples of the (repeated) file round the ring
   and waits until all are played; returns what went wrong, or NULL. */
static const char *stream(Wav *w, HWAVEOUT out, WAVEHDR *ring, HANDLE returned, DWORD total)
{
    DWORD most = ring[0].dwBufferLength;
    DWORD left = total * w->format.nBlockAlign;
    int n;
    /* Nothing is heard before the ring is full. */
    waveOutPause(out);
    for (n = 0; left > 0; n++) {
        WAVEHDR *h = &ring[n % BUFFERS];
        MMRESULT r;
        if (n == BUFFERS)
            waveOutRestart(out);
        if (!wait_for(h, returned))
            return "the sound output has stopped";
        h->dwBufferLength = min(left, most);
        if (!read_samples(w, h->lpData, h->dwBufferLength))
            return "the file cannot be read";
        r = waveOutWrite(out, h, sizeof *h);
        if (r)
            return wave_error(r);
        left -= h->dwBufferLength;
    }
    waveOutRestart(out);
    for (n = 0; n < BUFFERS; n++)
        if (!wait_for(&ring[n], returned))
            return "the sound output has stopped";
    return NULL;
}

/* How many samples the device has played. The last buffer may be back a
   moment before its end is heard: gives it a second to get to `total`. */
static MMRESULT position(HWAVEOUT out, const WAVEFORMATEX *f, DWORD total, DWORD *played)
{
    int tries;
    for (tries = 0;; tries++) {
        MMTIME t;
        MMRESULT r;
        t.wType = TIME_SAMPLES;
        r = waveOutGetPosition(out, &t, sizeof t);
        if (r)
            return r;
        /* A device that does not count samples answers in bytes. */
        *played = t.wType == TIME_SAMPLES ? t.u.sample : t.u.cb / f->nBlockAlign;
        if (*played == total || tries == 100)
            return MMSYSERR_NOERROR;
        Sleep(10);
    }
}

/* Plays `total` samples of the file; returns what went wrong, or NULL. */
static const char *play(Wav *w, DWORD total, DWORD *played)
{
    WAVEHDR ring[BUFFERS];
    HANDLE returned = CreateEvent(NULL, FALSE, FALSE, NULL);
    const char *error;
    char *memory;
    HWAVEOUT out;
    DWORD size;
    MMRESULT r;
    int i;
    r = waveOutOpen(&out, WAVE_MAPPER, &w->format, (DWORD_PTR)returned, 0, CALLBACK_EVENT);
    if (r) {
        CloseHandle(returned);
        return wave_error(r);
    }
    size = (w->format.nSamplesPerSec / BUFFERS_A_SECOND + 1) * w->format.nBlockAlign;
    memory = malloc(BUFFERS * size);
    if (memory == NULL) {
        error = "not enough memory";
    } else {
        memset(ring, 0, sizeof ring);
        for (i = 0; i < BUFFERS; i++) {
            ring[i].lpData = memory + i * size;
            ring[i].dwBufferLength = size;
            waveOutPrepareHeader(out, &ring[i], sizeof ring[i]);
            ring[i].dwFlags |= WHDR_DONE; /* free to be filled */
        }
        error = stream(w, out, ring, returned, total);
        if (error == NULL) {
            r = position(out, &w->format, total, played);
            if (r)
                error = wave_error(r);
        }
        waveOutReset(out); /* after an error buffers may still be queued */
        for (i = 0; i < BUFFERS; i++)
            waveOutUnprepareHeader(out, &ring[i], sizeof ring[i]);
        free(memory);
    }
    waveOutClose(out);
    CloseHandle(returned);
    return error;
}

/* Plays file `name`, for `seconds` if that is not 0. */
static BOOL play_file(char *name, DWORD seconds)
{
    Wav w;
    const char *error;
    DWORD total = 0, played = 0;
    memset(&w, 0, sizeof w);
    w.file = mmioOpen(name, NULL, MMIO_READ | MMIO_DENYWRITE | MMIO_ALLOCBUF);
    if (w.file == NULL) {
        say(name, "cannot be opened");
        return FALSE;
    }
    error = read_header(&w);
    if (error == NULL) {
        const WAVEFORMATEX *f = &w.format;
        say(name, "%lu Hz, %u bits, %s, %lu samples", f->nSamplesPerSec, f->wBitsPerSample, f->nChannels == 2 ? "stereo" : "mono", w.samples);
        total = seconds > 0 && w.samples > 0 ? seconds * f->nSamplesPerSec : w.samples;
        error = play(&w, total, &played);
    }
    mmioClose(w.file, 0);
    if (error) {
        say(name, "cannot be played: %s", error);
        return FALSE;
    }
    say(name, "played %lu of %lu samples", played, total);
    return TRUE;
}

int main(int argc, char **argv)
{
    DWORD seconds = 0;
    DWORD task = 0;
    int i = 1, code = 0;
    BOOL understood = TRUE;
    if (argc > 2 && strcmp(argv[1], "-l") == 0) {
        seconds = strtoul(argv[2], NULL, 10);
        understood = seconds > 0 && seconds <= MAX_SECONDS;
        i = 3;
    }
    if (!understood || i >= argc) {
        printf("usage: jukebox [-l seconds] file.wav ...\n"
               "-l repeats each file for 1 to %d seconds\n", MAX_SECONDS);
        return 1;
    }
    /* A busy PC must not empty the ring. */
    AvSetMmThreadCharacteristicsW(L"Playback", &task);
    for (; i < argc; i++)
        if (!play_file(argv[i], seconds))
            code = 1;
    return code;
}
