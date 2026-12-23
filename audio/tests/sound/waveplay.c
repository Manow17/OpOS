/* waveplay SEED FRAMES: plays seeded samples (48 kHz, 16 bits, stereo)
   through waveOut in buffers of many sizes, eight of them in the queue at a
   time (at least 170 ms), and checks that the device's position ends at the last frame. The
   harness looks for the same samples in the WAV. */
// libs: winmm user32
#include "mmsound.h"

#define QUEUE 8

static const DWORD sizes[QUEUE] = { 9600, 1, 4801, 77, 960, 2047, 13, 480 };

int main(int argc, char **argv)
{
    WAVEFORMATEX format = { WAVE_FORMAT_PCM, 2, 48000, 192000, 4, 16, 0 };
    WAVEHDR header[QUEUE];
    MMTIME time;
    LARGE_INTEGER frequency, before, after;
    HANDLE done = CreateEventA(NULL, FALSE, FALSE, NULL);
    HWAVEOUT wave;
    MMRESULT r;
    short *samples;
    DWORD frames, at = 0, n = 0, i, heard;
    if (argc != 3)
        fail("waveplay SEED FRAMES", argc);
    frames = strtoul(argv[2], NULL, 10);
    samples = malloc(frames * 4);
    noise(strtoul(argv[1], NULL, 10), samples, frames * 2);
    wait_for_sound();
    QueryPerformanceFrequency(&frequency);

    r = waveOutOpen(&wave, WAVE_MAPPER, &format, (DWORD_PTR)done, 0, CALLBACK_EVENT);
    if (r)
        fail("waveOutOpen", r);
    memset(header, 0, sizeof header);
    QueryPerformanceCounter(&before);
    while (at < frames) {
        WAVEHDR *h = &header[n % QUEUE];
        DWORD count = sizes[n % QUEUE];
        while (h->lpData && !(h->dwFlags & WHDR_DONE))
            WaitForSingleObject(done, 1000);
        if (h->lpData)
            waveOutUnprepareHeader(wave, h, sizeof *h);
        if (count > frames - at)
            count = frames - at;
        memset(h, 0, sizeof *h);
        h->lpData = (char *)(samples + 2 * at);
        h->dwBufferLength = count * 4;
        r = waveOutPrepareHeader(wave, h, sizeof *h);
        if (!r)
            r = waveOutWrite(wave, h, sizeof *h);
        if (r)
            fail("waveOutWrite", r);
        at += count;
        if (++n == QUEUE) {
            /* From the first write to the first frame heard. */
            do {
                Sleep(1);
                time.wType = TIME_SAMPLES;
                waveOutGetPosition(wave, &time, sizeof time);
                QueryPerformanceCounter(&after);
            } while (time.u.sample == 0 && after.QuadPart - before.QuadPart < 5 * frequency.QuadPart);
            printf("OPOS-METRIC audio_latency api=winmm ms=%.1f\n",
                   1000.0 * (double)(after.QuadPart - before.QuadPart) / (double)frequency.QuadPart - time.u.sample / 48.0);
        }
    }
    for (i = 0; i < QUEUE; i++) {
        while (header[i].lpData && !(header[i].dwFlags & WHDR_DONE))
            if (WaitForSingleObject(done, 5000) == WAIT_TIMEOUT)
                fail("a buffer never came back", (long)i);
        if (header[i].lpData)
            waveOutUnprepareHeader(wave, &header[i], sizeof header[i]);
    }
    time.wType = TIME_SAMPLES;
    waveOutGetPosition(wave, &time, sizeof time);
    heard = time.u.sample;
    r = waveOutClose(wave);
    if (r)
        fail("waveOutClose", r);
    if (heard != frames)
        fail("the position at the end is", (long)heard);
    printf("waveplay: done\n");
    return 0;
}
