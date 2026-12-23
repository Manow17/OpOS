/* XInput with controllers, in xinput1_4, xinput1_3 and xinput9_1_0: this
   program plugs them in itself, through \Device\Pads (its INJECT call,
   docs/ARCHITECTURE.md, interface C): states, packet numbers, four users
   and a fifth controller, unplugging, capabilities, batteries, headset
   audio, XInputEnable, and XInputGetKeystroke's presses, releases,
   triggers, sticks, repeats and XUSER_INDEX_ANY.
   Windows has no such device. The program therefore prints the names of
   its sections and a line for each check that fails; on Windows it prints
   the names alone, which is what a run in OpOS without a failure prints.
   A run in OpOS that cannot open the device fails too.
   Times are checked so that a stalled machine cannot fail them: a repeat
   is too early by the time measured around it, and too late only when a
   call that began after it was due found nothing.
   The metric is one XInputGetState of a connected controller (OpOS). */
#include <windows.h>
#include <xinput.h>
#include <stdio.h>
#include <string.h>
#include <stdarg.h>
#include <math.h>

#define NOT_CONNECTED ERROR_DEVICE_NOT_CONNECTED /* 1167 */
#define GUIDE 0x0400                             /* seen through ordinal 100 only */

/* ---- checks ---------------------------------------------------------- */

static int failures;

static void failed(int line, const char *format, ...)
{
    va_list v;
    if (++failures > 40)
        return; /* one mistake can fail hundreds of checks */
    printf("line %d: ", line);
    va_start(v, format);
    vprintf(format, v);
    va_end(v);
    printf("\n");
}
#define CHECK(ok, ...) \
    do { \
        if (!(ok)) \
            failed(__LINE__, __VA_ARGS__); \
    } while (0)

static double now_ms(void)
{
    LARGE_INTEGER f, t;
    QueryPerformanceFrequency(&f);
    QueryPerformanceCounter(&t);
    return (double)t.QuadPart * 1000 / (double)f.QuadPart;
}

/* ---- \Device\Pads (win/abi/src/pads.rs) ------------------------------- */

#define SLOTS 8
#define ANY 0xFFFFFFFF
#define PADS_CODE(f) ((0x8002u << 16) | ((f) << 2) | 3)
#define PADS_LIST PADS_CODE(1)
#define PADS_INJECT PADS_CODE(6)
enum { STATE, ATTACH, DETACH };

struct pad {
    DWORD kind, instance;
    WORD vendor, product, version, subtype;
    DWORD flags, report, descriptor, reserved;
    WCHAR name[64];
};
struct pads {
    DWORD serial, present;
    struct pad pads[SLOTS];
};
struct inject {
    DWORD slot, what;
    struct {
        ULONGLONG time;
        DWORD reports, instance, packet;
        XINPUT_GAMEPAD pad; /* the same fields in the same order */
    } state;
};
typedef char pads_size[sizeof(struct pads) == 1288 ? 1 : -1];
typedef char inject_size[sizeof(struct inject) == 40 ? 1 : -1];

/* ntdll's types, under names no header has. */
struct ustr {
    USHORT length, size;
    const WCHAR *text;
};
struct attributes {
    ULONG length;
    HANDLE root;
    struct ustr *name;
    ULONG flags;
    void *security, *quality;
};
struct status {
    LONG_PTR status;
    ULONG_PTR information;
};
static LONG (WINAPI *nt_create)(HANDLE *, ACCESS_MASK, struct attributes *, struct status *, LARGE_INTEGER *, ULONG, ULONG, ULONG, ULONG, void *, ULONG);
static LONG (WINAPI *nt_control)(HANDLE, HANDLE, void *, void *, struct status *, ULONG, void *, ULONG, void *, ULONG);
static LONG (WINAPI *nt_close)(HANDLE);

static HANDLE device;
static DWORD attached; /* bit i: this program plugged in slot i */
static double changed; /* when a controller last changed (now_ms) */
static int refused;    /* an INJECT failed: the rest cannot be checked */

static LONG open_device(void)
{
    static const WCHAR name[] = L"\\Device\\Pads";
    struct ustr u = {sizeof name - sizeof(WCHAR), sizeof name, name};
    struct attributes at = {sizeof at, NULL, &u, 0x40 /* OBJ_CASE_INSENSITIVE */, NULL, NULL};
    struct status st;
    /* FILE_OPEN, FILE_SYNCHRONOUS_IO_NONALERT */
    return nt_create(&device, GENERIC_READ | GENERIC_WRITE | SYNCHRONIZE, &at, &st, NULL, 0, FILE_SHARE_READ | FILE_SHARE_WRITE, 1, 0x20, NULL, 0);
}

/* Whether this is OpOS: its iphlpapi.dll has an export of its own. */
static int on_opos(void)
{
    HMODULE h = LoadLibraryA("iphlpapi.dll");
    return h && GetProcAddress(h, "OpOSConfigureInterface");
}

static DWORD present(void)
{
    static struct pads p;
    struct status st;
    LONG s = nt_control(device, NULL, NULL, NULL, &st, PADS_LIST, NULL, 0, &p, sizeof p);
    CHECK(s == 0, "LIST: %08lx", s);
    return s == 0 ? p.present : 0;
}

static LONG inject(DWORD slot, DWORD what, const XINPUT_GAMEPAD *pad)
{
    struct inject in;
    struct status st;
    memset(&in, 0, sizeof in);
    in.slot = slot;
    in.what = what;
    if (pad)
        in.state.pad = *pad;
    changed = now_ms();
    LONG s = nt_control(device, NULL, NULL, NULL, &st, PADS_INJECT, &in, sizeof in, NULL, 0);
    if (s != 0) {
        if (!refused)
            printf("inject refused: %08lx (slot %lx, what %lu)\n", s, slot, what);
        refused = 1;
        failures++;
    }
    return s;
}

/* Plugs a controller in; it must take the first free slot. */
static DWORD attach(void)
{
    DWORD before = present(), want = 0;
    while (before >> want & 1)
        want++;
    if (inject(ANY, ATTACH, NULL) != 0)
        return want;
    DWORD came = present() & ~before;
    attached |= came;
    CHECK(came == 1u << want, "attached %lx beside %lx", came, before);
    return want;
}

static void detach(DWORD slot)
{
    if (inject(slot, DETACH, NULL) == 0)
        attached &= ~(1u << slot);
}

static void detach_all(void)
{
    for (DWORD i = 0; i < SLOTS; i++)
        if (attached >> i & 1)
            detach(i);
}

static void set_pad(DWORD slot, const XINPUT_GAMEPAD *pad)
{
    inject(slot, STATE, pad);
}

static void buttons(DWORD slot, WORD bits)
{
    XINPUT_GAMEPAD g = {0};
    g.wButtons = bits;
    set_pad(slot, &g);
}

/* ---- the DLLs --------------------------------------------------------- */

struct dll {
    const char *name;
    DWORD (WINAPI *get)(DWORD, XINPUT_STATE *);
    DWORD (WINAPI *get100)(DWORD, XINPUT_STATE *);
    DWORD (WINAPI *set)(DWORD, XINPUT_VIBRATION *);
    DWORD (WINAPI *caps)(DWORD, DWORD, XINPUT_CAPABILITIES *);
    void (WINAPI *enable)(BOOL);
    DWORD (WINAPI *key)(DWORD, DWORD, XINPUT_KEYSTROKE *);
    DWORD (WINAPI *battery)(DWORD, BYTE, XINPUT_BATTERY_INFORMATION *);
    DWORD (WINAPI *ids)(DWORD, WCHAR *, UINT *, WCHAR *, UINT *);
    DWORD (WINAPI *guids)(DWORD, GUID *, GUID *);
};
static struct dll dlls[] = {{"xinput1_4.dll"}, {"xinput1_3.dll"}, {"xinput9_1_0.dll"}};
#define DLLS 3
#define EACH(d) for (struct dll *d = dlls; d < dlls + DLLS; d++)
#define EACH_KEYS(d) EACH(d) if (d->key)

static void load(void)
{
    EACH(d) {
        HMODULE m = LoadLibraryA(d->name);
        CHECK(m, "%s is not there", d->name);
        d->get = (void *)GetProcAddress(m, "XInputGetState");
        d->get100 = (void *)GetProcAddress(m, MAKEINTRESOURCEA(100));
        d->set = (void *)GetProcAddress(m, "XInputSetState");
        d->caps = (void *)GetProcAddress(m, "XInputGetCapabilities");
        d->enable = (void *)GetProcAddress(m, "XInputEnable");
        d->key = (void *)GetProcAddress(m, "XInputGetKeystroke");
        d->battery = (void *)GetProcAddress(m, "XInputGetBatteryInformation");
        d->ids = (void *)GetProcAddress(m, "XInputGetAudioDeviceIds");
        d->guids = (void *)GetProcAddress(m, "XInputGetDSoundAudioDeviceGuids");
    }
    struct dll *d4 = &dlls[0], *d3 = &dlls[1], *d9 = &dlls[2];
    CHECK(d4->get100 && d4->enable && d4->key && d4->battery && d4->ids, "%s lacks a function", d4->name);
    CHECK(d3->get100 && d3->enable && d3->key && d3->battery && d3->guids, "%s lacks a function", d3->name);
    CHECK(d9->guids, "%s lacks a function", d9->name);
    EACH(d) CHECK(d->get && d->set && d->caps, "%s lacks a function", d->name);
}

static const char *text(const XINPUT_GAMEPAD *g)
{
    static char t[4][64];
    static int n;
    n = (n + 1) % 4;
    snprintf(t[n], sizeof t[n], "%04x %u %u (%d,%d) (%d,%d)", g->wButtons, g->bLeftTrigger, g->bRightTrigger, g->sThumbLX, g->sThumbLY, g->sThumbRX, g->sThumbRY);
    return t[n];
}

/* Checks that DLL d gives user the state want, the guide button through
   ordinal 100 only; returns the packet number. */
#define SEE(d, user, want) see(__LINE__, d, user, want)
static DWORD see(int line, struct dll *d, DWORD user, const XINPUT_GAMEPAD *want)
{
    XINPUT_STATE s;
    XINPUT_GAMEPAD w = *want;
    if (d->get100) {
        memset(&s, 0xCC, sizeof s);
        DWORD r = d->get100(user, &s);
        if (r != 0 || memcmp(&s.Gamepad, &w, sizeof w))
            failed(line, "%s ordinal 100, user %lu: %lu, %s, not %s", d->name, user, r, text(&s.Gamepad), text(&w));
    }
    w.wButtons &= ~GUIDE;
    memset(&s, 0xCC, sizeof s);
    DWORD r = d->get(user, &s);
    if (r != 0 || memcmp(&s.Gamepad, &w, sizeof w))
        failed(line, "%s user %lu: %lu, %s, not %s", d->name, user, r, text(&s.Gamepad), text(&w));
    return s.dwPacketNumber;
}

static const XINPUT_GAMEPAD NEUTRAL;
static const XINPUT_GAMEPAD BUSY = {XINPUT_GAMEPAD_A | XINPUT_GAMEPAD_DPAD_LEFT, 200, 100, 20000, -20000, -12345, 12345};

/* ---- the sections ----------------------------------------------------- */

static const struct {
    WORD bit, vk;
} BUTTONS[] = {
    {XINPUT_GAMEPAD_A, VK_PAD_A},
    {XINPUT_GAMEPAD_B, VK_PAD_B},
    {XINPUT_GAMEPAD_X, VK_PAD_X},
    {XINPUT_GAMEPAD_Y, VK_PAD_Y},
    {XINPUT_GAMEPAD_RIGHT_SHOULDER, VK_PAD_RSHOULDER},
    {XINPUT_GAMEPAD_LEFT_SHOULDER, VK_PAD_LSHOULDER},
    {XINPUT_GAMEPAD_DPAD_UP, VK_PAD_DPAD_UP},
    {XINPUT_GAMEPAD_DPAD_DOWN, VK_PAD_DPAD_DOWN},
    {XINPUT_GAMEPAD_DPAD_LEFT, VK_PAD_DPAD_LEFT},
    {XINPUT_GAMEPAD_DPAD_RIGHT, VK_PAD_DPAD_RIGHT},
    {XINPUT_GAMEPAD_START, VK_PAD_START},
    {XINPUT_GAMEPAD_BACK, VK_PAD_BACK},
    {XINPUT_GAMEPAD_LEFT_THUMB, VK_PAD_LTHUMB_PRESS},
    {XINPUT_GAMEPAD_RIGHT_THUMB, VK_PAD_RTHUMB_PRESS},
};
#define BUTTON_COUNT ((int)(sizeof BUTTONS / sizeof BUTTONS[0]))

static void show_all(DWORD slot, const XINPUT_GAMEPAD *g)
{
    set_pad(slot, g);
    EACH(d) SEE(d, slot, g);
}

static void states(void)
{
    static const SHORT ends[] = {0, 1, -1, 32767, -32768};
    DWORD slot = attach();
    EACH(d) SEE(d, slot, &NEUTRAL);
    for (int i = 0; i <= BUTTON_COUNT; i++) {
        XINPUT_GAMEPAD g = {0};
        g.wButtons = i < BUTTON_COUNT ? BUTTONS[i].bit : GUIDE;
        show_all(slot, &g);
    }
    for (int i = 0; i < 5; i++) {
        BYTE trigger = (BYTE)ends[i]; /* 0, 1, 255, 255, 0 */
        for (int field = 0; field < 7; field++) {
            XINPUT_GAMEPAD g = {0};
            if (field == 0 || field == 6)
                g.bLeftTrigger = trigger;
            if (field == 1 || field == 6)
                g.bRightTrigger = trigger;
            if (field == 2 || field == 6)
                g.sThumbLX = ends[i];
            if (field == 3 || field == 6)
                g.sThumbLY = ends[i];
            if (field == 4 || field == 6)
                g.sThumbRX = ends[i];
            if (field == 5 || field == 6)
                g.sThumbRY = ends[i];
            show_all(slot, &g);
        }
    }
    show_all(slot, &BUSY);
}

static void packets(void)
{
    DWORD slot = attach(), last[DLLS];
    XINPUT_GAMEPAD g = BUSY;
    set_pad(slot, &g);
    EACH(d) {
        DWORD p = last[d - dlls] = SEE(d, slot, &g);
        for (int i = 0; i < 50; i++) {
            DWORD q = SEE(d, slot, &g);
            CHECK(q == p, "%s: packet %lu, then %lu with no report", d->name, p, q);
        }
    }
    set_pad(slot, &g);
    EACH(d) {
        DWORD p = SEE(d, slot, &g);
        CHECK(p == last[d - dlls], "%s: packet %lu, then %lu after the same state", d->name, last[d - dlls], p);
    }
    for (int i = 0; i < 7; i++) {
        switch (i) {
        case 0: g.wButtons ^= XINPUT_GAMEPAD_Y; break;
        case 1: g.bLeftTrigger++; break;
        case 2: g.bRightTrigger++; break;
        case 3: g.sThumbLX++; break;
        case 4: g.sThumbLY++; break;
        case 5: g.sThumbRX++; break;
        case 6: g.sThumbRY++; break;
        }
        set_pad(slot, &g);
        EACH(d) {
            DWORD p = SEE(d, slot, &g);
            CHECK(p != last[d - dlls], "%s: packet %lu still, after change %d", d->name, p, i);
            last[d - dlls] = p;
        }
    }
    set_pad(slot, &NEUTRAL);
    set_pad(slot, &g);
    EACH(d) {
        DWORD p = SEE(d, slot, &g);
        CHECK(p != last[d - dlls], "%s: packet %lu still, after a change and back", d->name, p);
    }
}

static void four(void)
{
    XINPUT_GAMEPAD g[5] = {{0}};
    XINPUT_STATE s;
    DWORD packet[DLLS][4];
    for (DWORD i = 0; i < 5; i++) {
        DWORD slot = attach();
        CHECK(slot == i, "controller %lu got slot %lu", i, slot);
        g[i].wButtons = (WORD)(1 << i);
        g[i].bLeftTrigger = (BYTE)(10 + i);
        g[i].sThumbRY = (SHORT)(-1000 * (int)i);
        set_pad(i, &g[i]);
    }
    EACH(d) {
        for (DWORD i = 0; i < 4; i++)
            packet[d - dlls][i] = SEE(d, i, &g[i]);
        DWORD r = d->get(4, &s);
        CHECK(r == ERROR_BAD_ARGUMENTS, "%s user 4: %lu", d->name, r);
    }
    g[2].sThumbLX = 5;
    set_pad(2, &g[2]);
    g[4].sThumbLX = 5;
    set_pad(4, &g[4]);
    EACH(d) for (DWORD i = 0; i < 4; i++) {
        DWORD p = SEE(d, i, &g[i]);
        CHECK((p != packet[d - dlls][i]) == (i == 2), "%s user %lu: packet %lu, then %lu, when 2 changed", d->name, i, packet[d - dlls][i], p);
    }
}

static void unplugging(void)
{
    XINPUT_STATE s;
    XINPUT_CAPABILITIES c;
    XINPUT_VIBRATION v = {0, 0};
    DWORD a = attach(), b = attach();
    set_pad(a, &BUSY);
    set_pad(b, &BUSY);
    EACH(d) {
        SEE(d, a, &BUSY);
        SEE(d, b, &BUSY);
    }
    detach(a);
    EACH(d) {
        DWORD r = d->get(a, &s);
        CHECK(r == NOT_CONNECTED, "%s: state of a removed controller: %lu", d->name, r);
        r = d->set(a, &v);
        CHECK(r == NOT_CONNECTED, "%s: rumble of a removed controller: %lu", d->name, r);
        r = d->caps(a, 0, &c);
        CHECK(r == NOT_CONNECTED, "%s: capabilities of a removed controller: %lu", d->name, r);
        SEE(d, b, &BUSY);
    }
    DWORD again = attach();
    CHECK(again == a, "back in slot %lu, not %lu", again, a);
    EACH(d) SEE(d, again, &NEUTRAL);
    set_pad(again, &BUSY);
    EACH(d) SEE(d, again, &BUSY);
}

static void capabilities(void)
{
    DWORD slot = attach();
    EACH(d) {
        for (DWORD flags = 0; flags < 2; flags++) {
            XINPUT_CAPABILITIES c;
            memset(&c, 0, sizeof c);
            DWORD r = d->caps(slot, flags, &c);
            CHECK(r == 0 && c.Type == XINPUT_DEVTYPE_GAMEPAD && c.SubType == XINPUT_DEVSUBTYPE_GAMEPAD, "%s capabilities(%lu): %lu, type %u, %u", d->name, flags, r, c.Type, c.SubType);
            CHECK(c.Gamepad.wButtons == 0xF3FF && c.Gamepad.bLeftTrigger == 0xFF && c.Gamepad.bRightTrigger == 0xFF && c.Gamepad.sThumbLX && c.Gamepad.sThumbLY && c.Gamepad.sThumbRX && c.Gamepad.sThumbRY,
                  "%s capabilities(%lu): %s", d->name, flags, text(&c.Gamepad));
        }
        XINPUT_VIBRATION v = {40000, 20000}, none = {0, 0};
        DWORD on = d->set(slot, &v);
        DWORD off = d->set(slot, &none);
        CHECK(on == 0 && off == 0, "%s rumble: %lu, %lu", d->name, on, off);

        if (d->battery) {
            XINPUT_BATTERY_INFORMATION pad = {0xCC, 0xCC}, headset = {0xCC, 0xCC};
            DWORD r = d->battery(slot, BATTERY_DEVTYPE_GAMEPAD, &pad);
            CHECK(r == 0 && pad.BatteryType == BATTERY_TYPE_WIRED && pad.BatteryLevel == BATTERY_LEVEL_FULL, "%s battery: %lu, %u, %u", d->name, r, pad.BatteryType, pad.BatteryLevel);
            r = d->battery(slot, BATTERY_DEVTYPE_HEADSET, &headset);
            CHECK(r == 0 && headset.BatteryType == 0 && headset.BatteryLevel == 0, "%s headset's battery: %lu, %u, %u", d->name, r, headset.BatteryType, headset.BatteryLevel);
        }
        if (d->ids) {
            WCHAR render[64] = L"?", capture[64] = L"?";
            UINT nr = 64, nc = 64;
            DWORD r = d->ids(slot, render, &nr, capture, &nc);
            CHECK(r == 0 && !render[0] && !capture[0] && !nr && !nc, "%s audio ids: %lu, %x, %x, lengths %u, %u", d->name, r, render[0], capture[0], nr, nc);
        }
        if (d->guids) {
            static const GUID null;
            GUID render, capture;
            memset(&render, 0xCC, sizeof render);
            memset(&capture, 0xCC, sizeof capture);
            DWORD r = d->guids(slot, &render, &capture);
            CHECK(r == 0 && !memcmp(&render, &null, sizeof null) && !memcmp(&capture, &null, sizeof null), "%s audio GUIDs: %lu, %08lx, %08lx", d->name, r, render.Data1, capture.Data1);
        }
    }
}

static void enabling(void)
{
    DWORD slot = attach();
    EACH(d) {
        XINPUT_VIBRATION v = {1, 1};
        XINPUT_GAMEPAD other = BUSY;
        if (!d->enable)
            continue;
        set_pad(slot, &BUSY);
        DWORD before = SEE(d, slot, &BUSY);
        d->enable(FALSE);
        DWORD off = SEE(d, slot, &NEUTRAL);
        CHECK(off != before, "%s: packet %lu still, when disabled", d->name, off);
        other.wButtons = XINPUT_GAMEPAD_B | GUIDE;
        set_pad(slot, &other);
        for (int i = 0; i < 3; i++) {
            DWORD p = SEE(d, slot, &NEUTRAL);
            CHECK(p == off, "%s: packet %lu, then %lu while disabled", d->name, off, p);
        }
        DWORD r = d->set(slot, &v);
        CHECK(r == 0, "%s: rumble while disabled: %lu", d->name, r);
        EACH(o) if (o != d) SEE(o, slot, &other); /* each DLL for itself */
        d->enable(TRUE);
        DWORD on = SEE(d, slot, &other);
        CHECK(on != off, "%s: packet %lu still, when enabled again", d->name, on);
        v.wLeftMotorSpeed = v.wRightMotorSpeed = 0;
        d->set(slot, &v);
    }
}

/* ---- keystrokes ------------------------------------------------------- */

#define DOWN XINPUT_KEYSTROKE_KEYDOWN
#define UP XINPUT_KEYSTROKE_KEYUP
#define REPEAT (XINPUT_KEYSTROKE_KEYDOWN | XINPUT_KEYSTROKE_REPEAT)

/* The next keystroke. A machine that stalls for 400 ms sees a held key's
   repeats here, which these checks are not about. */
static DWORD next(struct dll *d, DWORD user, XINPUT_KEYSTROKE *k)
{
    DWORD r;
    do {
        memset(k, 0xCC, sizeof *k);
        r = d->key(user, 0, k);
    } while (r == 0 && k->Flags == REPEAT && now_ms() - changed > 380);
    return r;
}

#define KEY(d, user, vk, flags, from) key(__LINE__, d, user, vk, flags, from)
static void key(int line, struct dll *d, DWORD user, WORD vk, WORD flags, DWORD from)
{
    XINPUT_KEYSTROKE k;
    DWORD r = next(d, user, &k);
    if (r != 0 || k.VirtualKey != vk || k.Flags != flags || k.UserIndex != from || k.Unicode || k.HidCode)
        failed(line, "%s key(%lu): %lu, %04x flags %x user %u (%x, %x), not %04x flags %x user %lu", d->name, user, r, k.VirtualKey, k.Flags, k.UserIndex, k.Unicode, k.HidCode, vk, flags, from);
}

#define NO_KEY(d, user) no_key(__LINE__, d, user)
static void no_key(int line, struct dll *d, DWORD user)
{
    XINPUT_KEYSTROKE k;
    DWORD r = next(d, user, &k);
    if (r != ERROR_EMPTY)
        failed(line, "%s key(%lu): %lu, %04x flags %x user %u, not empty", d->name, user, r, k.VirtualKey, k.Flags, k.UserIndex);
}

/* Takes what earlier checks left. */
static void drain(struct dll *d)
{
    XINPUT_KEYSTROKE k;
    for (int i = 0; i < 100 && d->key(XUSER_INDEX_ANY, 0, &k) == 0; i++)
        ;
}

static void keystrokes(void)
{
    DWORD u = attach();
    EACH_KEYS(d) {
        XINPUT_GAMEPAD g = {0};
        set_pad(u, &NEUTRAL);
        drain(d);
        NO_KEY(d, u);
        NO_KEY(d, XUSER_INDEX_ANY);
        for (int i = 0; i < BUTTON_COUNT; i++) {
            buttons(u, BUTTONS[i].bit);
            KEY(d, u, BUTTONS[i].vk, DOWN, u);
            NO_KEY(d, u);
            buttons(u, 0);
            KEY(d, u, BUTTONS[i].vk, UP, u);
            NO_KEY(d, u);
        }
        buttons(u, GUIDE); /* has no key */
        NO_KEY(d, u);

        /* A trigger is down above 30. */
        for (int right = 0; right < 2; right++) {
            static const struct {
                BYTE value;
                WORD flags;
            } steps[] = {{30, 0}, {31, DOWN}, {255, 0}, {31, 0}, {30, UP}, {0, 0}};
            WORD vk = right ? VK_PAD_RTRIGGER : VK_PAD_LTRIGGER;
            for (int i = 0; i < 6; i++) {
                XINPUT_GAMEPAD t = {0};
                *(right ? &t.bRightTrigger : &t.bLeftTrigger) = steps[i].value;
                set_pad(u, &t);
                if (steps[i].flags)
                    KEY(d, u, vk, steps[i].flags, u);
                NO_KEY(d, u);
            }
        }

        /* Several at once: the releases, then the presses, by key code. */
        buttons(u, XINPUT_GAMEPAD_START | XINPUT_GAMEPAD_B | XINPUT_GAMEPAD_A);
        KEY(d, u, VK_PAD_A, DOWN, u);
        KEY(d, u, VK_PAD_B, DOWN, u);
        KEY(d, u, VK_PAD_START, DOWN, u);
        NO_KEY(d, u);
        g.wButtons = XINPUT_GAMEPAD_DPAD_UP | XINPUT_GAMEPAD_X | XINPUT_GAMEPAD_B;
        g.bLeftTrigger = 255;
        g.sThumbRX = 32767;
        set_pad(u, &g);
        KEY(d, u, VK_PAD_A, UP, u);
        KEY(d, u, VK_PAD_START, UP, u);
        KEY(d, u, VK_PAD_X, DOWN, u);
        KEY(d, u, VK_PAD_LTRIGGER, DOWN, u);
        KEY(d, u, VK_PAD_DPAD_UP, DOWN, u);
        KEY(d, u, VK_PAD_RTHUMB_RIGHT, DOWN, u);
        NO_KEY(d, u);
        set_pad(u, &NEUTRAL);
        KEY(d, u, VK_PAD_B, UP, u);
        KEY(d, u, VK_PAD_X, UP, u);
        KEY(d, u, VK_PAD_LTRIGGER, UP, u);
        KEY(d, u, VK_PAD_DPAD_UP, UP, u);
        KEY(d, u, VK_PAD_RTHUMB_RIGHT, UP, u);
        NO_KEY(d, u);
    }
}

static void stick(DWORD slot, int right, double x, double y)
{
    XINPUT_GAMEPAD g = {0};
    *(right ? &g.sThumbRX : &g.sThumbLX) = (SHORT)x;
    *(right ? &g.sThumbRY : &g.sThumbLY) = (SHORT)y;
    set_pad(slot, &g);
}

static void sticks(void)
{
    /* Counter-clockwise from the right; the right stick's are 0x10 on. */
    static const WORD ways[8] = {VK_PAD_LTHUMB_RIGHT, VK_PAD_LTHUMB_UPRIGHT, VK_PAD_LTHUMB_UP, VK_PAD_LTHUMB_UPLEFT, VK_PAD_LTHUMB_LEFT, VK_PAD_LTHUMB_DOWNLEFT, VK_PAD_LTHUMB_DOWN, VK_PAD_LTHUMB_DOWNRIGHT};
    const double degree = 3.14159265358979 / 180;
    DWORD u = attach();
    EACH_KEYS(d) for (int right = 0; right < 2; right++) {
        WORD side = right ? VK_PAD_RTHUMB_UP - VK_PAD_LTHUMB_UP : 0;
        double dead = right ? XINPUT_GAMEPAD_RIGHT_THUMB_DEADZONE : XINPUT_GAMEPAD_LEFT_THUMB_DEADZONE;
        set_pad(u, &NEUTRAL);
        drain(d);
        /* The dead zone is round: as far on the diagonals. */
        for (int way = 0; way < 8; way++) {
            double x = cos(way * 45 * degree), y = sin(way * 45 * degree);
            stick(u, right, x * (dead - 60), y * (dead - 60));
            NO_KEY(d, u);
            stick(u, right, x * (dead + 60), y * (dead + 60));
            KEY(d, u, ways[way] + side, DOWN, u);
            stick(u, right, x * (dead - 60), y * (dead - 60));
            KEY(d, u, ways[way] + side, UP, u);
            NO_KEY(d, u);
        }
        /* Round once: each direction is 45 degrees wide. */
        for (int way = 0; way < 8; way++)
            for (int off = -20; off <= 20; off += 20) {
                double angle = (way * 45 + off) * degree;
                stick(u, right, 30000 * cos(angle), 30000 * sin(angle));
                if (off == -20) {
                    if (way)
                        KEY(d, u, ways[way - 1] + side, UP, u);
                    KEY(d, u, ways[way] + side, DOWN, u);
                }
                NO_KEY(d, u);
            }
        stick(u, right, -32768, -32768);
        KEY(d, u, VK_PAD_LTHUMB_DOWNRIGHT + side, UP, u);
        KEY(d, u, VK_PAD_LTHUMB_DOWNLEFT + side, DOWN, u);
        set_pad(u, &NEUTRAL);
        KEY(d, u, VK_PAD_LTHUMB_DOWNLEFT + side, UP, u);
        NO_KEY(d, u);
    }
}

/* A held key repeats after 400 ms and then every 100 ms, the last one
   pressed only. Both DLLs are watched at the same time. */
static void repeats(void)
{
    struct {
        double first, last; /* before the press, after the last keystroke */
        int count;          /* repeats so far; 99: done */
    } w[DLLS] = {{0}};
    XINPUT_KEYSTROKE k;
    DWORD u = attach();
    int watching = 0;
    EACH_KEYS(d) drain(d);
    buttons(u, XINPUT_GAMEPAD_B);
    EACH_KEYS(d) KEY(d, u, VK_PAD_B, DOWN, u);
    buttons(u, XINPUT_GAMEPAD_B | XINPUT_GAMEPAD_A);
    EACH_KEYS(d) {
        w[d - dlls].first = now_ms();
        KEY(d, u, VK_PAD_A, DOWN, u);
        w[d - dlls].last = now_ms();
        watching++;
    }
    while (watching) {
        Sleep(5);
        EACH_KEYS(d) {
            int i = (int)(d - dlls), n = w[i].count;
            if (n == 99)
                continue;
            double began = now_ms();
            DWORD r = d->key(u, 0, &k);
            double ended = now_ms();
            if (r == 0) {
                CHECK(k.VirtualKey == VK_PAD_A && k.Flags == REPEAT && k.UserIndex == u && !k.Unicode && !k.HidCode, "%s repeat %d: %04x flags %x user %u", d->name, n, k.VirtualKey, k.Flags, k.UserIndex);
                CHECK(ended - w[i].first >= 380 + 100 * n, "%s repeat %d after only %.0f ms", d->name, n, ended - w[i].first);
                w[i].last = ended;
                w[i].count = n + 1;
            } else {
                double due = n ? 100 : 400;
                CHECK(r == ERROR_EMPTY, "%s repeat %d: %lu", d->name, n, r);
                CHECK(began - w[i].last < due + 60, "%s: no repeat %d for %.0f ms", d->name, n, began - w[i].last);
                if (r != ERROR_EMPTY || began - w[i].last >= due + 60)
                    w[i].count = 4;
            }
            if (w[i].count == 4) {
                w[i].count = 99;
                watching--;
            }
        }
    }
    buttons(u, 0);
    EACH_KEYS(d) {
        KEY(d, u, VK_PAD_A, UP, u);
        KEY(d, u, VK_PAD_B, UP, u);
    }
    Sleep(450);
    EACH_KEYS(d) {
        DWORD r = d->key(u, 0, &k);
        CHECK(r == ERROR_EMPTY, "%s: %lu, %04x flags %x after the release", d->name, r, k.VirtualKey, k.Flags);
    }
}

static void any_user(void)
{
    EACH_KEYS(d) {
        XINPUT_KEYSTROKE k;
        DWORD a = attach(), b = attach();
        drain(d);
        buttons(b, XINPUT_GAMEPAD_A);
        KEY(d, XUSER_INDEX_ANY, VK_PAD_A, DOWN, b);
        NO_KEY(d, XUSER_INDEX_ANY);
        buttons(a, XINPUT_GAMEPAD_B);
        KEY(d, XUSER_INDEX_ANY, VK_PAD_B, DOWN, a);
        NO_KEY(d, XUSER_INDEX_ANY);

        /* Both released: one keystroke of each, in either order. */
        buttons(a, 0);
        buttons(b, 0);
        int seen = 0;
        for (int i = 0; i < 2; i++) {
            DWORD r = next(d, XUSER_INDEX_ANY, &k);
            if (r == 0 && k.Flags == UP && k.UserIndex == a && k.VirtualKey == VK_PAD_B)
                seen |= 1;
            else if (r == 0 && k.Flags == UP && k.UserIndex == b && k.VirtualKey == VK_PAD_A)
                seen |= 2;
            else
                CHECK(0, "%s: %lu, %04x flags %x user %u of two released", d->name, r, k.VirtualKey, k.Flags, k.UserIndex);
        }
        CHECK(seen == 3, "%s: released %x of 3", d->name, seen);
        NO_KEY(d, XUSER_INDEX_ANY);

        /* Unplugged with a key down. The user's own call: 1_4 says that it
           is not connected, 1_3 succeeds and writes the user only. */
        buttons(b, XINPUT_GAMEPAD_Y);
        KEY(d, b, VK_PAD_Y, DOWN, b);
        detach(b);
        memset(&k, 0xCC, sizeof k);
        DWORD r = d->key(b, 0, &k);
        if (d == &dlls[0])
            CHECK(r == NOT_CONNECTED, "%s: key of a removed controller: %lu", d->name, r);
        else
            CHECK(r == 0 && k.UserIndex == b && k.VirtualKey == 0xCCCC && k.Unicode == 0xCCCC && k.Flags == 0xCCCC && k.HidCode == 0xCC, "%s: key of a removed controller: %lu, %04x flags %x user %u", d->name, r, k.VirtualKey, k.Flags, k.UserIndex);
        KEY(d, XUSER_INDEX_ANY, VK_PAD_Y, UP, b);
        NO_KEY(d, XUSER_INDEX_ANY);
        NO_KEY(d, a);
        detach(a);
    }
}

/* The fastest of five rounds of 2000 calls. */
static void poll_metric(void)
{
    XINPUT_STATE s;
    double best = 1e12;
    DWORD slot = attach();
    set_pad(slot, &BUSY);
    for (int round = 0; round < 5; round++) {
        double t = now_ms();
        for (int i = 0; i < 2000; i++)
            dlls[0].get(slot, &s);
        t = (now_ms() - t) * 1e6 / 2000;
        if (t < best)
            best = t;
    }
    printf("OPOS-METRIC xinput_poll ns=%.0f\n", best);
}

int main(void)
{
    static const struct {
        const char *name;
        void (*run)(void);
    } sections[] = {
        {"states", states},
        {"packets", packets},
        {"four controllers and a fifth", four},
        {"unplugging", unplugging},
        {"capabilities, rumble, battery and audio", capabilities},
        {"XInputEnable", enabling},
        {"keystrokes", keystrokes},
        {"sticks", sticks},
        {"repeats", repeats},
        {"any user", any_user},
        {"polling", poll_metric},
    };
    HMODULE nt = GetModuleHandleA("ntdll.dll");
    nt_create = (void *)GetProcAddress(nt, "NtCreateFile");
    nt_control = (void *)GetProcAddress(nt, "NtDeviceIoControlFile");
    nt_close = (void *)GetProcAddress(nt, "NtClose");

    LONG s = open_device();
    int run = s >= 0;
    if (!run && on_opos())
        CHECK(0, "\\Device\\Pads cannot be opened: %08lx", s);
    if (run) {
        load();
        CHECK(present() == 0, "controllers are there already: %lx", present());
        run = !failures;
    }
    for (int i = 0; i < (int)(sizeof sections / sizeof sections[0]); i++) {
        printf("%s\n", sections[i].name);
        if (!run)
            continue;
        sections[i].run();
        detach_all();
        fflush(stdout);
        if (refused)
            run = 0;
    }
    if (failures > 40)
        printf("%d checks failed\n", failures);
    if (s >= 0)
        nt_close(device);
    return failures != 0;
}
