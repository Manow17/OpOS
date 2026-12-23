/* USB controllers through winmm's joystick functions. The test harness
   plays them (harness.h), the models given as arguments, whose sticks have
   16 bits: joyGetPosEx must show each axis, both triggers, the hat's eight
   directions and the ten buttons exactly, one after the other, and that the
   controller was unplugged and plugged back. (mmjoypad.c has the rest of
   these functions, with a controller of its own.)
   Runs in the controllers' step (`cargo xtask pads`), in OpOS only. */
// libs: winmm
#include "harness.h"
#include <mmsystem.h>

#define COUNT(a) (int)(sizeof(a) / sizeof(a[0]))

static const char *model;
static UINT id; /* the joystick's */
static int failures;

static void fail(const char *what, unsigned long code)
{
    if (++failures <= 20)
        printf("%s: %s (%lu)\n", model, what, code);
}

static MMRESULT look(JOYINFOEX *j)
{
    memset(j, 0, sizeof *j);
    j->dwSize = sizeof *j;
    j->dwFlags = JOY_RETURNALL;
    return joyGetPosEx(id, j);
}

static int connected(void)
{
    JOYINFOEX j;
    for (id = 0; id < joyGetNumDevs(); id++)
        if (look(&j) == JOYERR_NOERROR)
            return 1;
    return 0;
}

/* X, Y, Z, R, U, the hat, the buttons. */
typedef struct {
    DWORD x, y, z, r, u, pov, buttons;
} SEEN;
static const SEEN REST = {32768, 32767, 32768, 32767, 32768, JOY_POVCENTERED, 0};

/* Moves the controller from rest by `move` and waits until that shows. */
static void expect(const char *move, SEEN want)
{
    char spec[120], what[300];
    JOYINFOEX j;
    SEEN s;
    MMRESULT r;
    ULONGLONG end = GetTickCount64() + (failures ? 1000 : PATIENCE);
    snprintf(spec, sizeof spec, "pad0:neutral %s", move);
    ask(spec);
    do {
        r = look(&j);
        s.x = j.dwXpos, s.y = j.dwYpos, s.z = j.dwZpos, s.r = j.dwRpos, s.u = j.dwUpos, s.pov = j.dwPOV, s.buttons = j.dwButtons;
        if (r == JOYERR_NOERROR && !memcmp(&s, &want, sizeof s))
            return;
        Sleep(1);
    } while (GetTickCount64() < end);
    snprintf(what, sizeof what, "after %s: %lu %lu %lu %lu %lu pov %lu buttons %lx, not %lu %lu %lu %lu %lu pov %lu buttons %lx", spec, s.x, s.y, s.z, s.r, s.u, s.pov, s.buttons, want.x,
             want.y, want.z, want.r, want.u, want.pov, want.buttons);
    fail(what, r);
}

static void play(void)
{
    static const int sticks[] = {32767, -32768, 12345, -1};
    static const char *const hats[] = {"pad0:up:down", "pad0:up:down pad0:right:down", "pad0:right:down", "pad0:down:down pad0:right:down", "pad0:down:down", "pad0:down:down pad0:left:down",
                                       "pad0:left:down", "pad0:up:down pad0:left:down"};
    static const char *const buttons[] = {"a", "b", "x", "y", "lb", "rb", "back", "start", "ls", "rs"};
    char move[60];
    for (int i = 0; i < 4 * COUNT(sticks); i++) {
        static const char *const names[] = {"lx", "ly", "rx", "ry"};
        int v = sticks[i % COUNT(sticks)];
        SEEN want = REST;
        DWORD *const axes[] = {&want.x, &want.y, &want.u, &want.r};
        int a = i / COUNT(sticks);
        *axes[a] = (DWORD)(a & 1 ? 32767 - v : v + 32768); /* down grows */
        snprintf(move, sizeof move, "pad0:%s:%d", names[a], v);
        expect(move, want);
    }
    for (int i = 0; i < 2; i++) {
        SEEN want = REST;
        want.z = i ? 128 : 65408; /* one axis for both, the left one up */
        expect(i ? "pad0:rt:255" : "pad0:lt:255", want);
    }
    for (int i = 0; i < COUNT(hats); i++) {
        SEEN want = REST;
        want.pov = i * 4500;
        expect(hats[i], want);
    }
    for (int i = 0; i < COUNT(buttons); i++) {
        SEEN want = REST;
        want.buttons = 1u << i;
        snprintf(move, sizeof move, "pad0:%s:down", buttons[i]);
        expect(move, want);
    }
    expect("", REST);
}

static void unplug(void)
{
    JOYINFOEX j;
    MMRESULT r;
    ULONGLONG end = GetTickCount64() + PATIENCE;
    ask("pad0:a:down pad0:unplug");
    while ((r = look(&j)) == JOYERR_NOERROR && GetTickCount64() < end)
        Sleep(5);
    if (r != JOYERR_PARMS)
        fail("joyGetPosEx without it", r);
}

int main(int argc, char **argv)
{
    for (int i = 1; i < argc; i++) {
        SEEN b = REST;
        JOYCAPSA caps;
        model = argv[i];
        if (!plug_in(model, connected)) {
            fail("it did not come", 0);
            break;
        }
        MMRESULT r = joyGetDevCapsA(id, &caps, sizeof caps);
        if (r != JOYERR_NOERROR || caps.wNumButtons != 10 || caps.wNumAxes != 5)
            fail("joyGetDevCaps", r);
        play();
        unplug();
        if (!plug_in(model, connected)) {
            fail("it did not come back", 0);
            break;
        }
        expect("", REST);
        b.buttons = JOY_BUTTON2;
        expect("pad0:b:down", b);
        unplug();
        printf("joyusb: %s, %d failures so far\n", model, failures);
    }
    printf("joyusb: done, %d models, %d failures\n", argc - 1, failures);
    return failures != 0 || argc < 2;
}
