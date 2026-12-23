/* Drives Meteors (audio/tests/apps/meteors.cpp), the arcade game on
   XAudio2 and XInput, from outside (helpers/appdrive.h) with its menu
   commands (WM_COMMAND) and posted keys. The game is paused all the time
   and steps on command, so every game goes the same way: a new game, the
   ship moved, a meteor hit, three ships lost, a second game that must look
   like the first, back to the title screen and out. What it says must be
   the same as on Windows, the sounds it starts included, and so must every
   pixel of the pictures it saves, printed as hashes of bands of rows.

   The sound files are silence that this program writes before it starts the
   game. Whether the PC has a controller is left out; one that nobody
   touches changes nothing else. */
// app: meteors
// libs: user32
#define _CRT_SECURE_NO_WARNINGS
#include "helpers/appdrive.h"
#include "../../../audio/tests/apps/meteors.h"

static const char *const SOUNDS[] = {"music.wav", "start.wav", "laser.wav", "boom.wav", "hit.wav"};
#define SOUND_COUNT ((int)(sizeof SOUNDS / sizeof *SOUNDS))

static App game;
static HWND window;
static int step; /* the game's, as it says */
static int hits, lost, over;

static int filter(char *l)
{
    hits += strstr(l, "meteor hit") != NULL;
    lost += strstr(l, "life lost") != NULL;
    over += strstr(l, "game over") != NULL;
    if (strstr(l, "no sound:"))
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: %s\n", l);
    return !strstr(l, "controller") && !strstr(l, "keyboard") && !strstr(l, ": step ");
}

static void path_of(char *path, const char *name)
{
    char suffix[32];
    ad_where(path, suffix);
    strcat(path, name);
}

/* A 48 kHz 16-bit mono WAV file of silence. */
static void write_silence(const char *name, DWORD bytes)
{
    static const WORD format[8] = {1, 1, 48000, 0, 96000 & 0xffff, 96000 >> 16, 2, 16};
    char path[MAX_PATH + 32];
    BYTE *wav = calloc(1, 44 + bytes);
    DWORD all = 36 + bytes, chunk = 16, done = 0;
    HANDLE f;
    memcpy(wav, "RIFF", 4);
    memcpy(wav + 4, &all, 4);
    memcpy(wav + 8, "WAVEfmt ", 8);
    memcpy(wav + 16, &chunk, 4);
    memcpy(wav + 20, format, 16);
    memcpy(wav + 36, "data", 4);
    memcpy(wav + 40, &bytes, 4);
    path_of(path, name);
    f = CreateFileA(path, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    if (f == INVALID_HANDLE_VALUE || !WriteFile(f, wav, 44 + bytes, &done, NULL) || done != 44 + bytes) {
        printf("FAILED: cannot write %s\n", name);
        exit(1);
    }
    CloseHandle(f);
    free(wav);
}

static void menu(int id)
{
    PostMessageA(window, WM_COMMAND, MAKEWPARAM(id, 0), 0);
}

static void key_down(int vk)
{
    PostMessageA(window, WM_KEYDOWN, vk, 1);
}

static void key_up(int vk)
{
    PostMessageA(window, WM_KEYUP, vk, 0xC0000001);
}

/* Steps the game `count` times and waits until it has. */
static void steps(int count)
{
    char line[32];
    int i;
    for (i = 0; i < count; i++)
        menu(IDM_STEP);
    step += count;
    sprintf(line, ": step %d", step);
    ad_expect(&game, line);
}

/* Steps the game, ten steps at a time, until `*what` is `times`. */
static void steps_until(const int *what, int times)
{
    while (*what < times) {
        if (step > 5000)
            ad_fail(&game, "the game does not come to that");
        steps(10);
    }
    printf("at step %d\n", step);
}

/* Saves the picture and prints its size and the hashes of its pixels, 16
   rows at a time, top first. */
static void picture(void)
{
    char name[32], path[MAX_PATH + 32];
    BITMAPFILEHEADER fh;
    BITMAPINFOHEADER ih;
    unsigned char *px;
    DWORD got = 0;
    HANDLE f;
    int y, r, stride;
    menu(IDM_SAVE);
    ad_expect(&game, "saved");
    sprintf(name, "meteors-%04d.bmp", step);
    path_of(path, name);
    f = CreateFileA(path, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    if (f == INVALID_HANDLE_VALUE)
        ad_fail(&game, "the saved picture cannot be opened");
    ReadFile(f, &fh, sizeof fh, &got, NULL);
    ReadFile(f, &ih, sizeof ih, &got, NULL);
    printf("%s: %ldx%ld, %d bits, %lu bytes\n", name, ih.biWidth, ih.biHeight, ih.biBitCount, fh.bfSize);
    stride = ih.biWidth * 4;
    px = malloc((size_t)stride * ih.biHeight);
    SetFilePointer(f, fh.bfOffBits, NULL, FILE_BEGIN);
    ReadFile(f, px, stride * ih.biHeight, &got, NULL);
    CloseHandle(f);
    for (y = 0; y < ih.biHeight; y += 16) {
        unsigned hash = 2166136261u;
        /* Rows are stored bottom up. */
        for (r = y; r < y + 16 && r < ih.biHeight; r++)
            hash = ad_hash(px + (size_t)(ih.biHeight - 1 - r) * stride, stride, hash);
        printf("  rows %3d-%3d %08x\n", y, r - 1, hash);
    }
    free(px);
}

int main(void)
{
    char path[MAX_PATH + 32];
    int i;
    for (i = 0; i < SOUND_COUNT; i++)
        write_silence(SOUNDS[i], i == 0 ? 96000 : 4800);
    ad_start(&game, "meteors");
    game.filter = filter;
    ad_expect(&game, "ready");
    window = ad_window(&game, "MeteorsWindow", NULL, NULL);

    printf("-- paused, a new game\n");
    menu(IDM_PAUSE);
    ad_expect(&game, "paused");
    menu(IDM_NEW);
    steps(5);
    picture();

    printf("-- to the right, and half the way back\n");
    key_down(VK_RIGHT);
    steps(12);
    key_up(VK_RIGHT);
    key_down(VK_LEFT);
    steps(6);
    key_up(VK_LEFT);
    picture();

    printf("-- firing until a meteor is hit\n");
    key_down(VK_SPACE);
    steps_until(&hits, 1);
    picture();
    printf("-- and two more\n");
    steps_until(&hits, 3);
    key_up(VK_SPACE);
    picture();

    printf("-- standing still until the ships are lost\n");
    steps_until(&lost, 1);
    picture();
    steps_until(&over, 1);
    picture();

    printf("-- Enter: the same game from its start\n");
    steps(61);
    key_down(VK_RETURN);
    key_up(VK_RETURN);
    menu(IDM_STEP);
    ad_expect(&game, ": step 0");
    step = 0;
    steps(5);
    picture();

    printf("-- the music off and on, Esc to the title screen, Esc again\n");
    menu(IDM_MUSIC);
    menu(IDM_MUSIC);
    key_down(VK_ESCAPE);
    ad_expect(&game, "game left");
    key_down(VK_ESCAPE);
    ad_finish(&game);
    for (i = 0; i < SOUND_COUNT; i++) {
        path_of(path, SOUNDS[i]);
        DeleteFileA(path);
    }
    return 0;
}
