/* ntdll's version, last status and timer functions, as programs find them
 * with GetProcAddress. The version's build is the machine's. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

typedef LONG(WINAPI *GET_VERSION)(void *);
typedef void(WINAPI *GET_NUMBERS)(DWORD *, DWORD *, DWORD *);
typedef ULONGLONG(WINAPI *SET_MASK)(ULONGLONG, DWORD, BYTE);
typedef ULONG(WINAPI *TO_ERROR)(LONG);
typedef LONG(WINAPI *GET_STATUS)(void);
typedef DWORD(WINAPI *GET_ERROR)(void);
typedef void(WINAPI *SET_ERROR)(DWORD);
typedef LONG(WINAPI *GET_RESOLUTION)(ULONG *, ULONG *, ULONG *);

static void *find(const char *name)
{
    void *p = (void *)GetProcAddress(GetModuleHandleA("ntdll"), name);
    if (!p)
        printf("no %s\n", name);
    return p;
}

static void version(void)
{
    static const DWORD sizes[] = {0, 20, 275, 276, 277, 284, 285};
    GET_VERSION get = (GET_VERSION)find("RtlGetVersion");
    GET_NUMBERS numbers = (GET_NUMBERS)find("RtlGetNtVersionNumbers");
    SET_MASK mask = (SET_MASK)find("VerSetConditionMask");
    OSVERSIONINFOEXW v;
    DWORD major = 1, minor = 2, build = 3;
    int i, k, last;
    LONG s;
    for (i = 0; i < 7; i++) {
        memset(&v, 0xAA, sizeof v);
        v.dwOSVersionInfoSize = sizes[i];
        s = get(&v);
        for (k = 0, last = -1; k < (int)sizeof v; k++)
            if (((BYTE *)&v)[k] != 0xAA)
                last = k;
        printf("size %lu: %lx, %lu.%lu platform %lu, written up to %d", sizes[i], s, v.dwMajorVersion, v.dwMinorVersion, v.dwPlatformId, last);
        if (sizes[i] == sizeof v)
            printf(", service pack %d.%d product %d", v.wServicePackMajor, v.wServicePackMinor, v.wProductType);
        printf("\n");
    }
    numbers(&major, &minor, &build);
    printf("numbers %lu.%lu, %lx, the same build: %d\n", major, minor, build >> 28, (build & 0xFFFF) == v.dwBuildNumber);
    numbers(NULL, NULL, NULL);
    for (i = 0; i < 10; i++)
        printf("%llx ", mask(0, 1u << i, 3));
    printf("%llx %llx %llx\n", mask(5, 0, 3), mask(0, 2, 9), mask(0, 0x100000, 3));
}

static void errors(void)
{
    static const ULONG statuses[] = {0, 0x103, 0x80000005, 0xC0000001, 0xC0000022, 0xC0000034, 0xC0000094, 0xC0000095, 0xC00000FD, 0xC0070005, 0x80070002,
                                     0xC0010123, 0xD0000022, 0xD0070005, 0xE06D7363, 0xF0000022, 0x90000005, 0x1234, 0x80000003, 0xC000001D};
    TO_ERROR error = (TO_ERROR)find("RtlNtStatusToDosError"), quiet = (TO_ERROR)find("RtlNtStatusToDosErrorNoTeb");
    GET_STATUS last = (GET_STATUS)find("RtlGetLastNtStatus");
    GET_ERROR last_error = (GET_ERROR)find("RtlGetLastWin32Error");
    SET_ERROR set = (SET_ERROR)find("RtlSetLastWin32Error"), set_both = (SET_ERROR)find("RtlSetLastWin32ErrorAndNtStatusFromNtStatus");
    ULONG e;
    LONG s;
    int i;
    CloseHandle((HANDLE)0x12344);
    s = last();
    e = last_error();
    printf("a bad handle: %lx, %lu\n", s, e);
    SetLastError(5);
    s = last();
    e = last_error();
    printf("SetLastError: %lx, %lu\n", s, e);
    e = error((LONG)0xC0000022);
    s = last();
    printf("asked: %lu, now %lx\n", e, s);
    e = quiet((LONG)0xC0000034);
    s = last();
    printf("asked quietly: %lu, still %lx\n", e, s);
    set(17);
    printf("set: %lu\n", GetLastError());
    set_both(0xC0000034);
    s = last();
    printf("set both: %lu, %lx\n", GetLastError(), s);
    for (i = 0; i < (int)(sizeof statuses / sizeof *statuses); i++)
        printf("%lx is %lu\n", statuses[i], error((LONG)statuses[i]));
}

int main(void)
{
    GET_RESOLUTION resolution = (GET_RESOLUTION)find("NtQueryTimerResolution");
    ULONG coarse = 0, fine = 0, now = 0;
    LONG s;
    version();
    errors();
    s = resolution(&coarse, &fine, &now);
    printf("timers: %lx, %d %d\n", s, fine && fine <= now, now <= coarse);
    printf("no pointer: %lx\n", resolution(NULL, &fine, &now));
    return 0;
}
