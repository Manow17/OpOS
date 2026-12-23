/* What the programs that play through winmm share: the seeded samples the
   harness makes again on its side, and the question whether this OpOS can
   be heard at all. */
#include <windows.h>
#include <mmsystem.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/* The samples of the exact tests: opos-audio's `noise`. */
static void noise(unsigned long long seed, short *out, size_t count)
{
    unsigned long long x = seed;
    size_t i;
    for (i = 0; i < count; i++) {
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        out[i] = (short)((x * 0x2545F4914F6CDD1DULL) >> 48);
    }
}

typedef struct { USHORT length, maximum; const WCHAR *buffer; } NameString;
typedef struct { ULONG length; HANDLE root; NameString *name; ULONG attributes; void *security, *qos; } ObjectName;
typedef LONG (WINAPI *CreateFileCall)(HANDLE *, ULONG, ObjectName *, ULONG_PTR *, void *, ULONG, ULONG, ULONG, ULONG, void *, ULONG);
typedef LONG (WINAPI *ControlCall)(HANDLE, HANDLE, void *, void *, ULONG_PTR *, ULONG, void *, ULONG, void *, ULONG);

/* The outputs the kernel's audio devices have (opos_winabi::audio). */
#define AUDIO_OUTPUTS 0x80010007u
struct outputs {
    ULONG serial, count;
    struct { ULONG id, kind, rest[6]; WCHAR name[64]; } output[8];
};

/* Tells the harness that nothing can be heard yet and ends the program,
   when the kernel has no audio devices or only the null card. */
static void wait_for_sound(void)
{
    static const WCHAR path[] = L"\\Device\\Audio\\Control";
    HMODULE ntdll = GetModuleHandleA("ntdll.dll");
    CreateFileCall create = (CreateFileCall)(void *)GetProcAddress(ntdll, "NtCreateFile");
    ControlCall control = (ControlCall)(void *)GetProcAddress(ntdll, "NtDeviceIoControlFile");
    NameString name = { sizeof path - 2, sizeof path, path };
    ObjectName object = { sizeof object, NULL, &name, 0x40, NULL, NULL };
    ULONG_PTR block[2];
    static struct outputs found;
    HANDLE h;
    ULONG i;
    LONG status = create(&h, 0xC0100000u, &object, block, NULL, 0, 3, 1, 0, NULL, 0);
    if (status < 0) {
        printf("OPOS-WAITS: the kernel's audio devices (NtCreateFile gives 0x%08lX)\n", (unsigned long)status);
        exit(0);
    }
    status = control(h, NULL, NULL, NULL, block, AUDIO_OUTPUTS, NULL, 0, &found, sizeof found);
    CloseHandle(h);
    if (status < 0) {
        printf("asking for the outputs gives 0x%08lX\n", (unsigned long)status);
        exit(1);
    }
    for (i = 0; i < found.count && i < 8; i++)
        if (found.output[i].kind != 0)
            return;
    printf("OPOS-WAITS: a sound card's driver (only the null card is there)\n");
    exit(0);
}

/* Ends the program with an error the harness shows. */
static void fail(const char *what, long code)
{
    printf("%s: %ld\n", what, code);
    exit(1);
}
