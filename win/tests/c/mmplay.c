/* PlaySound and sndPlaySound with silent sounds: how a file is found
   (".wav" added, the PATH), names that are too long, which formats play,
   WAV files that are cut short or built oddly, sounds in memory and in
   resources, flags that do not exist; and that there is one sound at a
   time: what stops an asynchronous one and what does not, SND_NOSTOP,
   loops, memory that is freed while its sound plays, and that a
   synchronous one is never stopped: the calls of other threads wait for
   it. It ends while a sound plays.

   Every call has SND_NODEFAULT, and no name is a system sound's: Windows
   would play those aloud (mmoposonly.c has them, for OpOS alone).

   The program starts itself once for each part, all at the same time: a
   sound takes its time, and there is one at a time in a process only. */
// libs: winmm user32
#include <windows.h>
#include <mmsystem.h>
#include <fcntl.h>
#include <io.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define RATE 8000

static BYTE wav[200000];
static DWORD size;

static const char *yes(int b)
{
    return b ? "yes" : "no";
}

static int play(const char *name, DWORD flags)
{
    return PlaySoundA(name, NULL, flags | SND_NODEFAULT);
}

static int play_from(const char *name, HMODULE module, DWORD flags)
{
    return PlaySoundA(name, module, flags | SND_NODEFAULT);
}

static void stop(void)
{
    PlaySoundA(NULL, NULL, 0);
}

/* ------------------------------------------------------- WAV files */

static void dword(DWORD at, DWORD v)
{
    memcpy(wav + at, &v, 4);
}

static void word(DWORD at, WORD v)
{
    memcpy(wav + at, &v, 2);
}

/* A WAV file of `ms` milliseconds of silence in `wav`. */
static void make(WORD tag, WORD channels, DWORD rate, WORD bits, DWORD ms)
{
    WORD frame = (WORD)(channels * bits / 8);
    DWORD bytes = rate / 100 * ms / 10 * frame;
    memcpy(wav, "RIFF....WAVEfmt ", 16);
    dword(4, 36 + bytes);
    dword(16, 16);
    word(20, tag);
    word(22, channels);
    dword(24, rate);
    dword(28, rate * frame);
    word(32, frame);
    word(34, bits);
    memcpy(wav + 36, "data", 4);
    dword(40, bytes);
    memset(wav + 44, bits == 8 ? 0x80 : 0, bytes);
    size = 44 + bytes;
}

static void silence(DWORD ms)
{
    make(WAVE_FORMAT_PCM, 1, RATE, 16, ms);
}

/* Moves what starts at `at` back by `bytes` and puts zeros there. */
static void insert(DWORD at, DWORD bytes)
{
    memmove(wav + at + bytes, wav + at, size - at);
    memset(wav + at, 0, bytes);
    size += bytes;
    dword(4, size - 8);
}

/* A chunk in front of the one at `at`, with or without a pad byte. */
static void list(DWORD at, DWORD bytes, DWORD pad)
{
    insert(at, 8 + bytes + pad);
    memcpy(wav + at, "LIST", 4);
    dword(at + 4, bytes);
}

/* The format made longer: `chunk` bytes, of which cbSize says `extra`. */
static void longer(DWORD chunk, WORD extra)
{
    insert(36, chunk - 16);
    dword(16, chunk);
    if (chunk >= 18)
        word(36, extra);
}

static void save(const char *name)
{
    DWORD done;
    HANDLE h = CreateFileA(name, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    if (h == INVALID_HANDLE_VALUE || !WriteFile(h, wav, size, &done, NULL) || done != size)
        printf("cannot write %s\n", name);
    CloseHandle(h);
}

/* ---------------------------------------------------------- names */

/* Plays by name; the error only of a sound that was not found. */
static void named(const char *name, DWORD flags)
{
    int r;
    DWORD e;
    SetLastError(0);
    r = play(name, flags);
    e = GetLastError();
    if (r)
        printf("  %-20s plays\n", name);
    else
        printf("  %-20s does not, error %lu\n", name, e);
}

static void names(void)
{
    static const char *const files[] = {"one.wav", "one", "ONE", "plain", "plain.", "other.xyz", "other", "twice.wav", "a.b", "a b.wav", ".\\one.wav", "./one", " one.wav", "\"one.wav\"", "none", "none.wav", "folder", "."};
    static char big[400];
    char full[MAX_PATH];
    int i, n;

    silence(10);
    save("one.wav");
    save("plain");
    save("other.xyz");
    save("twice.wav.wav");
    save("a.b.wav");
    save("a b.wav");
    CreateDirectoryA("folder", NULL);
    printf("files by name:\n");
    for (i = 0; i < (int)(sizeof files / sizeof *files); i++)
        named(files[i], SND_FILENAME);
    printf("without SND_FILENAME:\n");
    for (i = 0; i < 6; i++)
        named(files[i], 0);
    named("none", 0);
    printf("a full path: %s\n", yes(GetFullPathNameA("one", sizeof full, full, NULL) && play(full, SND_FILENAME)));
    printf("PlaySoundW %d", PlaySoundW(L"one.wav", NULL, SND_FILENAME | SND_NODEFAULT));
    printf(", sndPlaySoundA %d", sndPlaySoundA("one", SND_NODEFAULT));
    printf(", sndPlaySoundW %d\n", sndPlaySoundW(L"one", SND_NODEFAULT));
    printf("not there: PlaySoundW %d", PlaySoundW(L"none.wav", NULL, SND_FILENAME | SND_NODEFAULT));
    printf(", sndPlaySoundA %d", sndPlaySoundA("none", SND_NODEFAULT));
    printf(", sndPlaySoundW %d\n", sndPlaySoundW(L"none", SND_NODEFAULT));

    /* A name without an ending is tried as it is first. */
    memcpy(wav, "junk", 4);
    save("both.wav");
    printf("\"both\" is good, \"both.wav\" is not: ");
    silence(10);
    save("both");
    printf("%d\n", play("both", SND_FILENAME));
    save("both.wav");
    memcpy(wav, "junk", 4);
    save("both");
    printf("\"both.wav\" is good, \"both\" is not: %d\n", play("both", SND_FILENAME));

    /* The PATH; a directory in it may be relative, and so may the name. */
    silence(10);
    save("folder\\far.wav");
    SetEnvironmentVariableA("PATH", "none;folder");
    printf("on the PATH: %d", play("far.wav", SND_FILENAME));
    printf(" %d", play("far", 0));
    SetEnvironmentVariableA("PATH", "none;.");
    printf(" %d", play("folder\\far", SND_FILENAME));
    SetEnvironmentVariableA("PATH", NULL);
    printf("; without it: %d\n", play("far.wav", SND_FILENAME));

    for (n = 255; n <= 257; n++) {
        int r;
        DWORD e;
        memset(big, 'q', n);
        big[n] = 0;
        SetLastError(0);
        r = play(big, SND_FILENAME | SND_ASYNC);
        e = GetLastError();
        printf("a name of %d characters, asynchronous: %d, error %lu\n", n, r, e);
    }
    printf("an empty name: %d", play("", 0));
    printf(" %d\n", play("", SND_FILENAME));
}

/* --------------------------------------------- formats and contents */

/* As a file, as a file played asynchronously, and in memory. */
static void three(const char *what)
{
    int file, background, memory, loose;
    save("test.wav");
    file = play("test.wav", SND_FILENAME);
    background = play("test.wav", SND_FILENAME | SND_ASYNC);
    stop();
    memory = play((char *)wav, SND_MEMORY);
    loose = play((char *)wav, SND_MEMORY | SND_ASYNC);
    stop();
    printf("  %-30s file %d, asynchronous %d; memory %d, asynchronous %d\n", what, file, background, memory, loose);
}

static void formats(void)
{
    static const struct {
        const char *name;
        WORD tag, channels;
        DWORD rate;
        WORD bits;
    } v[] = {
        {"8 bits, mono", 1, 1, 8000, 8},
        {"16 bits, stereo", 1, 2, 44100, 16},
        {"24 bits, stereo", 1, 2, 48000, 24},
        {"32 bits, mono", 1, 1, 22050, 32},
        {"float", 3, 2, 48000, 32},
        {"double", 3, 1, 48000, 64},
        {"8001 Hz", 1, 1, 8001, 16},
        {"96 kHz", 1, 2, 96000, 16},
        {"12 bits", 1, 2, 44100, 12},
        {"3 channels, without a mask", 1, 3, 48000, 16},
        {"tag 0", 0, 1, 8000, 16},
        {"tag 0x7777", 0x7777, 1, 8000, 16},
    };
    int i;
    printf("formats:\n");
    for (i = 0; i < (int)(sizeof v / sizeof *v); i++) {
        make(v[i].tag, v[i].channels, v[i].rate, v[i].bits, 10);
        three(v[i].name);
    }
    silence(10);
    word(32, 3);
    three("frames of 3 bytes");
    silence(10);
    word(34, 0);
    three("no bits");
    silence(10);
    dword(28, 5);
    three("5 bytes a second");
    silence(10);
    dword(28, 0);
    three("0 bytes a second");
}

static void contents(void)
{
    printf("contents:\n");
    silence(10);
    three("whole");
    memcpy(wav, "RIFX", 4);
    three("RIFX");
    silence(10);
    memcpy(wav + 8, "AVI ", 4);
    three("AVI");
    silence(10);
    memcpy(wav + 12, "xxxx", 4);
    three("no format");
    silence(10);
    memcpy(wav + 36, "xxxx", 4);
    three("no data");
    silence(10);
    dword(40, 0);
    three("no samples");
    silence(10);
    dword(40, 3);
    three("one sample and a half");
    silence(10);
    dword(4, 0);
    three("RIFF size 0");
    silence(10);
    longer(17, 0);
    three("format of 17 bytes");
    silence(10);
    longer(18, 0);
    three("format of 18, cbSize 0");
    silence(10);
    longer(18, 2);
    three("format of 18, cbSize 2");
    silence(10);
    longer(20, 2);
    three("format of 20, cbSize 2");
    silence(10);
    longer(40, 0);
    three("format of 40, cbSize 0");
    silence(10);
    dword(16, 14);
    three("format of 14 bytes");
    silence(10);
    list(36, 12, 0);
    three("another chunk before the data");
    silence(10);
    list(12, 12, 0);
    three("another chunk first");
    silence(10);
    list(36, 11, 1);
    three("an odd one, padded");
    silence(10);
    list(36, 11, 0);
    three("an odd one, not padded");
    silence(10);
    list(36, 12, 0);
    dword(4, 36);
    three("one after the RIFF's end");

    /* What a file lacks (in memory nobody can tell). */
    printf("cut files:");
    silence(10);
    dword(40, size - 44 + 1);
    save("test.wav");
    printf(" data 1 too long %d", play("test.wav", SND_FILENAME));
    silence(10);
    dword(4, size);
    save("test.wav");
    printf(", RIFF as long as the file %d", play("test.wav", SND_FILENAME));
    dword(4, size + 1);
    save("test.wav");
    printf(", longer %d", play("test.wav", SND_FILENAME));
    size = 44;
    save("test.wav");
    printf(", only the head %d", play("test.wav", SND_FILENAME));
    size = 30;
    save("test.wav");
    printf(", half of it %d", play("test.wav", SND_FILENAME));
    size = 0;
    save("test.wav");
    printf(", empty %d\n", play("test.wav", SND_FILENAME));
}

static void resources(void)
{
    static const struct {
        const char *what, *name;
    } v[] = {{"by name", "Silence"}, {"in capitals", "SILENCE"}, {"by number", (const char *)101}, {"by \"#101\"", "#101"}, {"of type SOUND", "Older"}, {"no WAV file", "Broken"}, {"none of that name", "None"}, {"none of that number", (const char *)102}};
    HMODULE me = GetModuleHandleA(NULL);
    int i;
    printf("resources:\n");
    for (i = 0; i < (int)(sizeof v / sizeof *v); i++) {
        int given = play_from(v[i].name, me, SND_RESOURCE);
        int null = play_from(v[i].name, NULL, SND_RESOURCE);
        int background = play_from(v[i].name, me, SND_RESOURCE | SND_ASYNC);
        stop();
        printf("  %-20s %d, module NULL %d, asynchronous %d", v[i].what, given, null, background);
        printf(", sndPlaySound %d\n", sndPlaySoundA(v[i].name, SND_RESOURCE | SND_NODEFAULT));
    }
    printf("  PlaySoundW %d", PlaySoundW(L"Silence", me, SND_RESOURCE | SND_NODEFAULT));
    printf(", by number %d", PlaySoundW((const wchar_t *)101, me, SND_RESOURCE | SND_NODEFAULT));
    printf(", none %d\n", PlaySoundW(L"None", me, SND_RESOURCE | SND_NODEFAULT));
    printf("  NULL %d", PlaySoundA(NULL, me, SND_RESOURCE));
    printf(", a module without them %d\n", play_from("Silence", GetModuleHandleA("kernel32"), SND_RESOURCE));
}

static void flags(void)
{
    int i;
    silence(10);
    save("one.wav");
    printf("flags that are refused:");
    for (i = 0; i < 32; i++) {
        if (i != 2 && i != 16 && !play("one.wav", SND_FILENAME | SND_ASYNC | 1u << i))
            printf(" %d", i);
        stop();
    }
    printf("\nwith NULL:");
    for (i = 0; i < 32; i++)
        if (i != 18 && !PlaySoundA(NULL, NULL, 1u << i))
            printf(" %d", i);
    printf("\n");
}

/* --------------------------------------------------- one at a time */

/* Whether a sound plays; if not, a short one is started. */
static int busy(void)
{
    return !play("short.wav", SND_FILENAME | SND_NOSTOP | SND_ASYNC);
}

/* Runs `call` while a long sound plays. */
#define WHILE(call)                                                       \
    do {                                                                  \
        int r;                                                            \
        stop();                                                           \
        play("long.wav", SND_FILENAME | SND_ASYNC);                       \
        Sleep(200);                                                       \
        r = (call);                                                       \
        Sleep(50);                                                        \
        printf("  %-58s %d, then it plays: %s\n", #call, r, yes(busy())); \
    } while (0)

/* The files that `WHILE` needs. */
static void prepare(void)
{
    silence(3000);
    save("long.wav");
    silence(10);
    save("one.wav");
    save("short.wav");
    word(20, 0x7777);
    save("tag.wav");
    memcpy(wav, "junk", 4);
    save("junk.wav");
}

static void others(void)
{
    prepare();
    printf("while a sound plays, another:\n");
    WHILE(1);
    WHILE(play("one.wav", SND_FILENAME));
    WHILE(play("one.wav", SND_FILENAME | SND_NOSTOP));
    WHILE(play("one.wav", SND_FILENAME | SND_NOSTOP | SND_ASYNC));
    WHILE(play("none.wav", SND_FILENAME));
    WHILE(play("none.wav", SND_FILENAME | SND_ASYNC));
}

static void broken(void)
{
    prepare();
    printf("one that is broken:\n");
    WHILE(play("junk.wav", SND_FILENAME));
    WHILE(play("junk.wav", SND_FILENAME | SND_ASYNC));
    WHILE(play("tag.wav", SND_FILENAME));
    WHILE(play("tag.wav", SND_FILENAME | SND_ASYNC));
    WHILE(play("no WAV file", SND_MEMORY));
    WHILE(play("no WAV file", SND_MEMORY | SND_ASYNC));
}

static void misplaced(void)
{
    prepare();
    printf("one that is in memory, or nowhere:\n");
    WHILE(play("None", SND_RESOURCE));
    WHILE(play("", 0));
    WHILE(play("", SND_NOSTOP));
    WHILE(play("one.wav", SND_FILENAME | 0x20));
}

static void stopping(void)
{
    prepare();
    printf("a call that stops:\n");
    WHILE(PlaySoundA(NULL, NULL, 0));
    WHILE(PlaySoundA(NULL, NULL, SND_ASYNC));
    WHILE(PlaySoundA(NULL, NULL, SND_PURGE));
    WHILE(PlaySoundA(NULL, NULL, SND_NOSTOP));
    WHILE(sndPlaySoundA(NULL, 0));
    WHILE(DeleteFileA("long.wav"));
}

static void freed(void)
{
    BYTE *own;
    int r;
    prepare();
    silence(3000);
    own = VirtualAlloc(NULL, size, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
    memcpy(own, wav, size);
    r = play((char *)own, SND_MEMORY | SND_ASYNC | SND_LOOP);
    VirtualFree(own, 0, MEM_RELEASE);
    Sleep(300);
    printf("memory that is freed at once: %d, it plays: %s\n", r, yes(busy()));
    stop();
    /* A chunk after the samples, which the RIFF's size counts. */
    dword(4, size + 100);
    own = VirtualAlloc(NULL, size, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
    memcpy(own, wav, size);
    r = play((char *)own, SND_MEMORY | SND_ASYNC);
    VirtualFree(own, 0, MEM_RELEASE);
    Sleep(300);
    printf("one that says it goes on after its samples: %d, it plays: %s\n", r, yes(busy()));
    stop();
}

static DWORD since(DWORD start)
{
    return GetTickCount() - start;
}

static void times(void)
{
    DWORD t, took;
    int r;
    silence(300);
    save("third.wav");
    t = GetTickCount();
    r = play("third.wav", SND_FILENAME);
    took = since(t);
    printf("a third of a second: %d, as long as that: %s\n", r, yes(took >= 250 && took < 3000));
    t = GetTickCount();
    r = play("third.wav", SND_FILENAME | SND_LOOP);
    took = since(t);
    printf("SND_LOOP without SND_ASYNC: %d, once: %s\n", r, yes(took >= 250 && took < 3000));
    r = play("third.wav", SND_FILENAME | SND_ASYNC);
    Sleep(1500);
    printf("asynchronous: %d, plays after its end: %s\n", r, yes(busy()));
    stop();
    r = play("third.wav", SND_FILENAME | SND_ASYNC | SND_LOOP);
    Sleep(1000);
    printf("looped: %d, plays after its end: %s\n", r, yes(busy()));
    stop();
    printf("stopped, it plays: %s\n", yes(busy()));
    stop();
}

/* A synchronous sound of 800 ms; how long it took. */
static DWORD WINAPI player(LPVOID took)
{
    DWORD t = GetTickCount();
    int r = PlaySoundA("sync.wav", NULL, SND_FILENAME | SND_NODEFAULT);
    *(DWORD *)took = since(t);
    return r;
}

static void threads(void)
{
    int i;
    silence(10);
    save("one.wav");
    silence(800);
    save("sync.wav");
    printf("while another thread plays a synchronous sound:\n");
    for (i = 0; i < 4; i++) {
        static const char *const what[] = {"PlaySound(NULL)", "a synchronous sound", "an asynchronous one", "one with SND_NOSTOP"};
        DWORD theirs = 0, mine, r = 9, t;
        int answer, waited;
        HANDLE h = CreateThread(NULL, 0, player, &theirs, 0, NULL);
        Sleep(200);
        t = GetTickCount();
        answer = i == 0 ? PlaySoundA(NULL, NULL, 0) : play("one.wav", SND_FILENAME | (i == 2 ? SND_ASYNC : i == 3 ? SND_NOSTOP : 0));
        mine = since(t);
        waited = WaitForSingleObject(h, 0) == WAIT_OBJECT_0 || mine >= 400;
        WaitForSingleObject(h, 10000);
        GetExitCodeThread(h, &r);
        CloseHandle(h);
        printf("  %-20s %d, waits for its end: %s; the other: %lu, whole: %s\n", what[i], answer, yes(waited), r, yes(theirs >= 700));
        stop();
    }
}

static void (*const parts[])(void) = {names, formats, contents, resources, flags, others, broken, misplaced, stopping, freed, times, threads};
#define PARTS ((int)(sizeof parts / sizeof *parts))

/* Part `n`, in a directory of its own. */
static int child(int n)
{
    static const char *const files[] = {"one.wav", "plain", "other.xyz", "twice.wav.wav", "a.b.wav", "a b.wav", "both", "both.wav", "folder\\far.wav", "test.wav", "junk.wav", "tag.wav", "short.wav", "long.wav", "third.wav", "sync.wav"};
    char dir[MAX_PATH + 40], temp[MAX_PATH];
    int i;
    GetTempPathA(sizeof temp, temp);
    CreateDirectoryA(temp, NULL); /* OpOS names one that nothing makes yet */
    sprintf(dir, "%smmplay%lu", temp, GetCurrentProcessId());
    if (!CreateDirectoryA(dir, NULL) || !SetCurrentDirectoryA(dir)) {
        printf("no directory to work in\n");
        return 1;
    }
    parts[n]();
    stop();
    for (i = 0; i < (int)(sizeof files / sizeof *files); i++)
        DeleteFileA(files[i]);
    RemoveDirectoryA("folder");
    SetCurrentDirectoryA(temp);
    if (!RemoveDirectoryA(dir))
        printf("files are left behind\n");
    /* It ends while this plays. */
    silence(3000);
    if (!play((char *)wav, SND_MEMORY | SND_ASYNC | SND_LOOP))
        printf("no sound at the end\n");
    return 0;
}

int main(int argc, char **argv)
{
    HANDLE out[PARTS], process[PARTS];
    char me[MAX_PATH], line[MAX_PATH + 20], text[4096];
    int i;
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc > 1)
        return child(atoi(argv[1]));
    _setmode(_fileno(stdout), _O_BINARY); /* the parts' lines have their ends */
    silence(10);
    if (!play((char *)wav, SND_MEMORY))
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: no sound output here\n");
    GetModuleFileNameA(NULL, me, sizeof me);
    for (i = 0; i < PARTS; i++) {
        SECURITY_ATTRIBUTES inherit = {sizeof inherit, NULL, TRUE};
        PROCESS_INFORMATION started;
        STARTUPINFOA how;
        HANDLE in;
        CreatePipe(&out[i], &in, &inherit, 1 << 16);
        SetHandleInformation(out[i], HANDLE_FLAG_INHERIT, 0);
        memset(&how, 0, sizeof how);
        how.cb = sizeof how;
        how.dwFlags = STARTF_USESTDHANDLES;
        how.hStdOutput = in;
        how.hStdError = in;
        sprintf(line, "\"%s\" %d", me, i);
        if (!CreateProcessA(me, line, NULL, NULL, TRUE, 0, NULL, NULL, &how, &started)) {
            printf("cannot start part %d\n", i);
            return 1;
        }
        process[i] = started.hProcess;
        CloseHandle(started.hThread);
        CloseHandle(in);
    }
    for (i = 0; i < PARTS; i++) {
        DWORD got, code = 99;
        while (ReadFile(out[i], text, sizeof text, &got, NULL) && got)
            fwrite(text, 1, got, stdout);
        WaitForSingleObject(process[i], INFINITE);
        GetExitCodeProcess(process[i], &code);
        if (code)
            printf("part %d ended with %lu\n", i, code);
    }
    return 0;
}
