// Dates and times as text: GetDateFormat and GetTimeFormat in English (United
// States) and the invariant locale.
#define _WIN32_WINNT 0x0601
#include <stdio.h>
#include <string.h>
#include <windows.h>

#define US MAKELCID(MAKELANGID(LANG_ENGLISH, SUBLANG_ENGLISH_US), SORT_DEFAULT)

static const SYSTEMTIME T = {2024, 3, 6, 4, 5, 6, 7, 8};

static void put(const WCHAR *s) {
    printf("[");
    for (; *s; s++) {
        if (*s < 128) {
            printf("%c", (char)*s);
        } else {
            printf("{%x}", *s);
        }
    }
    printf("]");
}

static void date(const WCHAR *locale, DWORD flags, SYSTEMTIME t, const WCHAR *format) {
    WCHAR b[200] = L"";
    SetLastError(0);
    int n = GetDateFormatEx(locale, flags, &t, format, b, 200, NULL);
    DWORD e = GetLastError();
    printf("date ");
    put(format ? format : L"NULL");
    printf(" %lx: %d error %lu ", flags, n, e);
    put(b);
    printf("\n");
}

static void time(const WCHAR *locale, DWORD flags, SYSTEMTIME t, const WCHAR *format) {
    WCHAR b[200] = L"";
    SetLastError(0);
    int n = GetTimeFormatEx(locale, flags, &t, format, b, 200);
    DWORD e = GetLastError();
    printf("time ");
    put(format ? format : L"NULL");
    printf(" %lx: %d error %lu ", flags, n, e);
    put(b);
    printf("\n");
}

static SYSTEMTIME day(WORD y, WORD m, WORD d) {
    SYSTEMTIME t = {y, m, 9, d, 99, 99, 99, 9999};
    return t;
}

static SYSTEMTIME clock_at(WORD h, WORD m, WORD s) {
    SYSTEMTIME t = {0, 0, 0, 0, h, m, s, 0};
    return t;
}

static void dates(void) {
    static const DWORD flags[] = {0, 1, 2, 4, 8, 0x10, 0x12, 0x20, 0x18, 0x40, 3, 9, 0x30, 0x100, 0x80000000};
    static const WCHAR *const formats[] = {
        L"", L"d", L"dd", L"ddd", L"dddd", L"ddddddd", L"M", L"MM", L"MMM", L"MMMM", L"MMMMMM", L"y", L"yy", L"yyy", L"yyyy",
        L"yyyyyy", L"g", L"gg", L"yyyy-MM-dd", L"ddd, dd MMM yyyy", L"'day' d", L"'it''s' d", L"''d", L"''''", L"d 'open",
        L"h:H:m:s:t", L"Day", L"\\d", L"d\u00E4M"};
    for (int i = 0; i < 15; i++) {
        date(L"en-US", flags[i], T, NULL);
    }
    for (int i = 0; i < 29; i++) {
        date(L"en-US", 0, T, formats[i]);
    }
    date(L"en-US", 0x10, T, L"'x' dddd, yyyy");
    date(L"en-US", 0x20, T, L"d/M");
    date(L"en-US", 1, T, L"d");
    date(L"en-US", 0x80000000, T, L"d");
    date(L"en-US", 0, day(2009, 12, 31), L"y yy yyyy dddd");
    date(L"en-US", 0, day(1601, 1, 1), L"y yy yyyy dddd");
    date(L"en-US", 0, day(30827, 12, 31), L"yy yyyy dddd");
    date(L"en-US", 0, day(2024, 2, 29), NULL);
    date(L"en-US", 0, day(2023, 2, 29), NULL);
    date(L"en-US", 0, day(2023, 13, 1), NULL);
    date(L"en-US", 0, day(2023, 4, 0), NULL);
    date(L"en-US", 0, day(1600, 4, 1), NULL);
    date(L"en-US", 0, day(30828, 4, 1), NULL);
    date(L"", 0, T, NULL);
    date(L"", 2, T, NULL);
    date(L"", 8, T, NULL);
    date(L"en", 0, T, NULL);
    date(L"EN-us", 0, T, NULL);
    date(L"no such name", 0, T, NULL);
}

static void times(void) {
    static const DWORD flags[] = {0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 0x10, 0x80000000};
    static const WCHAR *const formats[] = {L"", L"h", L"hh", L"hhh", L"H", L"HH", L"HHH", L"m", L"mm", L"s", L"ss", L"t", L"tt",
                                           L"HH:mm:ss", L"h 'o''clock' tt", L"dMyg", L"H'h'mm"};
    static const WCHAR *const parts[] = {L"h:mm:ss tt", L"ss mm h", L"h.mm.ss", L"'x' mm ss", L"tt h:mm", L"h:mm tt", L"h tt mm",
                                         L"s:h", L"mm", L"h-s-H", L"tt:h"};
    for (int i = 0; i < 12; i++) {
        time(L"en-US", flags[i], T, NULL);
    }
    for (int i = 0; i < 17; i++) {
        time(L"en-US", 0, T, formats[i]);
    }
    for (int i = 0; i < 11; i++) {
        for (DWORD f = 1; f < 8; f *= 2) {
            time(L"en-US", f, T, parts[i]);
        }
    }
    for (WORD h = 0; h < 25; h += 4) {
        time(L"en-US", 0, clock_at(h, 59, 9), L"h hh H HH tt t");
        time(L"en-US", 8, clock_at(h, 59, 9), NULL);
    }
    time(L"en-US", 0, clock_at(5, 60, 0), NULL);
    time(L"en-US", 0, clock_at(5, 6, 60), NULL);
    time(L"en-US", 0, clock_at(5, 6, 61), NULL);
    time(L"en-US", 0x80000000, T, L"h");
    time(L"", 0, T, NULL);
    time(L"", 2, T, NULL);
    time(L"no such name", 0, T, NULL);
}

static void buffers(void) {
    WCHAR w[20] = L"keep";
    char a[40];
    int ask = GetDateFormatEx(L"en-US", 0, &T, NULL, NULL, 0, NULL);
    SetLastError(0);
    int n = GetDateFormatEx(L"en-US", 0, &T, NULL, w, 8, NULL);
    DWORD e = GetLastError();
    printf("ask %d, short %d error %lu [%ls]", ask, n, e, w);
    n = GetDateFormatEx(L"en-US", 0, &T, NULL, w, 9, NULL);
    printf(", exact %d [%ls]\n", n, w);
    SetLastError(0);
    n = GetDateFormatEx(L"en-US", 0, &T, NULL, w, -1, NULL);
    e = GetLastError();
    printf("size -1: %d error %lu\n", n, e);
    SetLastError(0);
    n = GetDateFormatEx(L"en-US", 0, &T, NULL, w, 20, L"");
    e = GetLastError();
    printf("calendar: %d error %lu\n", n, e);
    n = GetDateFormatA(US, 0, &T, "dddd dd.MM.yy", a, 40);
    printf("A: %d [%s]", n, a);
    n = GetTimeFormatA(US, 0, &T, "HH-mm-ss", a, 40);
    printf(" %d [%s]\n", n, a);
    n = GetDateFormatW(US, DATE_LONGDATE, &T, NULL, NULL, 0);
    printf("W: %d", n);
    n = GetTimeFormatW(US, 0, &T, NULL, w, 20);
    printf(" %d [%ls]\n", n, w);
    SetLastError(0);
    n = GetDateFormatW(0x999, 0, &T, NULL, w, 20);
    e = GetLastError();
    printf("no such lcid: %d error %lu\n", n, e);
    n = GetDateFormatEx(L"en-US", 0, NULL, L"yyyy", w, 20, NULL);
    printf("now: %d %d\n", n, wcscmp(w, L"2024") >= 0);
}

int main(void) {
    dates();
    times();
    buffers();
    return 0;
}
