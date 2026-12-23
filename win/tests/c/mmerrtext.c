/* The texts of multimedia errors: which codes waveOutGetErrorText,
   waveInGetErrorText, midiOutGetErrorText and midiInGetErrorText know, the
   texts that are one short sentence (of the longer ones only that there is
   one, as OpOS words them itself), buffers too short for them, and the
   arguments refused. */
// libs: winmm user32
#include <windows.h>
#include <mmsystem.h>
#include <stdio.h>
#include <string.h>

typedef MMRESULT(WINAPI *text_w)(MMRESULT, LPWSTR, UINT);
typedef MMRESULT(WINAPI *text_a)(MMRESULT, LPSTR, UINT);

static int is_short(UINT code)
{
    return code <= 20 && code != 4 && code != 7 && code != 8;
}

static void texts(const char *what, text_w w, text_a a)
{
    printf("%s\n", what);
    UINT last = 0;
    for (UINT code = 0; code <= 1000; code++) {
        WCHAR wide[400];
        char narrow[400];
        memset(wide, 0x55, sizeof wide);
        memset(narrow, 0x55, sizeof narrow);
        UINT r = w(code, wide, 400);
        UINT ra = a(code, narrow, 400);
        int same = r == ra && lstrlenW(wide) == lstrlenA(narrow);
        for (int i = 0; same && narrow[i]; i++)
            same = wide[i] == (WCHAR)(unsigned char)narrow[i];
        if (!same)
            printf("  %u: the A form differs, %u and %u\n", code, r, ra);
        if (r == 0 && (is_short(code) || code == 71))
            printf("  %u: \"%s\"\n", code, narrow);
        else if (r == 0)
            printf("  %u: %s\n", code, narrow[0] ? "a text" : "empty");
        else if (r != last)
            printf("  %u: %u, \"%s\"\n", code, r, narrow);
        last = r;
    }
}

static void sizes(void)
{
    printf("short buffers\n");
    for (UINT size = 0; size <= 6; size++) {
        WCHAR wide[16];
        char narrow[16];
        memset(wide, 0x55, sizeof wide);
        memset(narrow, 0x55, sizeof narrow);
        UINT r = waveOutGetErrorTextW(MMSYSERR_BADDEVICEID, wide, size);
        UINT ra = waveOutGetErrorTextA(MMSYSERR_BADDEVICEID, narrow, size);
        printf("  %u: %u %u,", size, r, ra);
        for (int i = 0; i < 7; i++)
            printf(" %x/%x", wide[i], (unsigned char)narrow[i]);
        printf("\n");
    }
}

static void refused(void)
{
    WCHAR wide[16];
    char narrow[16];
    static const UINT codes[] = {MMSYSERR_BADDEVICEID, 9999, (UINT)-1, 0x10002};
    printf("arguments\n");
    for (int i = 0; i < 4; i++) {
        UINT null_w = waveOutGetErrorTextW(codes[i], NULL, 10);
        UINT null_a = waveOutGetErrorTextA(codes[i], NULL, 10);
        UINT none_w = waveOutGetErrorTextW(codes[i], NULL, 0);
        UINT none_a = waveOutGetErrorTextA(codes[i], NULL, 0);
        UINT zero_w = waveOutGetErrorTextW(codes[i], wide, 0);
        UINT zero_a = waveOutGetErrorTextA(codes[i], narrow, 0);
        UINT r_w = waveOutGetErrorTextW(codes[i], wide, 16);
        UINT r_a = waveOutGetErrorTextA(codes[i], narrow, 16);
        printf("  %#x: NULL %u %u, NULL of 0 %u %u, 0 %u %u, 16 %u %u \"%s\"\n", codes[i], null_w, null_a, none_w, none_a, zero_w, zero_a, r_w, r_a, narrow);
    }
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    texts("waveOut", waveOutGetErrorTextW, waveOutGetErrorTextA);
    texts("waveIn", waveInGetErrorTextW, waveInGetErrorTextA);
    texts("midiOut", midiOutGetErrorTextW, midiOutGetErrorTextA);
    texts("midiIn", midiInGetErrorTextW, midiInGetErrorTextA);
    sizes();
    refused();
    return 0;
}
