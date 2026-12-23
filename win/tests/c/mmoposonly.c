/* The parts of winmm that no test may call on Windows: MCI's commands, what
   sends notes to a MIDI device or sets a volume, and the system sounds of
   PlaySound, by name and by number. It checks itself: a line for each
   answer that is not the one expected, or else "ok".

   MCI's answers were measured on Windows 11 (with nothing open and nothing
   to play); the other ones are those of its documentation, or of the same
   functions' harmless relatives in mmabsent.c. */
// opos only: on Windows it could play sounds and set volumes
// libs: winmm user32 advapi32
#include <windows.h>
#include <mmsystem.h>
#include <stdio.h>
#include <string.h>

#define ALL ((MCIDEVICEID)-1)
#define COUNT(a) ((int)(sizeof(a) / sizeof *(a)))

static int failed;

static void expect(const char *what, DWORD got, DWORD want)
{
    if (got != want) {
        printf("%s: %lu, not %lu\n", what, got, want);
        failed = 1;
    }
}

#define EXPECT(call, want) expect(#call, (DWORD)(call), (want))

/* ----------------------------------------------------- MCI strings */

static const struct {
    const char *command;
    DWORD error;
} commands[] = {
    /* what is no command, or names no device */
    {"", MCIERR_MISSING_COMMAND_STRING},
    {" \t ", MCIERR_MISSING_COMMAND_STRING},
    {"nonsense", MCIERR_MISSING_DEVICE_NAME},
    {"nonsense x", MCIERR_UNRECOGNIZED_COMMAND},
    {"nonsense \"x", MCIERR_NO_CLOSING_QUOTE},
    {"cue all", MCIERR_UNRECOGNIZED_COMMAND},
    {"status", MCIERR_MISSING_DEVICE_NAME},
    {"status \"\" mode", MCIERR_MISSING_DEVICE_NAME},
    {"status \"none mode", MCIERR_NO_CLOSING_QUOTE},
    {"status \"none\"mode", MCIERR_EXTRA_CHARACTERS},
    {"close\nall", MCIERR_MISSING_DEVICE_NAME},
    /* a device that is not open */
    {"status none mode", MCIERR_INVALID_DEVICE_NAME},
    {"  STATUS\tnone  mode ", MCIERR_INVALID_DEVICE_NAME},
    {"\"status\" \"none\" mode", MCIERR_INVALID_DEVICE_NAME},
    {"status none mode notify", MCIERR_NOTIFY_ON_AUTO_OPEN},
    {"status none \"notify\"", MCIERR_INVALID_DEVICE_NAME},
    {"stop none NOTIFY", MCIERR_NOTIFY_ON_AUTO_OPEN},
    {"close none notify", MCIERR_INVALID_DEVICE_NAME},
    {"break none notify", MCIERR_INVALID_DEVICE_NAME},
    {"play none.wav", MCIERR_INVALID_DEVICE_NAME},
    {"play none.wav wait", MCIERR_INVALID_DEVICE_NAME},
    /* all devices, of which there are none */
    {"close all", 0},
    {"CLOSE \"ALL\" wait notify", 0},
    {"close all nosuchword", MCIERR_UNRECOGNIZED_KEYWORD},
    {"close all wait wait", MCIERR_DUPLICATE_FLAGS},
    {"stop all", 0},
    {"pause all", 0},
    {"resume all", 0},
    {"seek all to start", 0},
    {"set all door open", 0},
    {"save all", 0},
    {"record all", 0},
    {"status all mode", MCIERR_CANNOT_USE_ALL},
    {"info all product", MCIERR_CANNOT_USE_ALL},
    {"capability all can eject", MCIERR_CANNOT_USE_ALL},
    /* open */
    {"open none", MCIERR_INVALID_DEVICE_NAME},
    {"open none.wav type waveaudio alias x wait", MCIERR_INVALID_DEVICE_NAME},
    {"open none alias", MCIERR_MISSING_STRING_ARGUMENT},
    {"open none type", MCIERR_MISSING_STRING_ARGUMENT},
    {"open none alias \"x", MCIERR_NO_CLOSING_QUOTE},
    {"open none alias \"x\"y", MCIERR_EXTRA_CHARACTERS},
    {"open none alias x alias y", MCIERR_DUPLICATE_FLAGS},
    {"open none alias \"\"", MCIERR_INVALID_DEVICE_NAME},
    {"open none ALIAS ALL", MCIERR_DUPLICATE_ALIAS},
    {"open none \"alias\" all", MCIERR_INVALID_DEVICE_NAME},
    {"open all", MCIERR_CANNOT_USE_ALL},
    {"open all alias", MCIERR_MISSING_STRING_ARGUMENT},
    {"open all alias all", MCIERR_CANNOT_USE_ALL},
    {"open new", MCIERR_NEW_REQUIRES_ALIAS},
    {"open new type waveaudio alias x", MCIERR_INVALID_DEVICE_NAME},
    /* sysinfo */
    {"sysinfo all", MCIERR_MISSING_PARAMETER},
    {"sysinfo all open", MCIERR_MISSING_PARAMETER},
    {"sysinfo none", MCIERR_DEVICE_TYPE_REQUIRED},
    {"sysinfo none nosuchword", MCIERR_UNRECOGNIZED_KEYWORD},
    {"sysinfo none quantity name 1", MCIERR_FLAGS_NOT_COMPATIBLE},
    {"sysinfo none installname", MCIERR_INVALID_DEVICE_NAME},
    {"sysinfo all installname", MCIERR_CANNOT_USE_ALL},
    {"sysinfo all name", MCIERR_BAD_INTEGER},
    {"sysinfo all name 1x", MCIERR_BAD_INTEGER},
    {"sysinfo all name \"1\"", MCIERR_BAD_INTEGER},
    {"sysinfo all name 1", MCIERR_OUTOFRANGE},
    {"sysinfo vcr name 1:2 open", MCIERR_OUTOFRANGE},
};

static void strings(void)
{
    char a[40], room[16] = "x";
    wchar_t w[40], command[80];
    int i, k;
    for (i = 0; i < COUNT(commands); i++) {
        const char *c = commands[i].command;
        DWORD r;
        memset(a, 'x', sizeof a);
        r = mciSendStringA(c, a, COUNT(a), NULL);
        expect(c, r, commands[i].error);
        expect("  the answer's first character", a[0], 0);
        for (k = 0; k == 0 || c[k - 1]; k++)
            command[k] = (unsigned char)c[k];
        w[0] = 'x';
        r = mciSendStringW(command, w, COUNT(w), NULL);
        expect(c, r, commands[i].error);
        expect("  the answer's first character (W)", w[0], 0);
    }
    /* OpOS has no device of any type. */
    EXPECT(mciSendStringA("sysinfo all quantity", a, 12, NULL), 0);
    EXPECT(strcmp(a, "0"), 0);
    EXPECT(mciSendStringW(L"sysinfo WaveAudio quantity open", w, 12, NULL), 0);
    EXPECT(wcscmp(w, L"0"), 0);
    EXPECT(mciSendStringA("sysinfo all quantity", room, 11, NULL), MCIERR_PARAM_OVERFLOW);
    EXPECT(room[0], 0);
    EXPECT(mciSendStringA("sysinfo all quantity", NULL, 40, NULL), MCIERR_PARAM_OVERFLOW);
    EXPECT(mciSendStringA("close all", NULL, 0, NULL), 0);
    room[0] = 'x';
    EXPECT(mciSendStringA("nonsense", room, 0, NULL), MCIERR_MISSING_DEVICE_NAME);
    EXPECT(room[0], 'x');
}

/* ---------------------------------------------------- MCI messages */

static void messages(void)
{
    typedef BOOL(WINAPI * Execute)(LPCSTR);
    Execute execute = (Execute)(void *)GetProcAddress(GetModuleHandleA("winmm"), "mciExecute");
    MCI_OPEN_PARMSA a;
    MCI_OPEN_PARMSW w;
    MCI_SYSINFO_PARMSA info;
    DWORD number = 77;
#define SEND(id, message, flags, parms) mciSendCommandA(id, message, flags, (DWORD_PTR)(parms))

    EXPECT(SEND(1, MCI_CLOSE, 0, NULL), MCIERR_INVALID_DEVICE_ID);
    EXPECT(SEND(0, MCI_STATUS, 0, NULL), MCIERR_INVALID_DEVICE_ID);
    EXPECT(SEND(1, MCI_PLAY, MCI_NOTIFY, NULL), MCIERR_INVALID_DEVICE_ID);
    EXPECT(mciSendCommandW(1, 0xffff, 0, 0), MCIERR_INVALID_DEVICE_ID);
    EXPECT(SEND(ALL, MCI_CLOSE, 0, NULL), 0);
    EXPECT(mciSendCommandW(ALL, MCI_STOP, MCI_WAIT, 0), 0);
    EXPECT(SEND(1, 0x812, 0, NULL), 0); /* MCI_SOUND of old */

    memset(&a, 0, sizeof a);
    memset(&w, 0, sizeof w);
    EXPECT(SEND(0, MCI_OPEN, MCI_OPEN_TYPE, NULL), MCIERR_NULL_PARAMETER_BLOCK);
    EXPECT(SEND(0, MCI_OPEN, 0, &a), MCIERR_MISSING_PARAMETER);
    EXPECT(SEND(0, MCI_OPEN, MCI_OPEN_TYPE, &a), MCIERR_INVALID_DEVICE_NAME);
    EXPECT(SEND(0, MCI_OPEN, MCI_OPEN_ELEMENT, &a), MCIERR_INVALID_DEVICE_NAME);
    a.lpstrDeviceType = "waveaudio";
    a.lpstrElementName = "none.wav";
    a.lpstrAlias = "ALL";
    EXPECT(SEND(0, MCI_OPEN, MCI_OPEN_TYPE | MCI_OPEN_ELEMENT, &a), MCIERR_INVALID_DEVICE_NAME);
    EXPECT(SEND(0, MCI_OPEN, MCI_OPEN_ELEMENT, &a), MCIERR_EXTENSION_NOT_FOUND);
    EXPECT(SEND(0, MCI_OPEN, MCI_OPEN_TYPE | MCI_OPEN_ALIAS, &a), MCIERR_DUPLICATE_ALIAS);
    a.lpstrDeviceType = "all";
    EXPECT(SEND(0, MCI_OPEN, MCI_OPEN_TYPE, &a), MCIERR_DEVICE_OPEN);
    a.lpstrDeviceType = (LPCSTR)(UINT_PTR)MCI_DEVTYPE_WAVEFORM_AUDIO;
    EXPECT(SEND(0, MCI_OPEN, MCI_OPEN_TYPE | MCI_OPEN_TYPE_ID, &a), MCIERR_INVALID_DEVICE_NAME);
    a.lpstrDeviceType = (LPCSTR)(UINT_PTR)999;
    EXPECT(SEND(0, MCI_OPEN, MCI_OPEN_TYPE | MCI_OPEN_TYPE_ID, &a), MCIERR_EXTENSION_NOT_FOUND);
    w.lpstrDeviceType = L"waveaudio";
    w.lpstrAlias = L"all";
    EXPECT(mciSendCommandW(0, MCI_OPEN, MCI_OPEN_TYPE, (DWORD_PTR)&w), MCIERR_INVALID_DEVICE_NAME);
    EXPECT(mciSendCommandW(0, MCI_OPEN, MCI_OPEN_TYPE | MCI_OPEN_ALIAS, (DWORD_PTR)&w), MCIERR_DUPLICATE_ALIAS);
    EXPECT(a.wDeviceID, 0);

    memset(&info, 0, sizeof info);
    EXPECT(SEND(ALL, MCI_SYSINFO, MCI_SYSINFO_QUANTITY, NULL), MCIERR_NULL_PARAMETER_BLOCK);
    EXPECT(SEND(ALL, MCI_SYSINFO, MCI_SYSINFO_QUANTITY, &info), MCIERR_PARAM_OVERFLOW);
    info.lpstrReturn = (LPSTR)&number;
    info.dwRetSize = sizeof number;
    EXPECT(SEND(ALL, MCI_SYSINFO, 0, &info), MCIERR_MISSING_PARAMETER);
    EXPECT(SEND(ALL, MCI_SYSINFO, MCI_SYSINFO_INSTALLNAME, &info), MCIERR_CANNOT_USE_ALL);
    EXPECT(SEND(0, MCI_SYSINFO, MCI_SYSINFO_INSTALLNAME, &info), MCIERR_INVALID_DEVICE_NAME);
    EXPECT(SEND(0, MCI_SYSINFO, MCI_SYSINFO_QUANTITY, &info), MCIERR_DEVICE_TYPE_REQUIRED);
    EXPECT(SEND(ALL, MCI_SYSINFO, MCI_SYSINFO_NAME, &info), MCIERR_OUTOFRANGE);
    EXPECT(number, 77);
    EXPECT(SEND(ALL, MCI_SYSINFO, MCI_SYSINFO_QUANTITY | MCI_SYSINFO_OPEN, &info), 0);
    EXPECT(number, 0);

    /* Windows shows a message box when it fails, OpOS does not. */
    EXPECT(execute != NULL, 1);
    if (execute) {
        EXPECT(execute("close all"), TRUE);
        EXPECT(execute("play none.wav"), FALSE);
    }
}

/* -------------------------------------------- devices of no number */

static void devices(void)
{
    WAVEFORMATEX f = {WAVE_FORMAT_PCM, 1, 8000, 16000, 2, 16, 0};
    HWAVEIN in;
    HMIDIIN midi_in;
    HMIDIOUT midi_out, bad = (HMIDIOUT)(UINT_PTR)0x1234;
    HMIDISTRM stream = (HMIDISTRM)(UINT_PTR)0x1234;
    HMIXEROBJ mixer = (HMIXEROBJ)0;
    MIXERCONTROLDETAILS details;
    WAVEINCAPSA wave_caps;
    MIDIOUTCAPSA midi_caps;
    AUXCAPSA aux_caps;
    MIDIHDR d;
    DWORD values[2] = {0, 0};

    EXPECT(waveInGetNumDevs(), 0);
    EXPECT(midiInGetNumDevs(), 0);
    EXPECT(midiOutGetNumDevs(), 0);
    EXPECT(auxGetNumDevs(), 0);
    EXPECT(mixerGetNumDevs(), 0);
    EXPECT(waveInGetDevCapsA(0, &wave_caps, sizeof wave_caps), MMSYSERR_BADDEVICEID);
    EXPECT(waveInGetDevCapsA(WAVE_MAPPER, &wave_caps, sizeof wave_caps), MMSYSERR_BADDEVICEID);
    EXPECT(midiOutGetDevCapsA(MIDI_MAPPER, &midi_caps, sizeof midi_caps), MMSYSERR_BADDEVICEID);
    EXPECT(auxGetDevCapsA(AUX_MAPPER, &aux_caps, sizeof aux_caps), MMSYSERR_BADDEVICEID);
    EXPECT(waveInOpen(&in, WAVE_MAPPER, &f, 0, 0, 0), MMSYSERR_BADDEVICEID);
    EXPECT(waveInOpen(&in, 0, &f, 0, 0, 0), MMSYSERR_BADDEVICEID);
    EXPECT(midiInOpen(&midi_in, 0, 0, 0, 0), MMSYSERR_BADDEVICEID);
    EXPECT(midiOutOpen(&midi_out, MIDI_MAPPER, 0, 0, 0), MMSYSERR_BADDEVICEID);

    memset(&d, 0, sizeof d);
    EXPECT(midiOutShortMsg(NULL, 0x7f3c90), MMSYSERR_INVALHANDLE);
    EXPECT(midiOutShortMsg(bad, 0x7f3c90), MMSYSERR_INVALHANDLE);
    EXPECT(midiOutLongMsg(bad, &d, sizeof d), MMSYSERR_INVALHANDLE);
    EXPECT(midiOutLongMsg(NULL, NULL, 0), MMSYSERR_INVALHANDLE);
    EXPECT(midiStreamOut(stream, &d, sizeof d), MMSYSERR_INVALHANDLE);
    EXPECT(midiStreamOut(NULL, NULL, 0), MMSYSERR_INVALHANDLE);
    EXPECT(midiOutMessage(bad, 0x7fff, 0, 0), MMSYSERR_BADDEVICEID);
    EXPECT(midiOutSetVolume(NULL, 0xffffffff), MMSYSERR_BADDEVICEID);
    EXPECT(auxSetVolume(0, 0xffffffff), MMSYSERR_BADDEVICEID);

    memset(&details, 0, sizeof details);
    details.cbStruct = sizeof details;
    details.cChannels = 1;
    details.cbDetails = sizeof *values;
    details.paDetails = values;
    EXPECT(mixerSetControlDetails(mixer, &details, MIXER_SETCONTROLDETAILSF_VALUE), MMSYSERR_BADDEVICEID);
    EXPECT(mixerSetControlDetails(mixer, &details, MIXER_SETCONTROLDETAILSF_CUSTOM), MMSYSERR_BADDEVICEID);
    EXPECT(mixerSetControlDetails(mixer, &details, MIXER_OBJECTF_HMIXER), MMSYSERR_INVALHANDLE);
    EXPECT(mixerSetControlDetails(mixer, &details, 2), MMSYSERR_INVALFLAG);
    EXPECT(mixerSetControlDetails(mixer, NULL, 0), MMSYSERR_INVALPARAM);
    details.paDetails = NULL;
    EXPECT(mixerSetControlDetails(mixer, &details, 0), MMSYSERR_INVALPARAM);
}

/* --------------------------------------------------- system sounds */

#define SOUNDS "AppEvents\\Schemes\\Apps\\"

/* What a sound's key held before this program. */
struct kept {
    char key[120];
    char file[MAX_PATH];
    int there;
};

/* Gives the system sound `alias` of the program `app` a file. */
static void give(struct kept *k, const char *app, const char *alias, const char *file)
{
    DWORD size = sizeof k->file;
    HKEY key;
    sprintf(k->key, SOUNDS "%s\\%s\\.Current", app, alias);
    if (RegCreateKeyExA(HKEY_CURRENT_USER, k->key, 0, NULL, 0, KEY_ALL_ACCESS, NULL, &key, NULL)) {
        printf("no key for %s\n", alias);
        failed = 1;
        return;
    }
    k->there = !RegQueryValueExA(key, NULL, NULL, NULL, (BYTE *)k->file, &size);
    RegSetValueExA(key, NULL, 0, REG_SZ, (const BYTE *)file, (DWORD)strlen(file) + 1);
    RegCloseKey(key);
}

static void put_back(struct kept *k)
{
    HKEY key;
    if (!k->there) {
        /* The sound's own key goes too, unless it has more in it. */
        RegDeleteKeyA(HKEY_CURRENT_USER, k->key);
        *strrchr(k->key, '\\') = 0;
        RegDeleteKeyA(HKEY_CURRENT_USER, k->key);
    } else if (!RegOpenKeyExA(HKEY_CURRENT_USER, k->key, 0, KEY_SET_VALUE, &key)) {
        RegSetValueExA(key, NULL, 0, REG_SZ, (const BYTE *)k->file, (DWORD)strlen(k->file) + 1);
        RegCloseKey(key);
    }
}

/* 300 ms of silence. */
static int silent_file(const char *name)
{
    static const DWORD head[] = {0x46464952, 36 + 4800, 0x45564157, 0x20746d66, 16, 0x00010001, 8000, 16000, 0x00100002, 0x61746164, 4800};
    static const char silence[4800];
    DWORD done, ok;
    HANDLE h = CreateFileA(name, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    ok = WriteFile(h, head, sizeof head, &done, NULL) && WriteFile(h, silence, sizeof silence, &done, NULL);
    CloseHandle(h);
    return ok;
}

/* Where the system's sounds are; the test's disk may not have it. */
#define MEDIA "C:\\Windows\\Media"

/* Expects a sound to be played for its whole length, or not at all. */
static void plays(const char *what, LPCSTR name, DWORD flags, BOOL answer, int heard)
{
    DWORD start = GetTickCount(), took;
    expect(what, PlaySoundA(name, NULL, flags), answer);
    took = GetTickCount() - start;
    if (heard ? took < 250 : took >= 250) {
        printf("%s: took %lu ms\n", what, took);
        failed = 1;
    }
}

static void system_sounds(void)
{
    char temp[MAX_PATH], file[MAX_PATH + 40], own[MAX_PATH], *app, *end;
    struct kept test, off, gone, mine, standard, asterisk, bare;

    GetTempPathA(sizeof temp, temp);
    CreateDirectoryA(temp, NULL); /* OpOS names one that nothing makes yet */
    sprintf(file, "%smmoposonly%lu.wav", temp, GetCurrentProcessId());
    if (!silent_file(file)) {
        printf("cannot write %s\n", file);
        failed = 1;
        return;
    }
    GetModuleFileNameA(NULL, own, sizeof own);
    app = strrchr(own, '\\') + 1;
    end = strrchr(app, '.');
    if (end)
        *end = 0;
    memset(&test, 0, sizeof test);
    memset(&off, 0, sizeof off);
    memset(&gone, 0, sizeof gone);
    memset(&mine, 0, sizeof mine);
    memset(&standard, 0, sizeof standard);
    memset(&asterisk, 0, sizeof asterisk);
    memset(&bare, 0, sizeof bare);
    give(&test, ".Default", "OposTest", file);
    give(&off, ".Default", "OposOff", "");
    give(&gone, ".Default", "OposGone", "Z:\\none\\none.wav");
    give(&mine, app, "OposMine", file);
    give(&standard, ".Default", ".Default", file);
    give(&asterisk, ".Default", "SystemAsterisk", file);
    give(&bare, ".Default", "OposBare", "mmoposonly.wav");
    CreateDirectoryA("C:\\Windows", NULL);
    CreateDirectoryA(MEDIA, NULL);
    EXPECT(silent_file(MEDIA "\\mmoposonly.wav"), 1);

    plays("a system sound", "OposTest", SND_ALIAS | SND_NODEFAULT, TRUE, 1);
    plays("without SND_ALIAS", "OposTest", SND_NODEFAULT, TRUE, 1);
    plays("in capitals", "OPOSTEST", SND_ALIAS | SND_NODEFAULT, TRUE, 1);
    plays("as a file's name", "OposTest", SND_FILENAME | SND_NODEFAULT, FALSE, 0);
    plays("one that is switched off", "OposOff", SND_ALIAS, TRUE, 0);
    plays("one whose file is gone", "OposGone", SND_ALIAS | SND_NODEFAULT, FALSE, 0);
    plays("one that does not exist", "OposNone", SND_ALIAS | SND_NODEFAULT, FALSE, 0);
    plays("one named without its directory", "OposBare", SND_ALIAS | SND_NODEFAULT, TRUE, 1);
    plays("the same as a file", "mmoposonly.wav", SND_FILENAME | SND_NODEFAULT, FALSE, 0);
    plays("the program's own", "OposMine", SND_ALIAS | SND_APPLICATION | SND_NODEFAULT, TRUE, 1);
    plays("the program's own, not asked for", "OposMine", SND_ALIAS | SND_NODEFAULT, FALSE, 0);
    plays("the system's, asked for as its own", "OposTest", SND_ALIAS | SND_APPLICATION | SND_NODEFAULT, TRUE, 1);
    /* What is not found plays the default sound. */
    plays("the default for a name", "OposNone", SND_ALIAS, TRUE, 1);
    plays("the default for a file", "none.wav", SND_FILENAME, TRUE, 1);
    plays("SystemDefault", "SystemDefault", SND_ALIAS | SND_NODEFAULT, TRUE, 1);
    plays("by number", (LPCSTR)SND_ALIAS_SYSTEMASTERISK, SND_ALIAS_ID | SND_NODEFAULT, TRUE, 1);
    plays("the default by number", (LPCSTR)SND_ALIAS_SYSTEMDEFAULT, SND_ALIAS_ID | SND_NODEFAULT, TRUE, 1);
    plays("a number of no sound", (LPCSTR)(UINT_PTR)0x4142, SND_ALIAS_ID | SND_NODEFAULT, FALSE, 0);
    plays("asynchronous", "OposTest", SND_ALIAS | SND_NODEFAULT | SND_ASYNC, TRUE, 0);
    EXPECT(PlaySoundW(L"OposTest", NULL, SND_ALIAS | SND_NODEFAULT), TRUE);
    EXPECT(sndPlaySoundA("OposTest", SND_NODEFAULT), TRUE);

    put_back(&test);
    put_back(&off);
    put_back(&gone);
    put_back(&mine);
    put_back(&standard);
    put_back(&asterisk);
    put_back(&bare);
    DeleteFileA(MEDIA "\\mmoposonly.wav");
    DeleteFileA(file);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    strings();
    messages();
    devices();
    system_sounds();
    if (!failed)
        printf("ok\n");
    return failed;
}
