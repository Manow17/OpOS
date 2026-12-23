/* The kernel's audio devices from C, for the programs that need what no
   Windows interface gives. The numbers are opos_winabi::audio's. */
#pragma once
#include <windows.h>

#define CODE(f) ((0x8001u << 16) | ((f) << 2) | 3)
#define OUTPUTS CODE(1)
#define LEVELS CODE(32)
#define SET_OUTPUT CODE(36)
#define DEFAULT 0xFFFFFFFFu
typedef struct {
    UINT32 id, kind, plugged, rates, bits;
    INT32 quietest, loudest;
    UINT32 reserved;
    WCHAR name[64];
} Output;
typedef struct {
    UINT32 serial, count;
    Output outputs[8];
} Outputs;

typedef struct {
    USHORT length, room;
    WCHAR *text;
} Text;
typedef struct {
    ULONG length;
    HANDLE root;
    Text *name;
    ULONG attributes;
    void *security, *quality;
} Attributes;
typedef struct {
    ULONG_PTR status, done;
} Status;
typedef LONG(NTAPI *Create)(HANDLE *, ACCESS_MASK, Attributes *, Status *, LARGE_INTEGER *, ULONG, ULONG, ULONG, ULONG, void *, ULONG);
typedef LONG(NTAPI *Control)(HANDLE, HANDLE, void *, void *, Status *, ULONG, void *, ULONG, void *, ULONG);
static Control audio_control;
static HANDLE audio_device;

/* Whether the kernel has the audio devices (piece 5). */
static inline int audio_open(void)
{
    HMODULE nt = GetModuleHandleW(L"ntdll.dll");
    Create create = (Create)(void *)GetProcAddress(nt, "NtCreateFile");
    WCHAR path[] = L"\\Device\\Audio\\Control";
    Text name = {sizeof path - 2, sizeof path, path};
    Attributes a = {sizeof a, NULL, &name, 0x40, NULL, NULL};
    Status s;
    audio_control = (Control)(void *)GetProcAddress(nt, "NtDeviceIoControlFile");
    return create(&audio_device, GENERIC_READ | GENERIC_WRITE | SYNCHRONIZE, &a, &s, NULL, 0, 7, 1, 0x20, NULL, 0) == 0;
}

/* A call of \Device\Audio\Control; its NTSTATUS. */
static inline LONG audio_ask(ULONG code, void *in, ULONG in_len, void *out, ULONG out_len)
{
    Status s;
    return audio_control(audio_device, NULL, NULL, NULL, &s, code, in, in_len, out, out_len);
}
