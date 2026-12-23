/* XInput with a USB controller the test harness plays (xtask's usbpeer),
   the model given as the argument:
   every button, trigger and stick value through all three DLLs, packet
   numbers, the guide button through ordinal 100, keystrokes, rumble as the
   controller's motors have it, capabilities, and the controller unplugged
   and plugged back.
   The program asks the harness with OPOS-INJECT lines in OpOS's log. Runs
   in the controllers' step (`cargo xtask pads`), in OpOS only. */
#include <windows.h>
#include <xinput.h>
#include <stdio.h>
#include <string.h>

typedef DWORD (WINAPI *GET)(DWORD, XINPUT_STATE *);
static const char *const NAMES[] = {"xinput1_4.dll", "xinput1_3.dll", "xinput9_1_0.dll"};
#define DLLS 3
static HMODULE dll[DLLS];
static GET get[DLLS];
static DWORD user; /* the controller's */
static char plug[40];
static int failures;

#define CHECK(ok, ...) \
    do { \
        if (!(ok) && ++failures <= 40) { \
            printf("line %d: ", __LINE__); \
            printf(__VA_ARGS__); \
            printf("\n"); \
        } \
    } while (0)

/* Asks the harness to move the controller. */
static void ask(const char *spec)
{
    char line[256];
    snprintf(line, sizeof line, "OPOS-INJECT %s", spec);
    OutputDebugStringA(line);
}

static DWORD connected(void)
{
    XINPUT_STATE s;
    DWORD users = 0;
    for (DWORD i = 0; i < XUSER_MAX_COUNT; i++)
        if (get[0](i, &s) == ERROR_SUCCESS)
            users |= 1u << i;
    return users;
}

/* Waits until other users than `before` are connected; those now. */
static DWORD connection(DWORD before, DWORD ms)
{
    DWORD now;
    ULONGLONG end = GetTickCount64() + ms;
    while ((now = connected()) == before && GetTickCount64() < end)
        Sleep(5);
    return now;
}

/* Plugs the controller in; the users then. An Xbox One pad is there from its
   first report on, so it reports until it is: a player touches it. */
static DWORD plug_in(DWORD before)
{
    DWORD now = before;
    ask(plug);
    for (int i = 0; i < 50 && now == before; i++) {
        ask("pad0:neutral");
        now = connection(before, 200);
    }
    return now;
}

/* Asks for `spec` and waits until every DLL shows `want`. */
static void expect(const char *spec, const XINPUT_GAMEPAD *want)
{
    ULONGLONG end = GetTickCount64() + 5000;
    ask(spec);
    for (int d = 0; d < DLLS; d++) {
        XINPUT_STATE s;
        DWORD r;
        while (((r = get[d](user, &s)) != 0 || memcmp(&s.Gamepad, want, sizeof *want)) && GetTickCount64() < end)
            Sleep(1);
        const XINPUT_GAMEPAD *g = &s.Gamepad;
        CHECK(r == 0 && !memcmp(g, want, sizeof *want), "%s after %s: %lu, %04x %u %u (%d,%d) (%d,%d)", NAMES[d], spec, r, g->wButtons, g->bLeftTrigger, g->bRightTrigger, g->sThumbLX, g->sThumbLY,
              g->sThumbRX, g->sThumbRY);
    }
}

static const struct {
    const char *name;
    WORD bit, vk;
} BUTTONS[] = {
    {"a", XINPUT_GAMEPAD_A, VK_PAD_A},
    {"b", XINPUT_GAMEPAD_B, VK_PAD_B},
    {"x", XINPUT_GAMEPAD_X, VK_PAD_X},
    {"y", XINPUT_GAMEPAD_Y, VK_PAD_Y},
    {"rb", XINPUT_GAMEPAD_RIGHT_SHOULDER, VK_PAD_RSHOULDER},
    {"lb", XINPUT_GAMEPAD_LEFT_SHOULDER, VK_PAD_LSHOULDER},
    {"up", XINPUT_GAMEPAD_DPAD_UP, VK_PAD_DPAD_UP},
    {"down", XINPUT_GAMEPAD_DPAD_DOWN, VK_PAD_DPAD_DOWN},
    {"left", XINPUT_GAMEPAD_DPAD_LEFT, VK_PAD_DPAD_LEFT},
    {"right", XINPUT_GAMEPAD_DPAD_RIGHT, VK_PAD_DPAD_RIGHT},
    {"start", XINPUT_GAMEPAD_START, VK_PAD_START},
    {"back", XINPUT_GAMEPAD_BACK, VK_PAD_BACK},
    {"ls", XINPUT_GAMEPAD_LEFT_THUMB, VK_PAD_LTHUMB_PRESS},
    {"rs", XINPUT_GAMEPAD_RIGHT_THUMB, VK_PAD_RTHUMB_PRESS},
};
#define BUTTON_COUNT (int)(sizeof BUTTONS / sizeof *BUTTONS)
static const XINPUT_GAMEPAD REST;

static void buttons(void)
{
    typedef DWORD (WINAPI *KEY)(DWORD, DWORD, XINPUT_KEYSTROKE *);
    KEY key = (KEY)(void *)GetProcAddress(dll[0], "XInputGetKeystroke");
    XINPUT_KEYSTROKE k;
    char spec[64];
    for (int i = 0; i < BUTTON_COUNT; i++) {
        XINPUT_GAMEPAD g = {0};
        g.wButtons = BUTTONS[i].bit;
        snprintf(spec, sizeof spec, "pad0:%s:down", BUTTONS[i].name);
        expect(spec, &g);
        DWORD r = key(user, 0, &k);
        CHECK(r == 0 && k.VirtualKey == BUTTONS[i].vk && k.Flags == XINPUT_KEYSTROKE_KEYDOWN && k.UserIndex == user, "%s: %lu, %04x flags %x", spec, r, k.VirtualKey, k.Flags);
        snprintf(spec, sizeof spec, "pad0:%s:up", BUTTONS[i].name);
        expect(spec, &REST);
        do /* a slow machine sees repeats first */
            r = key(user, 0, &k);
        while (r == 0 && k.Flags & XINPUT_KEYSTROKE_REPEAT);
        CHECK(r == 0 && k.VirtualKey == BUTTONS[i].vk && k.Flags == XINPUT_KEYSTROKE_KEYUP, "%s: %lu, %04x flags %x", spec, r, k.VirtualKey, k.Flags);
    }

    /* The guide button: only ordinal 100 has it. */
    GET get100 = (GET)(void *)GetProcAddress(dll[0], MAKEINTRESOURCEA(100));
    XINPUT_STATE s = {0};
    ULONGLONG end = GetTickCount64() + 5000;
    ask("pad0:guide:down");
    while (get100(user, &s) == 0 && s.Gamepad.wButtons != 0x0400 && GetTickCount64() < end)
        Sleep(1);
    CHECK(s.Gamepad.wButtons == 0x0400, "guide: %04x", s.Gamepad.wButtons);
    expect("pad0:guide:up", &REST);
}

static void axes(void)
{
    static const int sticks[] = {32767, -32768, 1, -1, 12345, -12345, 0};
    static const int triggers[] = {255, 1, 128, 0};
    static const char *const names[] = {"lx", "ly", "rx", "ry"};
    char spec[64];
    for (int a = 0; a < 4; a++)
        for (int i = 0; i < 7; i++) {
            XINPUT_GAMEPAD g = {0};
            *(a == 0 ? &g.sThumbLX : a == 1 ? &g.sThumbLY : a == 2 ? &g.sThumbRX : &g.sThumbRY) = (SHORT)sticks[i];
            snprintf(spec, sizeof spec, "pad0:%s:%d", names[a], sticks[i]);
            expect(spec, &g);
        }
    for (int right = 0; right < 2; right++)
        for (int i = 0; i < 4; i++) {
            XINPUT_GAMEPAD g = {0};
            *(right ? &g.bRightTrigger : &g.bLeftTrigger) = (BYTE)triggers[i];
            snprintf(spec, sizeof spec, "pad0:%s:%d", right ? "rt" : "lt", triggers[i]);
            expect(spec, &g);
        }
}

static void packets(void)
{
    XINPUT_GAMEPAD g = {0};
    XINPUT_STATE s;
    DWORD first[DLLS];
    g.wButtons = XINPUT_GAMEPAD_X;
    g.sThumbLX = -20000;
    expect("pad0:x:down pad0:lx:-20000", &g);
    for (int d = 0; d < DLLS; d++) {
        get[d](user, &s);
        first[d] = s.dwPacketNumber;
    }
    Sleep(100);
    for (int d = 0; d < DLLS; d++) {
        get[d](user, &s);
        CHECK(s.dwPacketNumber == first[d], "%s: packet %lu, then %lu at rest", NAMES[d], first[d], s.dwPacketNumber);
    }
    expect("pad0:neutral", &REST);
    for (int d = 0; d < DLLS; d++) {
        get[d](user, &s);
        CHECK(s.dwPacketNumber != first[d], "%s: packet %lu still after a report", NAMES[d], first[d]);
    }
}

/* The harness looks whether the motors do this, and presses a button once it
   has: this program goes on then. (It asks the last DLL, which is never
   disabled.) */
static void motors(DWORD low, DWORD high)
{
    char line[100];
    XINPUT_STATE s = {0};
    if (!strcmp(plug, "pad0:plug:hid"))
        snprintf(line, sizeof line, "OPOS-USBPEER pad0:rumble = none");
    else
        snprintf(line, sizeof line, "OPOS-USBPEER pad0:rumble:%lu:%lu = %lu %lu", low, high, low, high);
    OutputDebugStringA(line);
    for (int down = 1; down >= 0; down--) {
        ULONGLONG end = GetTickCount64() + 30000;
        ask(down ? "pad0:start:down" : "pad0:start:up");
        while (get[DLLS - 1](user, &s) == 0 && s.Gamepad.wButtons != (down ? XINPUT_GAMEPAD_START : 0) && GetTickCount64() < end)
            Sleep(1);
        CHECK(s.Gamepad.wButtons == (down ? XINPUT_GAMEPAD_START : 0), "no answer after %s", line);
    }
}

static void others(void)
{
    /* Speeds that a motor with 256 steps and one with 100 both have. */
    static const XINPUT_VIBRATION speeds[DLLS] = {{0x3333, 0xCCCC}, {0x6666, 0x9999}, {0x9999, 0x3333}};
    for (int d = 0; d < DLLS; d++) {
        typedef DWORD (WINAPI *CAPS)(DWORD, DWORD, XINPUT_CAPABILITIES *);
        typedef DWORD (WINAPI *SET)(DWORD, XINPUT_VIBRATION *);
        XINPUT_CAPABILITIES c = {0};
        typedef void (WINAPI *ENABLE)(BOOL);
        XINPUT_VIBRATION v = speeds[d], none = {0, 0}, other = {v.wRightMotorSpeed, 0};
        DWORD r = ((CAPS)(void *)GetProcAddress(dll[d], "XInputGetCapabilities"))(user, XINPUT_FLAG_GAMEPAD, &c);
        CHECK(r == 0 && c.Type == XINPUT_DEVTYPE_GAMEPAD && c.SubType == XINPUT_DEVSUBTYPE_GAMEPAD, "%s capabilities: %lu, %u, %u", NAMES[d], r, c.Type, c.SubType);
        SET set = (SET)(void *)GetProcAddress(dll[d], "XInputSetState");
        ENABLE enable = (ENABLE)(void *)GetProcAddress(dll[d], "XInputEnable");
        DWORD on = set(user, &v);
        motors(v.wLeftMotorSpeed, v.wRightMotorSpeed);
        if (enable) {
            /* What is set meanwhile waits. */
            enable(FALSE);
            motors(0, 0);
            CHECK(set(user, &other) == 0, "%s rumble while disabled", NAMES[d]);
            /* (Twice: the first look may come before a wrong speed does.) */
            motors(0, 0);
            motors(0, 0);
            enable(TRUE);
            motors(other.wLeftMotorSpeed, 0);
        }
        DWORD off = set(user, &none);
        motors(0, 0);
        CHECK(on == 0 && off == 0, "%s rumble: %lu, %lu", NAMES[d], on, off);
    }
}

static void unplugging(void)
{
    XINPUT_GAMEPAD g = {0};
    XINPUT_STATE s;
    DWORD with = connected();
    ask("pad0:a:down pad0:unplug");
    DWORD without = connection(with, 10000);
    CHECK(without == (with & ~(1u << user)), "users %lx, then %lx without it", with, without);
    for (int d = 0; d < DLLS; d++) {
        DWORD r = get[d](user, &s);
        CHECK(r == ERROR_DEVICE_NOT_CONNECTED, "%s without it: %lu", NAMES[d], r);
    }
    CHECK(plug_in(without) == with, "it did not come back");
    g.wButtons = XINPUT_GAMEPAD_B;
    expect("pad0:b:down", &g);
}

int main(int argc, char **argv)
{
    static const struct {
        const char *name;
        void (*run)(void);
    } sections[] = {{"buttons", buttons}, {"axes", axes}, {"packets", packets}, {"capabilities and rumble", others}, {"unplugging", unplugging}};
    for (int d = 0; d < DLLS; d++) {
        dll[d] = LoadLibraryA(NAMES[d]);
        get[d] = (GET)(void *)GetProcAddress(dll[d], "XInputGetState");
    }
    DWORD before = connected();
    snprintf(plug, sizeof plug, "pad0:plug:%s", argc > 1 ? argv[1] : "hid");
    DWORD came = plug_in(before) & ~before;
    if (!came) {
        printf("no controller came\n");
        return 1;
    }
    while (!(came >> user & 1))
        user++;
    for (int i = 0; i < (int)(sizeof sections / sizeof *sections); i++) {
        printf("%s\n", sections[i].name);
        sections[i].run();
    }
    ask("pad0:unplug");
    return failures != 0;
}
