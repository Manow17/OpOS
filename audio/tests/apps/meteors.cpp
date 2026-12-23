/* Meteors: an arcade game, written the way a small Win32 game is written
   (one of the ordinary programs that play).

   A ship at the bottom moves left and right and fires; meteors fall, one in
   three straight at where the ship is. A big one breaks in two. Three
   ships, and each level has more meteors, faster ones.

   The game goes in steps of a sixtieth of a second. A timer (WM_TIMER)
   takes as many as are due by the performance counter, and the picture is
   then drawn whole into a back buffer (a 32-bit DIB section) and copied to
   the window in WM_PAINT. A step uses integers only, and each new game
   starts its random numbers from the same seed: the same controls at the
   same steps give the same game and the same pixels. The letters are the
   game's own, of small squares.

   Controls: the first controller XInput finds (left stick or d-pad, A fires
   and starts, Start pauses), and the keyboard (Left, Right, Space, Enter;
   P pauses, Esc leaves the game, then the program). While there is no
   controller it looks for one once a second, as an empty slot is slow to
   ask. A controller that goes away pauses the game. It counts only while
   the game's window is in front.

   Sound is XAudio2's: music.wav goes round for ever on a voice of its own,
   and start.wav, laser.wav, boom.wav and hit.wav are played by eight voices
   in turn. All are 48 kHz 16-bit mono files beside the program. Without
   one of them, or without a sound device, the game plays on.

   The Game menu also steps a paused game by one step and saves the picture
   as a BMP file next to the program. What happens is said on the standard
   output ("meteors: ..."), when there is one. */
// libs: user32 gdi32 ole32
// libs-msvc: xaudio2 xinput
// libs-mingw: xaudio2_9 xinput1_4
// subsystem: windows
#define _CRT_SECURE_NO_WARNINGS
#include <windows.h>
#include <xaudio2.h>
#include <xinput.h>
#include <stdarg.h>
#include <stdio.h>
#include <string.h>
#include "meteors.h"

#define CLASS_NAME L"MeteorsWindow"
#define TIMER_ID 1
#define TIMER_MS 15
#define WM_SOUND_LOST (WM_APP + 1)

#define STEPS_A_SECOND 60
#define MOST_STEPS 6 /* at once, after a pause of the whole PC */
#define SIZE 480     /* of the square field, the whole window */
#define SHIP_Y 440

#define COUNT(a) ((int)(sizeof(a) / sizeof *(a)))

static HWND win;

static void say(const char *fmt, ...)
{
    char line[300] = "meteors: ";
    DWORD done;
    int n;
    va_list a;
    HANDLE out = GetStdHandle(STD_OUTPUT_HANDLE);
    if (out == NULL || out == INVALID_HANDLE_VALUE)
        return;
    va_start(a, fmt);
    n = vsnprintf(line + 9, sizeof line - 12, fmt, a);
    va_end(a);
    if (n < 0 || n > (int)sizeof line - 13)
        n = (int)sizeof line - 13;
    n += 9;
    line[n++] = '\r';
    line[n++] = '\n';
    WriteFile(out, line, n, &done, NULL);
}

/* The path of file `name` in the program's folder. */
static void beside(WCHAR *path, const char *name)
{
    DWORD n = GetModuleFileNameW(NULL, path, MAX_PATH - 32);
    while (n > 0 && path[n - 1] != L'\\')
        n--;
    MultiByteToWideChar(CP_ACP, 0, name, -1, path + n, 32);
}

/* ---- sound ------------------------------------------------------------- */

enum { MUSIC, START, LASER, BOOM, HIT, SOUNDS };

static struct {
    const char *name;
    BYTE *file; /* the whole file, and its samples */
    const BYTE *samples;
    UINT32 bytes;
} sounds[SOUNDS] = {{"music"}, {"start"}, {"laser"}, {"boom"}, {"hit"}};

static const WAVEFORMATEX FORMAT = {WAVE_FORMAT_PCM, 1, 48000, 96000, 2, 16, 0};

static IXAudio2 *engine;
static IXAudio2MasteringVoice *master;
static IXAudio2SourceVoice *music, *effects[8];
static int next_effect;
static bool music_on = true;

/* The device went away: XAudio2 says so on a thread of its own. */
static struct : IXAudio2EngineCallback {
    void STDMETHODCALLTYPE OnProcessingPassStart() {}
    void STDMETHODCALLTYPE OnProcessingPassEnd() {}
    void STDMETHODCALLTYPE OnCriticalError(HRESULT error) { PostMessageW(win, WM_SOUND_LOST, 0, error); }
} errors;

/* Reads sound `id` and finds its samples. */
static void load(int id)
{
    WCHAR path[MAX_PATH];
    char name[32];
    BYTE *p, *end;
    DWORD size, got = 0;
    bool right = false;
    HANDLE f;
    sprintf(name, "%s.wav", sounds[id].name);
    beside(path, name);
    f = CreateFileW(path, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    if (f == INVALID_HANDLE_VALUE) {
        say("cannot open %s: error %lu", name, GetLastError());
        return;
    }
    size = GetFileSize(f, NULL);
    p = size < 64 << 20 ? (BYTE *)HeapAlloc(GetProcessHeap(), 0, size + 1) : NULL;
    if (p != NULL && !ReadFile(f, p, size, &got, NULL))
        got = 0;
    CloseHandle(f);
    sounds[id].file = p;
    end = p + got;
    if (got >= 12 && memcmp(p, "RIFF", 4) == 0 && memcmp(p + 8, "WAVE", 4) == 0) {
        /* Chunks: a name, a size, and so many bytes, an even number. */
        for (p += 12; end - p >= 8;) {
            DWORD n;
            memcpy(&n, p + 4, 4);
            if (memcmp(p, "fmt ", 4) == 0 && n >= 16 && end - p >= 24)
                right = memcmp(p + 8, &FORMAT, 16) == 0;
            p += 8;
            if (n > (DWORD)(end - p))
                n = (DWORD)(end - p);
            if (memcmp(p - 8, "data", 4) == 0 && right) {
                sounds[id].samples = p;
                sounds[id].bytes = n & ~1u;
                break;
            }
            p += n;
            if (n % 2 && p < end)
                p++;
        }
    }
    if (sounds[id].bytes == 0)
        say("%s is not a 48 kHz 16-bit mono WAV file", name);
}

static HRESULT submit(IXAudio2SourceVoice *voice, int id, UINT32 loops)
{
    XAUDIO2_BUFFER b;
    memset(&b, 0, sizeof b);
    b.Flags = XAUDIO2_END_OF_STREAM;
    b.AudioBytes = sounds[id].bytes;
    b.pAudioData = sounds[id].samples;
    b.LoopCount = loops;
    return voice->SubmitSourceBuffer(&b);
}

/* A voice whose one channel goes to both speakers as it is. */
static HRESULT make_voice(IXAudio2SourceVoice **voice)
{
    static const float both[2] = {1.0f, 1.0f};
    HRESULT h = engine->CreateSourceVoice(voice, &FORMAT);
    return FAILED(h) ? h : (*voice)->SetOutputMatrix(master, 1, 2, both);
}

static void close_sound(void)
{
    if (music != NULL)
        music->DestroyVoice();
    for (int i = 0; i < COUNT(effects); i++) {
        if (effects[i] != NULL)
            effects[i]->DestroyVoice();
        effects[i] = NULL;
    }
    if (master != NULL)
        master->DestroyVoice();
    if (engine != NULL)
        engine->Release();
    music = NULL;
    master = NULL;
    engine = NULL;
}

static void open_sound(void)
{
    HRESULT h = XAudio2Create(&engine, 0, XAUDIO2_DEFAULT_PROCESSOR);
    if (SUCCEEDED(h))
        h = engine->RegisterForCallbacks(&errors);
    if (SUCCEEDED(h))
        h = engine->CreateMasteringVoice(&master, 2, 48000);
    if (SUCCEEDED(h))
        h = make_voice(&music);
    for (int i = 0; i < COUNT(effects) && SUCCEEDED(h); i++)
        h = make_voice(&effects[i]);
    if (FAILED(h)) {
        say("no sound: %08lx", (unsigned long)h);
        close_sound();
        return;
    }
    for (int id = 0; id < SOUNDS; id++)
        load(id);
    if (sounds[MUSIC].bytes != 0 && SUCCEEDED(submit(music, MUSIC, XAUDIO2_LOOP_INFINITE)) && SUCCEEDED(music->Start()))
        say("music");
}

/* Plays an effect on the next voice that has nothing to play. If all have,
   the one that began first stops for it. */
static void play(int id)
{
    IXAudio2SourceVoice *voice;
    XAUDIO2_VOICE_STATE state;
    int i;
    if (engine == NULL || sounds[id].bytes == 0)
        return;
    for (i = 0; i < COUNT(effects); i++) {
        effects[(next_effect + i) % COUNT(effects)]->GetState(&state);
        if (state.BuffersQueued == 0)
            break;
    }
    voice = effects[(next_effect + i) % COUNT(effects)];
    if (i == COUNT(effects)) {
        voice->Stop();
        voice->FlushSourceBuffers();
    }
    next_effect = (next_effect + i + 1) % COUNT(effects);
    if (SUCCEEDED(submit(voice, id, 0)) && SUCCEEDED(voice->Start()))
        say("sound %s", sounds[id].name);
}

/* ---- controls ---------------------------------------------------------- */

enum { LEFT, RIGHT, FIRE, GO, KEYS };

/* The keys that are down, and those that went down since the last step. */
static bool held[KEYS], tapped[KEYS];

static int user = -1; /* the controller, 0 to 3 */
static bool looked;   /* for one, at `looked_at` */
static DWORD looked_at;
static XINPUT_GAMEPAD pad;
static WORD pressed;  /* its buttons that went down since the last step */
static bool pad_used; /* the last to be used, not the keyboard */
static DWORD rumble_end;
static bool rumbling;

struct Input {
    int move; /* pixels, to the right */
    bool fire, start;
};

static int key_of(WPARAM vk)
{
    switch (vk) {
    case VK_LEFT: return LEFT;
    case VK_RIGHT: return RIGHT;
    case VK_SPACE: return FIRE;
    case VK_RETURN: return GO;
    }
    return -1;
}

static void forget_keys(void)
{
    memset(held, 0, sizeof held);
    memset(tapped, 0, sizeof tapped);
}

static void rumble(WORD low, WORD high, DWORD ms)
{
    XINPUT_VIBRATION v = {low, high};
    if (user < 0 || !(pad_used || rumbling))
        return;
    XInputSetState(user, &v);
    rumbling = ms != 0;
    rumble_end = GetTickCount() + ms;
}

/* Reads the controller. False if the one that was used has gone. */
static bool read_pad(void)
{
    XINPUT_STATE s;
    WORD before = pad.wButtons;
    if (user < 0) {
        if (looked && GetTickCount() - looked_at < 1000)
            return true;
        while (++user < XUSER_MAX_COUNT && XInputGetState(user, &s) != ERROR_SUCCESS) {
        }
        if (user == XUSER_MAX_COUNT) {
            user = -1;
            if (!looked)
                say("keyboard");
            looked = true;
            looked_at = GetTickCount();
            return true;
        }
        say("controller %d", user + 1);
        before = s.Gamepad.wButtons; /* not pressed for the game */
    } else if (XInputGetState(user, &s) != ERROR_SUCCESS) {
        bool used = pad_used;
        say("controller %d is gone", user + 1);
        say("keyboard");
        memset(&pad, 0, sizeof pad);
        user = -1;
        pressed = 0;
        looked = true;
        looked_at = GetTickCount();
        pad_used = rumbling = false;
        return !used;
    }
    if (rumbling && (LONG)(GetTickCount() - rumble_end) >= 0)
        rumble(0, 0, 0);
    if (GetForegroundWindow() != win)
        memset(&s, 0, sizeof s);
    pad = s.Gamepad;
    pressed |= pad.wButtons & ~before;
    if (pad.wButtons != 0)
        pad_used = true;
    return true;
}

/* The controls for one step. */
static Input read_input(void)
{
    const int most = 6, zone = XINPUT_GAMEPAD_LEFT_THUMB_DEADZONE;
    Input in = {0, false, false};
    WORD buttons = pad.wButtons | pressed;
    int x = pad.sThumbLX;
    if (x > zone || x < -zone) {
        in.move = (x > 0 ? x - zone : x + zone) * most / (32767 - zone);
        pad_used = true;
    }
    if (buttons & XINPUT_GAMEPAD_DPAD_LEFT || held[LEFT] || tapped[LEFT])
        in.move = -most;
    if (buttons & XINPUT_GAMEPAD_DPAD_RIGHT || held[RIGHT] || tapped[RIGHT])
        in.move = in.move == -most ? 0 : most;
    in.fire = buttons & XINPUT_GAMEPAD_A || held[FIRE] || tapped[FIRE];
    in.start = pressed & (XINPUT_GAMEPAD_A | XINPUT_GAMEPAD_START) || tapped[GO];
    pressed = 0;
    memset(tapped, 0, sizeof tapped);
    return in;
}

/* ---- the game ---------------------------------------------------------- */

/* Positions and speeds are in sixteenths of a pixel. */
#define PART 16

struct Meteor {
    bool live;
    int x, y, dx, dy, radius, angle, spin, shape;
};
struct Shot {
    bool live;
    int x, y; /* pixels */
};
struct Burst {
    int left; /* steps */
    int x, y;
    COLORREF color;
};

enum State { TITLE, PLAYING, OVER };

static const int BIG = 24, SMALL = 12, SHOT_SPEED = 9, SHOT_EVERY = 12, SAFE = 120, BURST = 30, LEVEL_SHOWN = 90, OVER_WAIT = 60;

static State state;
static bool paused, dirty = true;
static int steps; /* of this game, or of the title screen */
static unsigned seed;
static int score, best, level, lives;
static int ship, safe, reload;                /* the ship's place; steps until it can be hit, and fire */
static int to_fall, fallen, wait, since;      /* the level's meteors; steps to the next, and since the level began or the game was over */
static Meteor meteors[40];
static Shot shots[8];
static Burst bursts[12];

static int random(int n)
{
    seed = seed * 1103515245u + 12345u;
    return (int)((seed >> 16) % (unsigned)n);
}

static void begin_level(int n)
{
    level = n;
    to_fall = 6 + 4 * n;
    fallen = since = 0;
    wait = 30;
    say("level %d", level);
    play(START);
}

static void new_game(void)
{
    memset(meteors, 0, sizeof meteors);
    memset(shots, 0, sizeof shots);
    memset(bursts, 0, sizeof bursts);
    state = PLAYING;
    steps = 0;
    seed = 2026;
    score = 0;
    lives = 3;
    ship = SIZE / 2;
    safe = reload = 0;
    say("new game");
    begin_level(1);
}

static void burst(int x, int y, COLORREF color)
{
    Burst *oldest = bursts;
    for (int i = 1; i < COUNT(bursts); i++)
        if (bursts[i].left < oldest->left)
            oldest = &bursts[i];
    oldest->left = BURST;
    oldest->x = x;
    oldest->y = y;
    oldest->color = color;
}

static Meteor *add_meteor(int x, int y, int dx, int dy, int radius)
{
    for (int i = 0; i < COUNT(meteors); i++) {
        Meteor *m = &meteors[i];
        if (!m->live) {
            m->live = true;
            m->x = x;
            m->y = y;
            m->dx = dx;
            m->dy = dy;
            m->radius = radius;
            m->angle = random(64);
            m->spin = random(2) ? 1 : -1;
            m->shape = random(10);
            return m;
        }
    }
    return NULL;
}

/* The next meteor of the level: every third falls straight at the ship. */
static void drop_meteor(void)
{
    int radius = random(3) ? BIG : SMALL, x = BIG + random(SIZE - 2 * BIG), dx = random(25) - 12, dy = 30 + 4 * level + random(10);
    if (fallen % 3 == 0) {
        x = ship;
        dx = 0;
    }
    add_meteor(x * PART, -radius * PART, dx, dy, radius);
    fallen++;
    wait = level < 9 ? 60 - 4 * level : 24;
}

static bool near_to(const Meteor *m, int x, int y, int distance)
{
    int dx = m->x / PART - x, dy = m->y / PART - y;
    distance += m->radius;
    return dx * dx + dy * dy < distance * distance;
}

static void hit_meteor(Meteor *m)
{
    m->live = false;
    burst(m->x / PART, m->y / PART, RGB(0xFF, 0xB0, 0x40));
    score += m->radius == BIG ? 20 : 50;
    say("meteor hit, score %d", score);
    play(BOOM);
    rumble(0, 0x5000, 80);
    if (m->radius == BIG) {
        Meteor whole = *m;
        add_meteor(whole.x, whole.y, -18, whole.dy + 4, SMALL);
        add_meteor(whole.x, whole.y, 18, whole.dy + 4, SMALL);
    }
}

static void lose_ship(void)
{
    burst(ship, SHIP_Y, RGB(0x60, 0xE0, 0xFF));
    lives--;
    safe = SAFE;
    say("life lost, %d left", lives);
    play(HIT);
    rumble(0xC000, 0x8000, 300);
    if (lives == 0) {
        state = OVER;
        since = 0;
        if (score > best)
            best = score;
        say("game over, score %d, level %d", score, level);
    }
}

static void move_ship(const Input *in)
{
    ship += in->move;
    ship = ship < 16 ? 16 : ship > SIZE - 16 ? SIZE - 16 : ship;
    if (reload > 0)
        reload--;
    for (int i = 0; in->fire && reload == 0 && i < COUNT(shots); i++) {
        if (!shots[i].live) {
            shots[i].live = true;
            shots[i].x = ship;
            shots[i].y = SHIP_Y - 16;
            reload = SHOT_EVERY;
            play(LASER);
        }
    }
}

/* Everything falls, flies and fades by a step. */
static void move_rest(void)
{
    for (int i = 0; i < COUNT(shots); i++) {
        shots[i].y -= SHOT_SPEED;
        if (shots[i].y < 0)
            shots[i].live = false;
    }
    for (int i = 0; i < COUNT(meteors); i++) {
        Meteor *m = &meteors[i];
        int edge = m->radius * PART;
        m->x += m->dx;
        m->y += m->dy;
        m->angle = (m->angle + m->spin) & 63;
        if ((m->x < edge && m->dx < 0) || (m->x > SIZE * PART - edge && m->dx > 0))
            m->dx = -m->dx;
        if (m->y > SIZE * PART + edge)
            m->live = false;
    }
    for (int i = 0; i < COUNT(bursts); i++)
        if (bursts[i].left > 0)
            bursts[i].left--;
}

static void play_step(const Input *in)
{
    bool any = false;
    move_ship(in);
    move_rest();
    if (fallen < to_fall && --wait <= 0)
        drop_meteor();
    for (int i = 0; i < COUNT(meteors); i++) {
        for (int k = 0; k < COUNT(shots) && meteors[i].live; k++) {
            if (shots[k].live && near_to(&meteors[i], shots[k].x, shots[k].y, 4)) {
                shots[k].live = false;
                hit_meteor(&meteors[i]);
            }
        }
    }
    if (safe > 0)
        safe--;
    for (int i = 0; i < COUNT(meteors) && state == PLAYING; i++) {
        Meteor *m = &meteors[i];
        if (m->live && safe == 0 && near_to(m, ship, SHIP_Y, 9)) {
            m->live = false;
            burst(m->x / PART, m->y / PART, RGB(0xFF, 0xB0, 0x40));
            lose_ship();
        }
        any |= m->live;
    }
    if (state == PLAYING && fallen == to_fall && !any)
        begin_level(level + 1);
}

/* One step of whatever shows. */
static void step(void)
{
    Input in = read_input();
    steps++;
    since++;
    dirty = true;
    if (state == PLAYING)
        play_step(&in);
    else if (in.start && (state == TITLE || since > OVER_WAIT))
        new_game();
    else
        move_rest();
}

/* ---- the picture ------------------------------------------------------- */

static HDC mem;
static HBITMAP back, old_back;
static DWORD *pixels;

/* sin(i/64 of a turn) * 256. */
static int sine(int i)
{
    static const short QUARTER[17] = {0, 25, 50, 74, 98, 121, 142, 162, 181, 198, 213, 226, 237, 245, 251, 255, 256};
    i &= 63;
    if (i > 32)
        return -sine(i - 32);
    return QUARTER[i > 16 ? 32 - i : i];
}

static void colors(COLORREF pen, COLORREF brush)
{
    SetDCPenColor(mem, pen);
    SetDCBrushColor(mem, brush);
}

static void box(int x, int y, int w, int h, COLORREF color)
{
    RECT r = {x, y, x + w, y + h};
    SetDCBrushColor(mem, color);
    FillRect(mem, &r, (HBRUSH)GetStockObject(DC_BRUSH));
}

/* Letters of 3 by 5 squares, a row in each octal digit. */
static int glyph(char c)
{
    static const unsigned short DIGITS[10] = {075557, 026227, 061247, 061216, 055711, 074616, 034657, 071222, 075757, 075316};
    static const unsigned short LETTERS[26] = {025755, 065656, 034443, 065556, 074647, 074644, 034553, 055755, 072227, 011152, 055655, 044447, 057755,
                                               065555, 025552, 065644, 025563, 065655, 034216, 072222, 055557, 055552, 055775, 055255, 055222, 071247};
    if (c >= '0' && c <= '9')
        return DIGITS[c - '0'];
    return c >= 'A' && c <= 'Z' ? LETTERS[c - 'A'] : 0;
}

static int width(const char *text, int square)
{
    return (4 * (int)strlen(text) - 1) * square;
}

static void draw_text(int x, int y, int square, COLORREF color, const char *text)
{
    for (; *text; text++, x += 4 * square)
        for (int i = 0; i < 15; i++)
            if (glyph(*text) >> (14 - i) & 1)
                box(x + i % 3 * square, y + i / 3 * square, square, square, color);
}

static void draw_centred(int y, int square, COLORREF color, const char *text)
{
    draw_text((SIZE - width(text, square)) / 2, y, square, color, text);
}

static void draw_ship(int x, int y, bool flame)
{
    POINT hull[7] = {{x, y - 16}, {x + 5, y - 2}, {x + 14, y + 8}, {x + 5, y + 6}, {x - 5, y + 6}, {x - 14, y + 8}, {x - 5, y - 2}};
    if (flame)
        box(x - 3, y + 7, 6, 4 + steps % 6, RGB(0xFF, 0x90, 0x30));
    colors(RGB(0xE8, 0xF4, 0xFF), RGB(0x3A, 0x8C, 0xD8));
    Polygon(mem, hull, COUNT(hull));
    box(x - 1, y - 6, 3, 5, RGB(0xF0, 0xF8, 0xFF));
}

static void draw_meteor(const Meteor *m)
{
    static const int BUMPS[10] = {16, 13, 15, 12, 16, 14, 11, 16, 13, 15}; /* sixteenths of the radius */
    POINT edge[10];
    int x = m->x / PART, y = m->y / PART;
    for (int i = 0; i < COUNT(edge); i++) {
        int a = m->angle + i * 64 / COUNT(edge), r = m->radius * BUMPS[(i + m->shape) % COUNT(BUMPS)] / 16;
        edge[i].x = x + r * sine(a + 16) / 256;
        edge[i].y = y + r * sine(a) / 256;
    }
    colors(RGB(0xC8, 0xB0, 0x98), RGB(0x78, 0x60, 0x50));
    Polygon(mem, edge, COUNT(edge));
    box(x - m->radius / 3, y - m->radius / 4, m->radius / 4, m->radius / 4, RGB(0x50, 0x40, 0x38));
}

static void draw_burst(const Burst *b)
{
    int age = BURST - b->left, size = 1 + b->left / 7;
    for (int i = 0; i < 16; i++) {
        int far_out = age * (2 + i % 3) / 2;
        box(b->x + far_out * sine(i * 4 + 16) / 256, b->y + far_out * sine(i * 4) / 256, size, size, b->color);
    }
}

static void draw_sky(void)
{
    unsigned s = 12345;
    box(0, 0, SIZE, SIZE, RGB(0x06, 0x08, 0x18));
    for (int i = 0; i < 70; i++) {
        /* The near ones are bright, big and fast. */
        int near_by = i % 3, x, y;
        s = s * 1103515245u + 12345u;
        x = (int)((s >> 16) % SIZE);
        s = s * 1103515245u + 12345u;
        y = (int)(((s >> 16) + steps * (near_by + 1) / 2) % SIZE);
        box(x, y, 1 + near_by / 2, 1 + near_by / 2, RGB(0x50 + 0x40 * near_by, 0x58 + 0x40 * near_by, 0x7F + 0x40 * near_by));
    }
}

static void render(void)
{
    const COLORREF white = RGB(0xF0, 0xF4, 0xFF), gold = RGB(0xFF, 0xC8, 0x40), blue = RGB(0x80, 0xA8, 0xE0);
    char text[32];
    SelectObject(mem, GetStockObject(DC_PEN));
    SelectObject(mem, GetStockObject(DC_BRUSH));
    draw_sky();
    for (int i = 0; i < COUNT(meteors); i++)
        if (meteors[i].live)
            draw_meteor(&meteors[i]);
    for (int i = 0; i < COUNT(shots); i++)
        if (shots[i].live)
            box(shots[i].x - 1, shots[i].y - 6, 3, 12, RGB(0x80, 0xFF, 0x90));
    /* A new ship blinks as long as nothing can hit it. */
    if (state == PLAYING && safe / 6 % 2 == 0)
        draw_ship(ship, SHIP_Y, true);
    for (int i = 0; i < COUNT(bursts); i++)
        if (bursts[i].left > 0)
            draw_burst(&bursts[i]);
    if (state == TITLE) {
        draw_centred(110, 14, gold, "METEORS");
        draw_ship(SIZE / 2, 250, true);
        draw_centred(310, 4, white, "PRESS ENTER OR A");
        sprintf(text, "BEST %d", best);
        draw_centred(350, 3, blue, text);
        sprintf(text, "CONTROLLER %d", user + 1);
        draw_centred(440, 2, blue, user < 0 ? "KEYBOARD" : text);
    } else {
        sprintf(text, "SCORE %06d", score);
        draw_text(10, 10, 3, white, text);
        sprintf(text, "LEVEL %d", level);
        draw_centred(10, 3, blue, text);
        for (int i = 0; i < lives; i++)
            draw_ship(SIZE - 24 - 34 * i, 24, false);
        if (state == PLAYING && since < LEVEL_SHOWN && !paused)
            draw_centred(200, 8, gold, text);
    }
    if (state == OVER) {
        draw_centred(180, 10, gold, "GAME OVER");
        draw_centred(260, 4, white, "PRESS ENTER OR A");
    }
    if (paused)
        draw_centred(200, 10, white, "PAUSED");
}

static void make_back(void)
{
    BITMAPINFO bi;
    memset(&bi, 0, sizeof bi);
    bi.bmiHeader.biSize = sizeof bi.bmiHeader;
    bi.bmiHeader.biWidth = SIZE;
    bi.bmiHeader.biHeight = -SIZE;
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    bi.bmiHeader.biCompression = BI_RGB;
    mem = CreateCompatibleDC(NULL);
    back = CreateDIBSection(mem, &bi, DIB_RGB_COLORS, (void **)&pixels, NULL, 0);
    if (back != NULL)
        old_back = (HBITMAP)SelectObject(mem, back);
}

static void paint(HWND h)
{
    PAINTSTRUCT ps;
    HDC dc = BeginPaint(h, &ps);
    if (dirty)
        render();
    dirty = false;
    BitBlt(dc, 0, 0, SIZE, SIZE, mem, 0, 0, SRCCOPY);
    EndPaint(h, &ps);
}

/* The picture as a 32-bit BMP file next to the program. */
static void save_picture(void)
{
    BITMAPFILEHEADER fh;
    BITMAPINFOHEADER ih;
    WCHAR path[MAX_PATH];
    char name[32];
    DWORD done;
    HANDLE f;
    if (dirty)
        render();
    dirty = false;
    GdiFlush();
    sprintf(name, "meteors-%04d.bmp", steps);
    beside(path, name);
    f = CreateFileW(path, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, NULL);
    if (f == INVALID_HANDLE_VALUE) {
        say("cannot save %s: error %lu", name, GetLastError());
        return;
    }
    memset(&fh, 0, sizeof fh);
    memset(&ih, 0, sizeof ih);
    ih.biSize = sizeof ih;
    ih.biWidth = ih.biHeight = SIZE;
    ih.biPlanes = 1;
    ih.biBitCount = 32;
    ih.biCompression = BI_RGB;
    ih.biSizeImage = SIZE * SIZE * 4;
    fh.bfType = 0x4D42;
    fh.bfOffBits = sizeof fh + sizeof ih;
    fh.bfSize = fh.bfOffBits + ih.biSizeImage;
    WriteFile(f, &fh, sizeof fh, &done, NULL);
    WriteFile(f, &ih, sizeof ih, &done, NULL);
    for (int y = SIZE - 1; y >= 0; y--)
        WriteFile(f, pixels + y * SIZE, SIZE * 4, &done, NULL);
    CloseHandle(f);
    say("saved %s (%dx%d)", name, SIZE, SIZE);
}

/* ---- the window -------------------------------------------------------- */

static LARGE_INTEGER frequency, last_time;
static LONGLONG due; /* time not yet played, in ticks * STEPS_A_SECOND */

static void check(int id, bool on)
{
    CheckMenuItem(GetMenu(win), id, MF_BYCOMMAND | (on ? MF_CHECKED : MF_UNCHECKED));
}

static void show(void)
{
    dirty = true;
    InvalidateRect(win, NULL, FALSE);
}

static void set_pause(bool on)
{
    paused = on;
    say(on ? "paused" : "resumed");
    check(IDM_PAUSE, on);
    rumble(0, 0, 0);
    if (!on)
        forget_keys();
    show();
}

/* What the controller asks for besides playing. */
static void poll_pad(void)
{
    if (!read_pad() && state == PLAYING && !paused)
        set_pause(true);
    if (pressed & XINPUT_GAMEPAD_START && (paused || state == PLAYING)) {
        pressed &= ~XINPUT_GAMEPAD_START;
        set_pause(!paused);
    }
}

/* The timer: plays the steps that are due. */
static void tick(void)
{
    LARGE_INTEGER t;
    poll_pad();
    QueryPerformanceCounter(&t);
    due += (t.QuadPart - last_time.QuadPart) * STEPS_A_SECOND;
    last_time = t;
    if (due > MOST_STEPS * frequency.QuadPart)
        due = MOST_STEPS * frequency.QuadPart;
    if (paused)
        due = 0;
    if (due < frequency.QuadPart)
        return;
    for (; due >= frequency.QuadPart; due -= frequency.QuadPart)
        step();
    show();
}

static void command(int id)
{
    switch (id) {
    case IDM_NEW: /* a paused game starts paused */
        new_game();
        show();
        break;
    case IDM_PAUSE:
        set_pause(!paused);
        break;
    case IDM_STEP:
        if (!paused)
            set_pause(true);
        poll_pad();
        step();
        say("step %d", steps);
        show();
        break;
    case IDM_SAVE:
        save_picture();
        break;
    case IDM_MUSIC:
        music_on = !music_on;
        if (music != NULL && music_on)
            music->Start();
        else if (music != NULL)
            music->Stop();
        check(IDM_MUSIC, music_on);
        say("music %s", music_on ? "on" : "off");
        break;
    case IDM_EXIT:
        DestroyWindow(win);
        break;
    }
}

/* Esc: from the game to the title screen, from there out. */
static void leave(void)
{
    if (state == TITLE) {
        DestroyWindow(win);
        return;
    }
    if (paused)
        set_pause(false);
    say("game left, score %d", score);
    state = TITLE;
    memset(meteors, 0, sizeof meteors);
    memset(shots, 0, sizeof shots);
    memset(bursts, 0, sizeof bursts);
    rumble(0, 0, 0);
    show();
}

static LRESULT CALLBACK window_proc(HWND h, UINT msg, WPARAM wp, LPARAM lp)
{
    int key;
    switch (msg) {
    case WM_ERASEBKGND:
        return 1;
    case WM_PAINT:
        paint(h);
        return 0;
    case WM_TIMER:
        tick();
        return 0;
    case WM_COMMAND:
        command(LOWORD(wp));
        return 0;
    case WM_KEYDOWN:
        key = key_of(wp);
        if (key >= 0) {
            /* A key held down comes again and again. */
            tapped[key] |= !(lp & 0x40000000);
            held[key] = true;
            pad_used = false;
        } else if (wp == VK_ESCAPE && !(lp & 0x40000000)) {
            leave();
        }
        return 0;
    case WM_KEYUP:
        key = key_of(wp);
        if (key >= 0)
            held[key] = false;
        return 0;
    case WM_KILLFOCUS: /* the keys go up unseen */
        if (!paused)
            forget_keys();
        return 0;
    case WM_SOUND_LOST:
        if (engine != NULL) {
            say("no sound: %08lx", (unsigned long)lp);
            close_sound();
        }
        return 0;
    case WM_DESTROY:
        KillTimer(h, TIMER_ID);
        rumble(0, 0, 0);
        PostQuitMessage(0);
        return 0;
    }
    return DefWindowProcW(h, msg, wp, lp);
}

static bool make_window(HINSTANCE instance)
{
    const DWORD style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
    RECT r = {0, 0, SIZE, SIZE};
    WNDCLASSEXW wc;
    memset(&wc, 0, sizeof wc);
    wc.cbSize = sizeof wc;
    wc.lpfnWndProc = window_proc;
    wc.hInstance = instance;
    wc.hIcon = LoadIconW(NULL, (LPCWSTR)IDI_APPLICATION);
    wc.hCursor = LoadCursorW(NULL, (LPCWSTR)IDC_ARROW);
    wc.lpszMenuName = MAKEINTRESOURCEW(IDR_MENU);
    wc.lpszClassName = CLASS_NAME;
    AdjustWindowRect(&r, style, TRUE);
    if (RegisterClassExW(&wc))
        win = CreateWindowExW(0, CLASS_NAME, L"Meteors", style, CW_USEDEFAULT, CW_USEDEFAULT, r.right - r.left, r.bottom - r.top, NULL, NULL, instance, NULL);
    if (win == NULL)
        say("no window: error %lu", GetLastError());
    return win != NULL;
}

int WINAPI WinMain(HINSTANCE instance, HINSTANCE, LPSTR, int how)
{
    HACCEL accel = LoadAcceleratorsW(instance, MAKEINTRESOURCEW(IDR_ACCEL));
    MSG m;
    if (FAILED(CoInitializeEx(NULL, COINIT_MULTITHREADED)))
        return 1;
    make_back();
    if (back == NULL || !make_window(instance))
        return 1;
    ShowWindow(win, how);
    open_sound();
    QueryPerformanceFrequency(&frequency);
    QueryPerformanceCounter(&last_time);
    SetTimer(win, TIMER_ID, TIMER_MS, NULL);
    say("ready");
    while (GetMessageW(&m, NULL, 0, 0) > 0) {
        if (!TranslateAcceleratorW(win, accel, &m)) {
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
    close_sound();
    for (int i = 0; i < SOUNDS; i++)
        if (sounds[i].file != NULL)
            HeapFree(GetProcessHeap(), 0, sounds[i].file);
    SelectObject(mem, old_back);
    DeleteObject(back);
    DeleteDC(mem);
    CoUninitialize();
    say("exit %d", (int)m.wParam);
    return (int)m.wParam;
}
