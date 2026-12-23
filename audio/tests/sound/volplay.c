/* volplay SECONDS: a steady tone (440 Hz, a quarter of full scale, 48 kHz,
   16 bits, stereo) through waveOut, for the tests of the desktop's volume:
   the volume panel lists the program, and the harness measures how loud the
   tone is in the WAV. winmm.dll is loaded by hand, so that a system whose
   winmm.dll has no waveOut yet can say what it waits for. */
#include <windows.h>
#include <mmsystem.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>

#define RATE 48000

typedef MMRESULT(WINAPI *open_fn)(HWAVEOUT *, UINT, const WAVEFORMATEX *, DWORD_PTR, DWORD_PTR, DWORD);
typedef MMRESULT(WINAPI *header_fn)(HWAVEOUT, WAVEHDR *, UINT);
typedef MMRESULT(WINAPI *close_fn)(HWAVEOUT);

static int failed(const char *what, unsigned code)
{
    printf("volplay: %s: %u\n", what, code);
    return 1;
}

int main(int argc, char **argv)
{
    WAVEFORMATEX format = { WAVE_FORMAT_PCM, 2, RATE, RATE * 4, 4, 16, 0 };
    HANDLE done = CreateEventA(NULL, FALSE, FALSE, NULL);
    DWORD seconds = argc > 1 ? strtoul(argv[1], NULL, 10) : 10, i;
    HMODULE winmm = LoadLibraryA("winmm.dll");
    WAVEHDR header = { 0 };
    HWAVEOUT wave;
    short *samples;
    MMRESULT r;
    open_fn open;
    header_fn prepare, write, unprepare;
    close_fn close;

    /* The desktop starts it, so its lines must not wait in a buffer. */
    setvbuf(stdout, NULL, _IONBF, 0);
    open = (open_fn)(void *)GetProcAddress(winmm, "waveOutOpen");
    if (!open) {
        printf("OPOS-WAITS: waveOutOpen (piece 15)\n");
        return 0;
    }
    prepare = (header_fn)(void *)GetProcAddress(winmm, "waveOutPrepareHeader");
    write = (header_fn)(void *)GetProcAddress(winmm, "waveOutWrite");
    unprepare = (header_fn)(void *)GetProcAddress(winmm, "waveOutUnprepareHeader");
    close = (close_fn)(void *)GetProcAddress(winmm, "waveOutClose");
    if (!prepare || !write || !unprepare || !close)
        return failed("an export of winmm.dll is missing", 0);

    /* One second, whose 440 periods join up when it is played again. */
    samples = malloc(RATE * 4);
    for (i = 0; i < RATE; i++)
        samples[2 * i] = samples[2 * i + 1] = (short)(8192 * sin(6.283185307179586 * 440 * i / RATE));
    r = open(&wave, WAVE_MAPPER, &format, (DWORD_PTR)done, 0, CALLBACK_EVENT);
    if (r)
        return failed("waveOutOpen", r);
    header.lpData = (char *)samples;
    header.dwBufferLength = RATE * 4;
    r = prepare(wave, &header, sizeof header);
    header.dwFlags |= WHDR_BEGINLOOP | WHDR_ENDLOOP;
    header.dwLoops = seconds;
    if (!r)
        r = write(wave, &header, sizeof header);
    if (r)
        return failed("waveOutWrite", r);
    printf("volplay: playing\n");
    while (!(header.dwFlags & WHDR_DONE))
        if (WaitForSingleObject(done, (seconds + 5) * 1000) == WAIT_TIMEOUT)
            return failed("the tone never ended", seconds);
    unprepare(wave, &header, sizeof header);
    r = close(wave);
    if (r)
        return failed("waveOutClose", r);
    printf("volplay: done\n");
    return 0;
}
