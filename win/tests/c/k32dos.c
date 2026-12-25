/* Dates and times as FAT has them; the old win.ini functions; and settings
 * that a program may not change. */
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <stdio.h>
#include <string.h>

static void to_dos(const char *what, WORD year, WORD month, WORD day, WORD hour, WORD minute, WORD second, WORD ms)
{
    SYSTEMTIME t;
    FILETIME f;
    WORD date = 0, time = 0;
    DWORD e;
    BOOL ok;
    memset(&t, 0, sizeof t);
    t.wYear = year;
    t.wMonth = month;
    t.wDay = day;
    t.wHour = hour;
    t.wMinute = minute;
    t.wSecond = second;
    t.wMilliseconds = ms;
    SystemTimeToFileTime(&t, &f);
    SetLastError(0);
    ok = FileTimeToDosDateTime(&f, &date, &time);
    e = GetLastError();
    printf("%s: %d, error %lu, %04x %04x\n", what, ok, e, date, time);
}

static void from_dos(const char *what, WORD date, WORD time)
{
    FILETIME f = { 0, 0 };
    SYSTEMTIME t;
    DWORD e;
    BOOL ok;
    SetLastError(0);
    ok = DosDateTimeToFileTime(date, time, &f);
    e = GetLastError();
    FileTimeToSystemTime(&f, &t);
    printf("%s: %d, error %lu", what, ok, e);
    if (ok)
        printf(", %u-%u-%u %u:%u:%u", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond);
    printf("\n");
}

static void tell(const char *what, BOOL ok)
{
    DWORD e = GetLastError();
    printf("%s: %d, error %lu\n", what, ok, e);
    SetLastError(0);
}

int main(void)
{
    char text[40];
    SYSTEMTIME bad;
    BOOL ok;
    DWORD n;
    to_dos("noon", 2024, 2, 29, 12, 0, 0, 0);
    to_dos("an odd second", 2024, 2, 29, 12, 30, 59, 0);
    to_dos("a moment later", 2024, 2, 29, 12, 30, 58, 1);
    to_dos("into the next year", 2023, 12, 31, 23, 59, 59, 999);
    to_dos("the first", 1980, 1, 1, 0, 0, 0, 0);
    to_dos("before it", 1979, 12, 31, 23, 59, 0, 0);
    to_dos("1601", 1601, 1, 1, 0, 0, 0, 0);
    to_dos("the last year", 2107, 12, 31, 23, 59, 58, 0);
    to_dos("after it", 2108, 1, 1, 0, 0, 0, 0);
    from_dos("the first", 0x21, 0);
    from_dos("a day", 0x585D, 0x63E0);
    from_dos("no day", 0, 0);
    from_dos("February 30", 0x585E, 0);
    from_dos("hour 24", 0x21, 24 << 11);
    from_dos("second 60", 0x21, 30);

    n = GetProfileStringA("k32none", "x", "default", text, sizeof text);
    printf("win.ini: %lu, %s\n", n, text);
    n = GetProfileIntA("k32none", "x", 42);
    printf("a number: %lu\n", n);

    memset(&bad, 0, sizeof bad);
    SetLastError(0);
    ok = SetLocalTime(&bad);
    tell("no time", ok);
    ok = SetComputerNameExW((COMPUTER_NAME_FORMAT)99, L"k32");
    tell("no kind of name", ok);
    ok = SetComputerNameExW(ComputerNameNetBIOS, L"k32");
    tell("a name that is made of another", ok);
    ok = DeleteVolumeMountPointW(L"C:\\k32none\\");
    tell("no mount point", ok);
    ok = DeleteVolumeMountPointW(L"C:\\k32none");
    tell("no backslash", ok);
    ok = DeleteVolumeMountPointW(L"");
    tell("no name", ok);
    ok = DefineDosDeviceW(0x80, L"K32Q:", L"x");
    tell("an unknown flag", ok);
    ok = DefineDosDeviceW(DDD_REMOVE_DEFINITION, L"K32Q:", NULL);
    tell("removing what is not there", ok);
    ok = DefineDosDeviceW(DDD_REMOVE_DEFINITION, L"K32Q:", L"x");
    tell("with a target", ok);
    return 0;
}
