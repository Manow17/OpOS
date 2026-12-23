/* soundplay SEED FRAMES: plays WAV files of seeded samples (48 kHz, 16
   bits, stereo) with PlaySound: SEED from a file, SEED + 1 from memory,
   SEED + 2 in a loop until it is stopped. The harness looks for them in
   the WAV. */
// libs: winmm user32
#include "mmsound.h"

/* A WAV file in memory of `frames` frames; `size` is its length. */
static BYTE *make(unsigned long long seed, DWORD frames, DWORD *size)
{
    DWORD data = frames * 4;
    WAVEFORMATEX format = { WAVE_FORMAT_PCM, 2, 48000, 192000, 4, 16, 0 };
    BYTE *file = malloc(44 + data);
    DWORD riff = 36 + data, sixteen = 16;
    memcpy(file, "RIFF", 4);
    memcpy(file + 4, &riff, 4);
    memcpy(file + 8, "WAVEfmt ", 8);
    memcpy(file + 16, &sixteen, 4);
    memcpy(file + 20, &format, 16);
    memcpy(file + 36, "data", 4);
    memcpy(file + 40, &data, 4);
    noise(seed, (short *)(file + 44), frames * 2);
    *size = 44 + data;
    return file;
}

int main(int argc, char **argv)
{
    unsigned long long seed;
    DWORD frames, size, written, ms;
    BYTE *sound;
    HANDLE f;
    if (argc != 3)
        fail("soundplay SEED FRAMES", argc);
    seed = strtoul(argv[1], NULL, 10);
    frames = strtoul(argv[2], NULL, 10);
    ms = frames / 48;
    wait_for_sound();

    sound = make(seed, frames, &size);
    f = CreateFileA("soundplay.wav", GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    if (f == INVALID_HANDLE_VALUE || !WriteFile(f, sound, size, &written, NULL) || written != size)
        fail("writing soundplay.wav", (long)GetLastError());
    CloseHandle(f);
    if (!PlaySoundA("soundplay.wav", NULL, SND_FILENAME | SND_SYNC | SND_NODEFAULT))
        fail("PlaySound of a file", (long)GetLastError());
    DeleteFileA("soundplay.wav");
    free(sound);

    sound = make(seed + 1, frames, &size);
    if (!PlaySoundA((LPCSTR)sound, NULL, SND_MEMORY | SND_SYNC | SND_NODEFAULT))
        fail("PlaySound from memory", (long)GetLastError());
    free(sound);

    sound = make(seed + 2, frames, &size);
    if (!PlaySoundA((LPCSTR)sound, NULL, SND_MEMORY | SND_ASYNC | SND_LOOP | SND_NODEFAULT))
        fail("PlaySound in a loop", (long)GetLastError());
    Sleep(3 * ms + 500);
    PlaySoundA(NULL, NULL, 0);
    free(sound);
    printf("soundplay: done\n");
    return 0;
}
