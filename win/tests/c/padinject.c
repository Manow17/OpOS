/* The controllers' device, \Device\Pads (win/abi/src/pads.rs), with a
   controller this program plays itself (INJECT): attached, listed, moved,
   waited for, its report read, its waits cancelled, unplugged, and the errors on the way.

   Windows has no such device, and what a program prints here must be what
   it prints there. So the steps' texts are a list: on Windows all of them
   are printed as they stand, elsewhere each is printed once it was done
   and found right. "Windows" is a system whose iphlpapi.dll lacks OpOS's
   own export OpOSConfigureInterface; an OpOS without the device fails at
   the first step. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

typedef LONG NTSTATUS_;
typedef struct { USHORT length, maximum; const WCHAR *buffer; } NAME;
typedef struct { ULONG length; HANDLE root; const NAME *name; ULONG attributes; void *security, *qos; } ATTRIBUTES;
typedef struct { ULONG_PTR status, information; } IOSB;
typedef NTSTATUS_ (NTAPI *CREATE)(HANDLE *, ACCESS_MASK, const ATTRIBUTES *, IOSB *, void *, ULONG, ULONG, ULONG, ULONG, void *, ULONG);
typedef NTSTATUS_ (NTAPI *CONTROL)(HANDLE, HANDLE, void *, void *, IOSB *, ULONG, const void *, ULONG, void *, ULONG);

#define CODE(f) ((0x8002u << 16) | ((f) << 2) | 3)
#define LIST CODE(1)
#define STATE CODE(2)
#define REPORT CODE(3)
#define RUMBLE CODE(4)
#define WAIT CODE(5)
#define INJECT CODE(6)
#define CANCEL CODE(7)
#define SLOTS 8
#define ANY 0xFFFFFFFFu
#define INJECTED 4

typedef struct {
    UINT kind, instance;
    WORD vendor, product, version, subtype;
    UINT flags, report, descriptor, reserved;
    WCHAR name[64];
} PAD;
typedef struct { UINT serial, present; PAD pads[SLOTS]; } PADS;
typedef struct {
    ULONGLONG time;
    UINT reports, instance, packet;
    WORD buttons;
    BYTE left_trigger, right_trigger;
    SHORT left_x, left_y, right_x, right_y;
} PADSTATE;
typedef struct { UINT slot, what; } REQUEST;
typedef struct { UINT slot; WORD low, high; } MOTORS;
typedef struct { UINT serial, slot, reports, timeout; } WAITPADS;
typedef struct { UINT serial, reports; } NOW;
typedef struct { UINT slot, what; PADSTATE state; } INJECTION;

/* INJECT's `what`. */
enum { MOVE, ATTACH, DETACH };

#define INVALID_PARAMETER_ ((LONG)0xC000000D)
#define NOT_CONNECTED ((LONG)0xC000009D)
#define LENGTH_MISMATCH ((LONG)0xC0000004)
#define CANCELLED_ ((LONG)0xC0000120)

static const char *const steps[] = {
    "the device opens",
    "the controllers are listed",
    "a controller is attached",
    "it is in the list, in a slot that was empty",
    "the list's serial moved",
    "it is at rest, and its state names the controller",
    "it is moved",
    "its state is what it was given",
    "its packet and its reports moved",
    "a wait for older reports returns at once",
    "a wait for the next report lasts its time",
    "the same state again is a report, but no new packet",
    "a wait sees the report of another thread",
    "its report has its longest report's length and its buttons",
    "it has no report descriptor",
    "its motors turn",
    "slot 8 is refused",
    "a short buffer is refused",
    "it is detached",
    "it is not in the list, whose serial moved",
    "a wait for the old serial returns at once",
    "its slot has no state",
    "it is not detached twice",
    "a wait is cancelled by another thread",
    "so is every later one",
};
#define STEPS (int)(sizeof steps / sizeof steps[0])

static int next;
static HANDLE device;
static CONTROL control;
static IOSB iosb;

/* The next step went well or not; `status` helps to see why not. */
static void step(int well, LONG status)
{
    if (well)
        printf("ok: %s\n", steps[next]);
    else
        printf("FAILED: %s (status %#lx)\n", steps[next], (unsigned long)status);
    fflush(stdout);
    next++;
}

static LONG call(ULONG code, const void *in, ULONG in_len, void *out, ULONG out_len)
{
    IOSB io = {0, 0};
    LONG s = control(device, NULL, NULL, NULL, &io, code, in, in_len, out, out_len);
    iosb = io;
    return s;
}

static LONG inject(UINT slot, UINT what, const PADSTATE *state)
{
    INJECTION i;
    memset(&i, 0, sizeof i);
    i.slot = slot;
    i.what = what;
    if (state)
        i.state = *state;
    return call(INJECT, &i, sizeof i, NULL, 0);
}

static LONG wait(UINT serial, UINT slot, UINT reports, UINT timeout, NOW *now)
{
    WAITPADS w;
    w.serial = serial;
    w.slot = slot;
    w.reports = reports;
    w.timeout = timeout;
    memset(now, 0, sizeof *now);
    return call(WAIT, &w, sizeof w, now, sizeof *now);
}

/* Whether two states show the same, whenever they came. */
static int same(const PADSTATE *a, const PADSTATE *b)
{
    return a->buttons == b->buttons && a->left_trigger == b->left_trigger && a->right_trigger == b->right_trigger && a->left_x == b->left_x &&
           a->left_y == b->left_y && a->right_x == b->right_x && a->right_y == b->right_y;
}

/* A move from another thread, while the main one waits. */
static struct { UINT slot; PADSTATE state; LONG status; } later;

static DWORD WINAPI move_later(void *unused)
{
    INJECTION i;
    IOSB io;
    (void)unused;
    memset(&i, 0, sizeof i);
    i.slot = later.slot;
    i.what = MOVE;
    i.state = later.state;
    Sleep(100);
    later.status = control(device, NULL, NULL, NULL, &io, INJECT, &i, sizeof i, NULL, 0);
    return 0;
}

static DWORD WINAPI cancel_later(void *unused)
{
    IOSB io;
    (void)unused;
    Sleep(100);
    control(device, NULL, NULL, NULL, &io, CANCEL, NULL, 0, NULL, 0);
    return 0;
}

static LONG open_device(void)
{
    static const WCHAR path[] = L"\\Device\\Pads";
    CREATE create = (CREATE)(void *)GetProcAddress(GetModuleHandleA("ntdll.dll"), "NtCreateFile");
    NAME name;
    ATTRIBUTES a;
    name.length = name.maximum = sizeof path - sizeof *path;
    name.buffer = path;
    memset(&a, 0, sizeof a);
    a.length = sizeof a;
    a.name = &name;
    a.attributes = 0x40; /* OBJ_CASE_INSENSITIVE */
    control = (CONTROL)(void *)GetProcAddress(GetModuleHandleA("ntdll.dll"), "NtDeviceIoControlFile");
    /* Shared, FILE_OPEN. */
    return create(&device, GENERIC_READ | GENERIC_WRITE | SYNCHRONIZE, &a, &iosb, NULL, 0, 3, 1, 0, NULL, 0);
}

static int real_windows(void)
{
    HMODULE h = LoadLibraryA("iphlpapi.dll");
    return h && !GetProcAddress(h, "OpOSConfigureInterface");
}

int main(void)
{
    static PADS before, pads;
    PADSTATE rest, want, got;
    NOW now;
    REQUEST q;
    MOTORS m;
    BYTE bytes[64];
    WORD buttons = 0;
    HANDLE thread;
    ULONGLONG start, took;
    UINT slot, packet, reports;
    LONG s = open_device();

    if (s < 0 && real_windows()) {
        while (next < STEPS)
            step(1, 0);
        return 0;
    }
    step(s >= 0, s);
    if (s < 0)
        return 1;

    s = call(LIST, NULL, 0, &before, sizeof before);
    step(s >= 0 && iosb.information == sizeof before, s);
    s = inject(ANY, ATTACH, NULL);
    step(s >= 0, s);
    s = call(LIST, NULL, 0, &pads, sizeof pads);
    for (slot = 0; slot < SLOTS && !((pads.present & ~before.present) >> slot & 1); slot++)
        ;
    step(s >= 0 && slot < SLOTS && pads.pads[slot].kind == INJECTED, s);
    if (slot == SLOTS)
        return 1;
    step(pads.serial != before.serial, 0);

    memset(&rest, 0, sizeof rest);
    s = call(STATE, &slot, sizeof slot, &got, sizeof got);
    step(s >= 0 && iosb.information == sizeof got && same(&got, &rest) && got.instance == pads.pads[slot].instance, s);
    packet = got.packet;
    reports = got.reports;
    want = rest;
    want.buttons = 0x1001; /* A and up */
    want.left_trigger = 200;
    want.left_x = -32768;
    want.right_y = 32767;
    s = inject(slot, MOVE, &want);
    step(s >= 0, s);
    s = call(STATE, &slot, sizeof slot, &got, sizeof got);
    step(s >= 0 && same(&got, &want), s);
    step(got.packet != packet && got.reports != reports, 0);

    s = wait(pads.serial, slot, reports, 10000, &now);
    step(s >= 0 && now.serial == pads.serial && now.reports == got.reports, s);
    packet = got.packet;
    reports = got.reports;
    start = GetTickCount64();
    s = wait(pads.serial, slot, reports, 200, &now);
    took = GetTickCount64() - start;
    /* (The tick count may lag by a tick of 16 ms.) */
    step(s >= 0 && now.serial == pads.serial && now.reports == reports && took >= 180, s);
    s = inject(slot, MOVE, &want);
    if (s >= 0)
        s = call(STATE, &slot, sizeof slot, &got, sizeof got);
    step(s >= 0 && got.packet == packet && got.reports != reports, s);
    reports = got.reports;
    want.buttons = 0x2000; /* B */
    later.slot = slot;
    later.state = want;
    thread = CreateThread(NULL, 0, move_later, NULL, 0, NULL);
    s = wait(pads.serial, slot, reports, 10000, &now);
    WaitForSingleObject(thread, INFINITE);
    CloseHandle(thread);
    step(s >= 0 && later.status >= 0 && now.reports != reports, s);

    q.slot = slot;
    q.what = 0;
    s = call(REPORT, &q, sizeof q, bytes, sizeof bytes);
    memcpy(&buttons, bytes, sizeof buttons);
    step(s >= 0 && iosb.information == pads.pads[slot].report && buttons == 0x2000, s);
    q.what = 1;
    s = call(REPORT, &q, sizeof q, bytes, sizeof bytes);
    step(s >= 0 && iosb.information == 0 && pads.pads[slot].descriptor == 0, s);
    m.slot = slot;
    m.low = m.high = 0x8000;
    s = call(RUMBLE, &m, sizeof m, NULL, 0);
    step(s >= 0, s);

    m.slot = SLOTS;
    s = call(STATE, &m.slot, sizeof m.slot, &got, sizeof got);
    step(s == INVALID_PARAMETER_, s);
    s = call(STATE, &slot, sizeof slot, &got, sizeof got - 1);
    step(s == LENGTH_MISMATCH, s);

    s = inject(slot, DETACH, NULL);
    step(s >= 0, s);
    before = pads;
    s = call(LIST, NULL, 0, &pads, sizeof pads);
    step(s >= 0 && !(pads.present >> slot & 1) && pads.serial != before.serial, s);
    s = wait(before.serial, ANY, 0, 10000, &now);
    step(s >= 0 && now.serial == pads.serial, s);
    s = call(STATE, &slot, sizeof slot, &got, sizeof got);
    step(s == NOT_CONNECTED, s);
    s = inject(slot, DETACH, NULL);
    step(s == NOT_CONNECTED, s);

    thread = CreateThread(NULL, 0, cancel_later, NULL, 0, NULL);
    s = wait(pads.serial, ANY, 0, 10000, &now);
    WaitForSingleObject(thread, INFINITE);
    CloseHandle(thread);
    step(s == CANCELLED_, s);
    s = wait(pads.serial, ANY, 0, 10000, &now);
    step(s == CANCELLED_, s);
    CloseHandle(device);
    return 0;
}
