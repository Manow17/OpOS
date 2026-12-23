/* waveOutSetVolume and waveOutGetVolume: full at first; the volume of an
   open device, which leaves the others alone; the device's own, by its id
   and by the mapper's, which every open device and those opened later take
   on; both while a buffer plays; and the errors. It checks itself against
   Microsoft's documentation: one line for each check that fails and the
   exit code 1, else "ok". */
// opos only: on Windows it would turn the volume of the person at the PC
// libs: winmm user32
#include <windows.h>
#include <mmsystem.h>
#include <stdio.h>
#include <string.h>

#define FULL 0xFFFFFFFFu
#define MAPPER ((HWAVEOUT)(INT_PTR)-1)
#define BAD ((HWAVEOUT)0x1234)

static int failed;

static void expect(const char *what, DWORD got, DWORD wanted)
{
    if (got == wanted)
        return;
    printf("%s: %#lx, not %#lx\n", what, (unsigned long)got, (unsigned long)wanted);
    failed = 1;
}

static void volume(const char *what, HWAVEOUT h, DWORD wanted)
{
    DWORD v = 0x12345678;
    expect(what, waveOutGetVolume(h, &v), MMSYSERR_NOERROR);
    expect(what, v, wanted);
}

static void set(const char *what, HWAVEOUT h, DWORD v)
{
    expect(what, waveOutSetVolume(h, v), MMSYSERR_NOERROR);
}

int main(void)
{
    static WAVEFORMATEX format = {WAVE_FORMAT_PCM, 2, 44100, 176400, 4, 16, 0};
    static char silence[17640];
    HWAVEOUT a, b, c;
    WAVEHDR d;
    DWORD v = 0x12345678;
    setvbuf(stdout, NULL, _IONBF, 0);

    volume("the device at first", NULL, FULL);
    volume("the mapper at first", MAPPER, FULL);
    expect("open a", waveOutOpen(&a, 0, &format, 0, 0, 0), MMSYSERR_NOERROR);
    expect("open b", waveOutOpen(&b, WAVE_MAPPER, &format, 0, 0, 0), MMSYSERR_NOERROR);
    if (failed)
        return 1;
    volume("a at first", a, FULL);
    volume("b at first", b, FULL);

    /* An open device's own volume: left in the low word, right in the high. */
    set("set a", a, 0x40008000);
    volume("a, once set", a, 0x40008000);
    volume("b, once a is set", b, FULL);
    volume("the device, once a is set", NULL, FULL);
    set("silence a", a, 0);
    volume("a, silent", a, 0);

    /* The device's. */
    set("set the device", NULL, 0x20003000);
    volume("the device, once set", NULL, 0x20003000);
    volume("the mapper, once the device is set", MAPPER, 0x20003000);
    volume("a, once the device is set", a, 0x20003000);
    volume("b, once the device is set", b, 0x20003000);
    expect("open c", waveOutOpen(&c, 0, &format, 0, 0, 0), MMSYSERR_NOERROR);
    if (failed)
        return 1;
    volume("c, opened later", c, 0x20003000);
    set("set the mapper", MAPPER, 0xFFFF0001);
    volume("the device, once the mapper is set", NULL, 0xFFFF0001);
    volume("c, once the mapper is set", c, 0xFFFF0001);

    /* While it plays, and after a reset. */
    memset(&d, 0, sizeof d);
    d.lpData = silence;
    d.dwBufferLength = sizeof silence;
    waveOutPrepareHeader(a, &d, sizeof d);
    expect("write", waveOutWrite(a, &d, sizeof d), MMSYSERR_NOERROR);
    set("set a while it plays", a, 0x80008000);
    volume("a while it plays", a, 0x80008000);
    for (int i = 0; i < 500 && !(d.dwFlags & WHDR_DONE); i++)
        Sleep(10);
    expect("the buffer's flags", d.dwFlags, WHDR_DONE | WHDR_PREPARED);
    waveOutReset(a);
    volume("a after a reset", a, 0x80008000);
    waveOutUnprepareHeader(a, &d, sizeof d);

    /* Errors. */
    expect("get, NULL", waveOutGetVolume(a, NULL), MMSYSERR_INVALPARAM);
    expect("get, NULL, of the device", waveOutGetVolume(NULL, NULL), MMSYSERR_INVALPARAM);
    expect("get, bad handle", waveOutGetVolume(BAD, &v), MMSYSERR_BADDEVICEID);
    expect("get, bad handle, NULL", waveOutGetVolume(BAD, NULL), MMSYSERR_INVALPARAM);
    expect("set, bad handle", waveOutSetVolume(BAD, 0), MMSYSERR_BADDEVICEID);
    expect("what a failed get leaves", v, 0x12345678);
    volume("the device after the errors", NULL, 0xFFFF0001);
    expect("close a", waveOutClose(a), MMSYSERR_NOERROR);
    expect("get, closed", waveOutGetVolume(a, &v), MMSYSERR_BADDEVICEID);
    expect("set, closed", waveOutSetVolume(a, 0), MMSYSERR_BADDEVICEID);
    set("set the device to full", NULL, FULL);
    volume("b at the end", b, FULL);
    expect("close b", waveOutClose(b), MMSYSERR_NOERROR);
    expect("close c", waveOutClose(c), MMSYSERR_NOERROR);
    if (!failed)
        printf("ok\n");
    return failed;
}
