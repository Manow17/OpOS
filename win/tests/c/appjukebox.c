/* Drives jukebox (audio/tests/apps/jukebox.c), the console player on
   waveOut, with WAV files of silence this program writes: 8 and 16 bits,
   mono and stereo at five rates, one with a LIST chunk before its samples,
   one of an odd length, one sample, none at all, one that was cut off;
   files that cannot be played (none there, no WAV file, no format, a
   format cut short, compressed, 24 bits, no samples); lists of files with
   and without a bad one; files repeated and cut with -l. What the player
   says must be the same as on Windows, above all how many samples the
   device played, and so must its exit codes. */
// app: jukebox
// libs: user32
#define _CRT_SECURE_NO_WARNINGS
#include "helpers/appdrive.h"

/* What is odd about a file. */
#define WITH_LIST 1
#define LACKS_FORMAT 2
#define LACKS_DATA 4

typedef struct {
    const char *name;
    WORD tag, channels, bits;
    DWORD rate, samples;
    int odd;
    DWORD cut; /* bytes missing at its end */
} File;

static const File good[] = {
    {"juke-mono8.wav", 1, 1, 8, 11025, 3307, 0, 0},
    {"juke-stereo8.wav", 1, 2, 8, 22050, 6615, 0, 0},
    {"juke-mono16.wav", 1, 1, 16, 8000, 2400, 0, 0},
    {"juke-cd.wav", 1, 2, 16, 44100, 26460, 0, 0},
    {"juke-list.wav", 1, 2, 16, 48000, 14400, WITH_LIST, 0},
    {"juke-odd.wav", 1, 2, 16, 44100, 12347, 0, 0},
    {"juke-one.wav", 1, 1, 16, 48000, 1, 0, 0},
    {"juke-empty.wav", 1, 2, 16, 44100, 0, 0, 0},
    {"juke-cut.wav", 1, 2, 16, 44100, 20000, 0, 40002}, /* 9,999 and a half are left */
};

static const File bad[] = {
    {"juke-noformat.wav", 1, 2, 16, 44100, 1000, LACKS_FORMAT, 0},
    {"juke-halfformat.wav", 1, 2, 16, 44100, 0, LACKS_DATA, 6},
    {"juke-adpcm.wav", 2, 2, 4, 44100, 1000, 0, 0},
    {"juke-mono24.wav", 1, 1, 24, 48000, 1000, 0, 0},
    {"juke-nodata.wav", 1, 2, 16, 44100, 0, WITH_LIST | LACKS_DATA, 0},
    {"juke-none.wav", 1, 2, 16, 44100, 0, LACKS_FORMAT | LACKS_DATA, 12},
};

#define COUNT(a) ((int)(sizeof(a) / sizeof *(a)))

static char dir[MAX_PATH], suffix[32];

static char *put(char *to, const void *from, size_t n)
{
    memcpy(to, from, n);
    return to + n;
}

/* A chunk's id and size. */
static char *put_head(char *to, const char *id, DWORD size)
{
    return put(put(to, id, 4), &size, 4);
}

static void write_file(const File *f)
{
    static const char list[] = "INFOINAM\7\0\0\0silence"; /* 19 bytes, a pad byte after them */
    WORD block = (WORD)(f->channels * f->bits / 8);
    DWORD rate = f->rate * block, bytes = f->samples * block, put_bytes = 0;
    char path[MAX_PATH + 32], *image = malloc(100 + bytes), *p = image;
    HANDLE h;
    if (f->tag != 1) {
        block = 1024;
        rate = f->rate;
    }
    p = put(put_head(p, "RIFF", 0), "WAVE", 4);
    if (!(f->odd & LACKS_FORMAT)) {
        p = put_head(p, "fmt ", 16);
        p = put(put(p, &f->tag, 2), &f->channels, 2);
        p = put(put(p, &f->rate, 4), &rate, 4);
        p = put(put(p, &block, 2), &f->bits, 2);
    }
    if (f->odd & WITH_LIST)
        p = put(put_head(p, "LIST", sizeof list - 1), list, sizeof list);
    if (!(f->odd & LACKS_DATA)) {
        p = put_head(p, "data", bytes);
        memset(p, f->bits == 8 ? 128 : 0, bytes + 1);
        p += bytes + (bytes & 1);
    }
    put_head(image, "RIFF", (DWORD)(p - image) - 8);

    sprintf(path, "%s%s", dir, f->name);
    h = CreateFileA(path, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    if (h == INVALID_HANDLE_VALUE || !WriteFile(h, image, (DWORD)(p - image) - f->cut, &put_bytes, NULL)) {
        printf("FAILED: cannot write %s\n", f->name);
        exit(1);
    }
    CloseHandle(h);
    free(image);
}

static void delete_file(const File *f)
{
    char path[MAX_PATH + 32];
    sprintf(path, "%s%s", dir, f->name);
    DeleteFileA(path);
}

/* The device may go away on Windows, or there may be none. */
static int watch(char *line)
{
    if (strstr(line, "sound output"))
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: %s\n", line);
    return 1;
}

/* Runs the player with these arguments and prints all it says. */
static void run(const char *args)
{
    App a;
    printf("-- jukebox %s\n", args);
    ad_run(&a, "jukebox", args);
    a.filter = watch;
    ad_finish(&a);
    fflush(stdout);
}

int main(void)
{
    char all[1024] = "";
    int i;
    ad_where(dir, suffix);
    for (i = 0; i < COUNT(good); i++) {
        write_file(&good[i]);
        run(good[i].name);
        strcat(strcat(all, i ? " " : ""), good[i].name);
    }
    for (i = 0; i < COUNT(bad); i++) {
        write_file(&bad[i]);
        run(bad[i].name);
    }
    run("juke-missing.wav");

    run(all);
    run("juke-mono8.wav juke-missing.wav juke-list.wav juke-adpcm.wav juke-mono16.wav");

    /* Repeated: some 3.6 times, three and a third, many thousand times;
       cut; nothing to repeat. */
    run("-l 1 juke-odd.wav juke-mono16.wav juke-one.wav");
    run("-l 1 juke-mono8.wav juke-stereo8.wav juke-empty.wav juke-cut.wav");

    run("");
    run("-l 1");
    run("-l 0 juke-cd.wav");
    run("-l 3601 juke-cd.wav");

    for (i = 0; i < COUNT(good); i++)
        delete_file(&good[i]);
    for (i = 0; i < COUNT(bad); i++)
        delete_file(&bad[i]);
    return 0;
}
