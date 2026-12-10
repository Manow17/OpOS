/* NtQueryInformationProcess's ProcessImageInformation (class 37,
   SECTION_IMAGE_INFORMATION): the lengths it takes, and each field set
   against this program's own PE header (the entry point, the stacks,
   the subsystem and its version, the OS version, the characteristics,
   the machine, the loader flags, the checksum) and its file's size; also
   through a handle with PROCESS_QUERY_LIMITED_INFORMATION only. opsh
   reads the subsystem from it to leave GUI programs running. The byte at
   0x33 (image flags) is not printed. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

typedef LONG(NTAPI *QIP)(HANDLE, ULONG, PVOID, ULONG, PULONG);

static QIP qip;
static __declspec(align(8)) unsigned char b[0x60];

static unsigned u16(int at) { return *(const USHORT *)(b + at); }
static unsigned long u32(int at) { return *(const ULONG *)(b + at); }
static ULONGLONG u64(int at) { return *(const ULONGLONG *)(b + at); }

static void lengths(void)
{
    static const ULONG lens[] = { 0, 8, 0x38, 0x3C, 0x40, 0x44, 0x48, 0x60 };
    for (int i = 0; i < (int)(sizeof lens / sizeof lens[0]); i++) {
        ULONG out = 0xDEAD;
        memset(b, 0xCC, sizeof b);
        LONG s = qip(GetCurrentProcess(), 37, b, lens[i], &out);
        int touched = b[0] != 0xCC;
        printf("length %02lx: status %08lx out %lx written %d\n", lens[i], (unsigned long)s, out, touched);
    }
}

static void fields(HANDLE h, const char *how)
{
    BYTE *base = (BYTE *)GetModuleHandleA(NULL);
    IMAGE_NT_HEADERS64 *nt = (IMAGE_NT_HEADERS64 *)(base + ((IMAGE_DOS_HEADER *)base)->e_lfanew);
    IMAGE_OPTIONAL_HEADER64 *o = &nt->OptionalHeader;
    memset(b, 0xCC, sizeof b);
    LONG s = qip(h, 37, b, 0x40, NULL);
    printf("%s: status %08lx\n", how, (unsigned long)s);
    if (s < 0)
        return;
    printf("  entry %s, zero bits %lu\n", u64(0) == (ULONGLONG)(base + o->AddressOfEntryPoint) ? "is the header's" : "differs", u32(8));
    printf("  stack %s\n", u64(0x10) == o->SizeOfStackReserve && u64(0x18) == o->SizeOfStackCommit ? "reserve and commit are the header's" : "differs");
    printf("  subsystem %lu (header %u), version %u.%u (header %u.%u)\n", u32(0x20), o->Subsystem, u16(0x26), u16(0x24), o->MajorSubsystemVersion,
           o->MinorSubsystemVersion);
    printf("  os version %u.%u (header %u.%u)\n", u16(0x28), u16(0x2A), o->MajorOperatingSystemVersion, o->MinorOperatingSystemVersion);
    printf("  characteristics %04x (header %04x), dll %04x (header %04x)\n", u16(0x2C), nt->FileHeader.Characteristics, u16(0x2E), o->DllCharacteristics);
    printf("  machine %04x, contains code %u\n", u16(0x30), b[0x32]);
    printf("  loader flags %lx (header %lx), checksum %lx (header %lx)\n", u32(0x34), o->LoaderFlags, u32(0x3C), o->CheckSum);
    WCHAR path[MAX_PATH];
    GetModuleFileNameW(NULL, path, MAX_PATH);
    HANDLE f = CreateFileW(path, GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, NULL, OPEN_EXISTING, 0, NULL);
    LARGE_INTEGER size = { 0 };
    GetFileSizeEx(f, &size);
    CloseHandle(f);
    printf("  file size %s\n", (LONGLONG)u32(0x38) == size.QuadPart ? "is the file's" : "differs");
    printf("  past the end %s\n", b[0x40] == 0xCC ? "untouched" : "written");
}

int main(void)
{
    qip = (QIP)GetProcAddress(GetModuleHandleA("ntdll.dll"), "NtQueryInformationProcess");
    lengths();
    fields(GetCurrentProcess(), "this process");
    HANDLE lim = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, GetCurrentProcessId());
    fields(lim, "limited handle");
    CloseHandle(lim);
    LONG s = qip(GetCurrentProcess(), 37, b + 4, 0x40, NULL);
    printf("4-aligned buffer: status %08lx\n", (unsigned long)s);
    s = qip(GetCurrentProcess(), 37, b + 1, 0x40, NULL);
    printf("misaligned buffer: status %08lx\n", (unsigned long)s);
    return 0;
}
