/* A controller that the program plays itself, through \Device\Pads
   (win/abi/src/pads.rs, INJECT). For programs that say `// opos only:`;
   padinject.c tests the device itself. */
#include <windows.h>
#include <string.h>

#define PAD_NONE 0xFFFFFFFFu

typedef struct {
    ULONGLONG time;
    UINT reports, instance, packet; /* the kernel fills these in */
    WORD buttons; /* XINPUT_GAMEPAD_* */
    BYTE left_trigger, right_trigger;
    SHORT left_x, left_y, right_x, right_y;
} PADSTATE;

typedef struct {
    UINT kind, instance;
    WORD vendor, product, version, subtype;
    UINT flags, report, descriptor, reserved;
    WCHAR name[64];
} PADINFO;
typedef struct { UINT serial, present; PADINFO pads[8]; } PADLIST;

typedef LONG (NTAPI *PADCONTROL)(HANDLE, HANDLE, void *, void *, void *, ULONG, const void *, ULONG, void *, ULONG);
static PADCONTROL pad_control;
static HANDLE pad_device;

static LONG pad_call(UINT function, const void *in, ULONG in_len, void *out, ULONG out_len)
{
    ULONG_PTR iosb[2] = {0, 0};
    return pad_control(pad_device, NULL, NULL, NULL, iosb, 0x80020003u | function << 2, in, in_len, out, out_len);
}

static int pad_open(void)
{
    typedef LONG (NTAPI *CREATE)(HANDLE *, ACCESS_MASK, const void *, void *, void *, ULONG, ULONG, ULONG, ULONG, void *, ULONG);
    static const WCHAR path[] = L"\\Device\\Pads";
    HMODULE ntdll = GetModuleHandleA("ntdll.dll");
    CREATE create = (CREATE)(void *)GetProcAddress(ntdll, "NtCreateFile");
    struct { USHORT length, maximum; const WCHAR *buffer; } name = {sizeof path - sizeof *path, sizeof path - sizeof *path, NULL};
    struct { ULONG length; HANDLE root; const void *name; ULONG attributes; void *security, *qos; } a = {sizeof a, NULL, NULL, 0x40, NULL, NULL};
    ULONG_PTR iosb[2];
    name.buffer = path;
    a.name = &name;
    pad_control = (PADCONTROL)(void *)GetProcAddress(ntdll, "NtDeviceIoControlFile");
    return create(&pad_device, GENERIC_READ | GENERIC_WRITE | SYNCHRONIZE, &a, iosb, NULL, 0, 3, 1, 0, NULL, 0) >= 0;
}

static LONG pad_inject(UINT slot, UINT what, const PADSTATE *state)
{
    struct { UINT slot, what; PADSTATE state; } i;
    memset(&i, 0, sizeof i);
    i.slot = slot;
    i.what = what;
    if (state)
        i.state = *state;
    return pad_call(6, &i, sizeof i, NULL, 0);
}

static int pad_move(UINT slot, const PADSTATE *state) { return pad_inject(slot, 0, state) >= 0; }
static int pad_detach(UINT slot) { return pad_inject(slot, 2, NULL) >= 0; }

/* Attaches a controller: its slot, or PAD_NONE. */
static UINT pad_attach(void)
{
    static PADLIST before, after;
    UINT slot;
    if (pad_call(1, NULL, 0, &before, sizeof before) < 0 || pad_inject(PAD_NONE, 1, NULL) < 0 || pad_call(1, NULL, 0, &after, sizeof after) < 0)
        return PAD_NONE;
    for (slot = 0; slot < 8; slot++)
        if ((after.present & ~before.present) >> slot & 1)
            return slot;
    return PAD_NONE;
}
