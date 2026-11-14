/* Calendar time: FileTimeToSystemTime and SystemTimeToFileTime on fixed
   values (the first and last days, leap days, century years, the largest
   FILETIME), the dates that do not exist, the day of the week being
   ignored, and the current time being plausible. */
#include <windows.h>
#include <stdio.h>

static void file_time(const char *what, ULONGLONG ticks)
{
    FILETIME ft;
    ft.dwLowDateTime = (DWORD)ticks;
    ft.dwHighDateTime = (DWORD)(ticks >> 32);
    SYSTEMTIME st;
    if (!FileTimeToSystemTime(&ft, &st)) {
        printf("%s: error %lu\n", what, GetLastError());
        return;
    }
    FILETIME back;
    int ok = SystemTimeToFileTime(&st, &back);
    ULONGLONG again = ((ULONGLONG)back.dwHighDateTime << 32) | back.dwLowDateTime;
    printf("%s: %04u-%02u-%02u day %u %02u:%02u:%02u.%03u, back: %s\n", what, st.wYear, st.wMonth, st.wDay, st.wDayOfWeek, st.wHour, st.wMinute, st.wSecond, st.wMilliseconds, ok && again == (ticks / 10000 * 10000) ? "same" : "different");
}

static void system_time(const char *what, WORD y, WORD m, WORD d, WORD h, WORD mi, WORD s, WORD ms, WORD dow)
{
    SYSTEMTIME st = { y, m, dow, d, h, mi, s, ms };
    FILETIME ft;
    if (!SystemTimeToFileTime(&st, &ft)) {
        printf("%s: error %lu\n", what, GetLastError());
        return;
    }
    printf("%s: %08lx%08lx\n", what, ft.dwHighDateTime, ft.dwLowDateTime);
}

int main(void)
{
    file_time("1601-01-01", 0);
    file_time("1970-01-01", 116444736000000000ULL);
    file_time("1999-12-31 23:59:59.999", 125911583999990000ULL);
    file_time("2000-02-29", 125911584000000000ULL + 59ULL * 864000000000ULL);
    file_time("2100-03-01", 157520160000000000ULL);
    file_time("2024-02-29 12:34:56.789", 133536836967890000ULL);
    file_time("2038-01-19 03:14:08", 116444736000000000ULL + 2147483648ULL * 10000000ULL);
    file_time("the last", 0x7FFFFFFFFFFFFFFFULL);
    file_time("one more", 0x8000000000000000ULL);
    file_time("a tick below a millisecond", 9999);

    system_time("the first", 1601, 1, 1, 0, 0, 0, 0, 0);
    system_time("1600", 1600, 12, 31, 23, 59, 59, 999, 0);
    system_time("a leap day", 2000, 2, 29, 0, 0, 0, 0, 0);
    system_time("no leap day in 1900", 1900, 2, 29, 0, 0, 0, 0, 0);
    system_time("no leap day in 2023", 2023, 2, 29, 0, 0, 0, 0, 0);
    system_time("February 30", 2024, 2, 30, 0, 0, 0, 0, 0);
    system_time("April 31", 2024, 4, 31, 0, 0, 0, 0, 0);
    system_time("month 13", 2024, 13, 1, 0, 0, 0, 0, 0);
    system_time("month 0", 2024, 0, 1, 0, 0, 0, 0, 0);
    system_time("day 0", 2024, 1, 0, 0, 0, 0, 0, 0);
    system_time("hour 24", 2024, 1, 1, 24, 0, 0, 0, 0);
    system_time("minute 60", 2024, 1, 1, 0, 60, 0, 0, 0);
    system_time("second 60", 2024, 1, 1, 0, 0, 60, 0, 0);
    system_time("millisecond 1000", 2024, 1, 1, 0, 0, 0, 1000, 0);
    system_time("a wrong day of the week", 2024, 6, 15, 12, 0, 0, 0, 6);
    system_time("the same, another day of the week", 2024, 6, 15, 12, 0, 0, 0, 3);
    system_time("the last millisecond", 30827, 12, 31, 23, 59, 59, 999, 0);

    SYSTEMTIME now;
    GetSystemTime(&now);
    FILETIME ft;
    GetSystemTimeAsFileTime(&ft);
    SYSTEMTIME from_ft;
    FileTimeToSystemTime(&ft, &from_ft);
    printf("the clock: year at least 2024: %s, same day as GetSystemTimeAsFileTime (or just past midnight): %s\n", now.wYear >= 2024 ? "yes" : "no",
           (from_ft.wDay == now.wDay || from_ft.wDay == now.wDay + 1 || from_ft.wDay == 1) ? "yes" : "no");
    DWORD adjustment = 0, increment = 0;
    BOOL disabled = 0;
    printf("GetSystemTimeAdjustment: %d\n", GetSystemTimeAdjustment(&adjustment, &increment, &disabled));
    return 0;
}
