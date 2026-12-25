/* The C runtimes' calendar: TZ as the runtimes read it, the ends of what
   gmtime, localtime, mktime and _mkgmtime take, the hours daylight time
   changes, asctime and ctime, strftime's conversions, and what bad
   arguments give (errno and how often the invalid-parameter handler runs).
   TZ is always set, so the computer's own zone does not matter; of the
   clock only facts are printed. */
#include <windows.h>
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/timeb.h>
#include <time.h>
#include <wchar.h>

#define COUNT(a) ((int)(sizeof(a) / sizeof *(a)))

static int handled;

static void __cdecl handler(const wchar_t *e, const wchar_t *f, const wchar_t *file, unsigned line, uintptr_t r)
{
    (void)e, (void)f, (void)file, (void)line, (void)r;
    handled++;
}

static void begin(void)
{
    errno = 0;
    handled = 0;
}

static void end(void)
{
    int e = errno;
    printf(" errno %d handler %d\n", e, handled);
}

static void show(const struct tm *t)
{
    if (!t)
        printf(" none");
    else
        printf(" %d-%d-%d %d:%d:%d w%d y%d dst%d", t->tm_year, t->tm_mon, t->tm_mday, t->tm_hour, t->tm_min, t->tm_sec, t->tm_wday, t->tm_yday,
               t->tm_isdst);
}

static void zone(const char *tz)
{
    char set[64];
    sprintf(set, "TZ=%s", tz);
    _putenv(set);
    _tzset();
}

static void zones(void)
{
    static const char *const names[] = {"UTC0", "PST8PDT", "CET-1CEST", "XYZ-5:30", "NZST-12:45:30NZDT", "ABCD3EFGH", "A3", "<X>5", "ABC25", "ABC-", "abc5:61", "EST05:07:09x", "EST5EDT"};
    int i;
    for (i = 0; i < COUNT(names); i++) {
        zone(names[i]);
        printf("TZ=%s: %ld, daylight %d, '%s' '%s'\n", names[i], (long)_timezone, _daylight, _tzname[0], _tzname[1]);
    }
}

static void breakdown(void)
{
    static const __time64_t times[] = {0, -1, -43200, -43201, 951782400, 1678604399, 1678604400, 1699163999, 1699164000, 32503680000LL, 1LL << 40};
    struct tm tm;
    int i, r;
    for (i = 0; i < COUNT(times); i++) {
        struct tm *t;
        printf("%lld:", (long long)times[i]);
        begin();
        t = _gmtime64(&times[i]);
        show(t);
        end();
        begin();
        t = _localtime64(&times[i]);
        printf("  local");
        show(t);
        end();
    }
    begin();
    r = _gmtime64_s(&tm, &times[10]);
    printf("gmtime_s, too late: %d", r);
    show(&tm);
    end();
    begin();
    r = _localtime64_s(&tm, NULL);
    printf("localtime_s without a time: %d", r);
    show(&tm);
    end();
    begin();
    printf("gmtime without a time: %d", _gmtime64(NULL) != NULL);
    end();
}

static void make(void)
{
    static const struct tm dates[] = {
        {0, 0, 0, 1, 0, 70, 0, 0, 0}, {59, 59, 23, 31, 11, 69, 0, 0, 0}, {0, 0, 11, 31, 11, 69, 0, 0, 0}, {75, -3, 25, 32, 13, 100, 0, 0, -1},
        {0, 30, 2, 12, 2, 123, 0, 0, -1}, {0, 30, 2, 12, 2, 123, 0, 0, 0}, {0, 30, 2, 12, 2, 123, 0, 0, 1}, {0, 30, 1, 5, 10, 123, 0, 0, -1},
        {0, 30, 1, 5, 10, 123, 0, 0, 1}, {0, 0, 12, 4, 6, 123, 0, 0, 0}, {0, 0, 12, 31, 11, 1100, 0, 0, 0}, {0, 0, 12, 31, 11, 1101, 0, 0, 0},
        {2147483647, 0, 0, 1, 0, 100, 0, 0, 0}, {0, 0, 2147483647, 1, 0, 100, 0, 0, 0}, {0, 0, 0, 1, 24, 68, 0, 0, 0}, {0, 0, 0, 1, 24, 69, 0, 0, 0},
    };
    int i;
    for (i = 0; i < COUNT(dates); i++) {
        struct tm t = dates[i];
        __time64_t r;
        begin();
        r = _mktime64(&t);
        printf("mktime #%d: %lld", i, (long long)r);
        show(&t);
        end();
        t = dates[i];
        begin();
        r = _mkgmtime64(&t);
        printf("  as UTC: %lld", (long long)r);
        show(&t);
        end();
    }
    begin();
    printf("mktime without a date: %lld", (long long)_mktime64(NULL));
    end();
}

static void texts(void)
{
    static const struct tm bad = {0, 0, 0, 31, 1, 100, 0, 0, 0}, good = {5, 4, 3, 2, 0, 109, 5, 1, 0};
    static const int sizes[] = {0, 1, 25, 26};
    __time64_t zero = 0, early = -1;
    char buf[40];
    wchar_t wide[40];
    int i, r;
    printf("%s%ls", asctime(&good), _wasctime(&good));
    printf("%s%ls", _ctime64(&zero), _wctime64(&zero));
    begin();
    printf("asctime of February 31: %d", asctime(&bad) != NULL);
    end();
    for (i = 0; i < COUNT(sizes); i++) {
        strcpy(buf, "before");
        begin();
        r = asctime_s(buf, sizes[i], &good);
        printf("asctime_s in %d: %d '%.24s'", sizes[i], r, buf);
        end();
    }
    begin();
    r = _ctime64_s(buf, sizeof buf, &early);
    printf("ctime_s of -1: %d '%s'", r, buf);
    end();
    begin();
    r = _wctime64_s(wide, 40, NULL);
    printf("wctime_s without a time: %d '%ls'", r, wide);
    end();
}

static void format(const char *f, const struct tm *t)
{
    char buf[200];
    size_t n;
    strcpy(buf, "before");
    begin();
    n = strftime(buf, sizeof buf, f, t);
    printf("%s: %d '%s'", f, (int)n, buf);
    end();
}

static void formats(void)
{
    static const struct tm dates[] = {{5, 4, 3, 2, 0, 109, 5, 1, 0}, {59, 59, 23, 31, 11, 99, 5, 364, 1}, {0, 0, 0, 1, 0, 100, 6, 0, 0}, {0, 0, 13, 3, 0, 110, 0, 2, 0}};
    static const struct tm early = {0, 0, 0, 1, 0, -1000, 0, 0, 0}, late = {0, 0, 0, 1, 0, 8100, 0, 0, 0}, wrong = {61, 60, 24, 32, 12, 100, 7, 366, 0};
    static const char *const more[] = {"%Ey %Od", "%#Ec", "%E#c", "%", "ab%", "%Q", "", "100%%"};
    char f[8], tight[11];
    wchar_t wide[40];
    size_t n;
    int i, r, c;
    for (i = 0; i < COUNT(dates); i++)
        for (c = 'A'; c <= 'z'; c++) {
            if (i && (c == 'E' || c == 'O' || !strchr("aAbBcCdDeFgGhHIjmMpRrSTuUVwWxXyYzZ", c)))
                continue;
            sprintf(f, "%%%c", c);
            format(f, &dates[i]);
            sprintf(f, "%%#%c", c);
            format(f, &dates[i]);
        }
    for (i = 0; i < COUNT(more); i++)
        format(more[i], &dates[0]);
    format("%Y %#Y %y %x %#x", &early);
    format("%Y", &late);
    for (c = 0; c < 9; c++) {
        sprintf(f, "%%%c", "SMHdmajpU"[c]);
        format(f, &wrong);
    }
    for (r = 9; r <= 11; r++) {
        strcpy(tight, "before");
        begin();
        n = strftime(tight, r, "%Y-%m-%d", &dates[0]);
        printf("in %d: %d '%s'", r, (int)n, tight);
        end();
    }
    n = wcsftime(wide, 40, L"%A \x20ac %H:%M", &dates[0]);
    printf("wide: %d %x '%.6ls'\n", (int)n, wide[7], wide);
    begin();
    n = strftime(tight, 0, "%Y", &dates[0]);
    printf("no room: %d", (int)n);
    end();
}

static void clocks(void)
{
    struct __timeb64 b;
    __time64_t t = 5, r;
    char text[16];
    int e;
    long c = clock();
    r = _time64(&t);
    _ftime64(&b);
    printf("time: %d, ftime: %d %d %d\n", r == t && r > 1700000000, b.time - r <= 1, b.millitm < 1000, b.timezone);
    printf("clock: %d\n", c >= 0 && c < 60000);
    printf("difftime: %g %g\n", _difftime64(5, 3), _difftime64(3, 5));
    begin();
    printf("difftime of -1: %g", _difftime64(-1, 5));
    end();
    e = _strdate_s(text, sizeof text);
    printf("strdate: %d %d %c%c\n", e, (int)strlen(text), text[2], text[5]);
    e = _strtime_s(text, sizeof text);
    printf("strtime: %d %d %c%c\n", e, (int)strlen(text), text[2], text[5]);
    begin();
    e = _strtime_s(text, 8);
    printf("strtime in 8: %d '%s'", e, text);
    end();
}

int main(void)
{
    _set_invalid_parameter_handler(handler);
    zones();
    breakdown();
    make();
    texts();
    formats();
    clocks();
    return 0;
}
