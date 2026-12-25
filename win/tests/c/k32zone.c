// Time zones: local times to and from UTC by given rules, daylight saving
// time included, and the zone UTC. The machine's own zone is not printed.
#define _WIN32_WINNT 0x0601
#include <stdio.h>
#include <string.h>
#include <windows.h>

typedef SYSTEMTIME ST;

static TIME_ZONE_INFORMATION zone(LONG bias, ST std, LONG std_bias, ST dst, LONG dst_bias) {
    TIME_ZONE_INFORMATION z;
    memset(&z, 0, sizeof z);
    z.Bias = bias;
    z.StandardDate = std;
    z.StandardBias = std_bias;
    z.DaylightDate = dst;
    z.DaylightBias = dst_bias;
    return z;
}

// A rule: the `week`th (5: the last) `weekday` of `month` at `hour`.
static ST rule(WORD month, WORD weekday, WORD week, WORD hour) {
    ST t = {0, month, weekday, week, hour, 0, 0, 0};
    return t;
}

static ST at(WORD year, WORD month, WORD day, WORD hour, WORD minute) {
    ST t = {year, month, 0, day, hour, minute, 30, 7};
    return t;
}

static void show(const char *what, BOOL ok, DWORD e, const ST *t) {
    if (ok) {
        printf(" %s %04u-%02u-%02u(%u) %02u:%02u:%02u.%03u", what, t->wYear, t->wMonth, t->wDay, t->wDayOfWeek, t->wHour,
               t->wMinute, t->wSecond, t->wMilliseconds);
    } else {
        printf(" %s error %lu", what, e);
    }
}

static void both(const char *name, const TIME_ZONE_INFORMATION *z, ST t) {
    ST out;
    printf("%s %u-%02u-%02u %02u:%02u:", name, t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute);
    memset(&out, 0, sizeof out);
    BOOL ok = SystemTimeToTzSpecificLocalTime(z, &t, &out);
    show("local", ok, GetLastError(), &out);
    memset(&out, 0, sizeof out);
    ok = TzSpecificLocalTimeToSystemTime(z, &t, &out);
    show("utc", ok, GetLastError(), &out);
    printf("\n");
}

static void year(const char *name, TIME_ZONE_INFORMATION z) {
    for (WORD m = 1; m <= 12; m++) {
        both(name, &z, at(2024, m, 15, 12, 0));
    }
    // Around the changes: the last Sundays of March and October, the second
    // of March, the first ones of November, April and October.
    static const WORD days[][2] = {{3, 31}, {10, 27}, {3, 10}, {11, 3}, {4, 7}, {10, 6}};
    for (int i = 0; i < 6; i++) {
        for (WORD h = 0; h < 8; h++) {
            both(name, &z, at(2024, days[i][0], days[i][1], h, 30));
        }
    }
}

static void bad(const char *name, ST std) {
    TIME_ZONE_INFORMATION z = zone(-60, std, 0, rule(3, 0, 5, 2), -60);
    both(name, &z, at(2024, 7, 1, 12, 0));
}

int main(void) {
    ST none = {0};
    year("Europe", zone(-60, rule(10, 0, 5, 3), 0, rule(3, 0, 5, 2), -60));
    year("America", zone(300, rule(11, 0, 1, 2), 0, rule(3, 0, 2, 2), -60));
    year("Australia", zone(-600, rule(4, 0, 1, 3), 0, rule(10, 0, 1, 2), -60));
    TIME_ZONE_INFORMATION india = zone(-330, none, 0, none, 0);
    both("India", &india, at(2024, 2, 29, 20, 0));
    both("India", &india, at(1601, 1, 1, 1, 0));
    both("India", &india, at(2023, 2, 29, 20, 0));
    bad("month 13", rule(13, 0, 1, 2));
    bad("week 6", rule(10, 0, 6, 2));
    bad("week 0", rule(10, 0, 0, 2));
    bad("hour 24", rule(10, 0, 1, 24));

    TIME_ZONE_INFORMATION z;
    memset(&z, 0xEE, sizeof z);
    DWORD id = GetTimeZoneInformation(&z);
    printf("own zone: %d, bias %d\n", id != TIME_ZONE_ID_INVALID, z.Bias > -900 && z.Bias < 900);
    DYNAMIC_TIME_ZONE_INFORMATION d;
    memset(&d, 0, sizeof d);
    DWORD id2 = GetDynamicTimeZoneInformation(&d);
    printf("dynamic: %d %d\n", id2 == id, d.Bias == z.Bias);

    // The local time is UTC and the bias that counts now.
    FILETIME utc = {0x12345678, 0x01DA0000}, local, back;
    BOOL ok = FileTimeToLocalFileTime(&utc, &local);
    BOOL ok2 = LocalFileTimeToFileTime(&local, &back);
    printf("file times: %d %d %d\n", ok, ok2, CompareFileTime(&utc, &back) == 0);
    return 0;
}
