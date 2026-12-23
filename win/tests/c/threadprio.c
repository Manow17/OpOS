/* SetThreadPriority and GetThreadPriority: every level in every class with
   the priority that comes of it, levels that do not exist, a level kept
   when the class changes, background mode, threads that are suspended or
   have ended, bad handles, the rights a handle needs, the boost flag, and
   NtSetInformationThread's classes behind them. */
#include "helpers/priority.h"

static const DWORD classes[] = {IDLE_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, ABOVE_NORMAL_PRIORITY_CLASS, HIGH_PRIORITY_CLASS};
#define CLASSES 5

static void set_class(DWORD class)
{
    SetPriorityClass(GetCurrentProcess(), class);
}

/* Sets a level and reads it back. */
static void set(const char *what, HANDLE t, int level)
{
    SetLastError(0);
    BOOL ok = SetThreadPriority(t, level);
    DWORD error = GetLastError();
    SetLastError(0);
    int got = GetThreadPriority(t);
    DWORD get_error = GetLastError();
    printf("%s: set %d: %d, error %lu; get %d, error %lu\n", what, level, ok, error, got, get_error);
}

static void boost(const char *what, HANDLE t)
{
    BOOL off = 77;
    SetLastError(0);
    BOOL ok = GetThreadPriorityBoost(t, &off);
    DWORD error = GetLastError();
    printf("%s: GetThreadPriorityBoost %d, error %lu, off: %d\n", what, ok, error, off);
}

static void levels(HANDLE t)
{
    for (int c = 0; c < CLASSES; c++) {
        set_class(classes[c]);
        for (int level = -17; level <= 17; level++) {
            SetThreadPriority(t, 0);
            SetLastError(0);
            if (SetThreadPriority(t, level)) {
                printf("set %3d: ", level);
                where(t);
            } else if (classes[c] == NORMAL_PRIORITY_CLASS) {
                printf("set %3d: error %lu\n", level, GetLastError());
            }
        }
    }
    printf("a level stays when the class changes:\n");
    static const int kept[] = {-15, -2, 1, 2, 15};
    for (int i = 0; i < 5; i++) {
        SetThreadPriority(t, kept[i]);
        for (int c = 0; c < CLASSES; c++) {
            set_class(classes[c]);
            where(t);
        }
    }
    SetThreadPriority(t, 0);
    set_class(ABOVE_NORMAL_PRIORITY_CLASS);
    SetThreadPriority(GetCurrentThread(), 1);
    printf("a new thread: ");
    where(waiting_thread());
    SetThreadPriority(GetCurrentThread(), 0);
    set_class(NORMAL_PRIORITY_CLASS);
}

static void background(HANDLE other)
{
    HANDLE me = GetCurrentThread();
    printf("background mode:\n");
    for (int c = 0; c < CLASSES; c++) {
        set_class(classes[c]);
        SetThreadPriority(me, 1);
        set("begin", me, THREAD_MODE_BACKGROUND_BEGIN);
        where(me);
        set_class(classes[(c + 2) % CLASSES]);
        where(me);
        set("end", me, THREAD_MODE_BACKGROUND_END);
        where(me);
    }
    set_class(NORMAL_PRIORITY_CLASS);
    SetThreadPriority(me, 0);
    set("begin", me, THREAD_MODE_BACKGROUND_BEGIN);
    set("begin again", me, THREAD_MODE_BACKGROUND_BEGIN);
    set("a level in it", me, 2);
    where(me);
    set("end", me, THREAD_MODE_BACKGROUND_END);
    set("end again", me, THREAD_MODE_BACKGROUND_END);
    set("both", me, THREAD_MODE_BACKGROUND_BEGIN | THREAD_MODE_BACKGROUND_END);
    set("another thread", other, THREAD_MODE_BACKGROUND_BEGIN);
    set("no handle", NULL, THREAD_MODE_BACKGROUND_BEGIN);
    HANDLE copy;
    DuplicateHandle(GetCurrentProcess(), me, GetCurrentProcess(), &copy, 0, FALSE, DUPLICATE_SAME_ACCESS);
    set("a real handle", copy, THREAD_MODE_BACKGROUND_BEGIN);
    set("a real handle", copy, THREAD_MODE_BACKGROUND_END);
    CloseHandle(copy);
}

static DWORD WINAPI nothing(LPVOID arg)
{
    (void)arg;
    return 0;
}

static void handles(HANDLE t)
{
    HANDLE event = CreateEventA(NULL, FALSE, FALSE, NULL);
    HANDLE ended = CreateThread(NULL, 0, nothing, NULL, 0, NULL);
    WaitForSingleObject(ended, INFINITE);
    HANDLE suspended = CreateThread(NULL, 0, nothing, NULL, CREATE_SUSPENDED, NULL);
    printf("handles:\n");
    set("NULL", NULL, 1);
    set("NULL, no level", NULL, 5);
    set("no handle", (HANDLE)(ULONG_PTR)0x7FF0, 1);
    set("an event", event, 1);
    set("the process", GetCurrentProcess(), 1);
    boost("NULL", NULL);
    boost("an event", event);
    set("suspended", suspended, 2);
    where(suspended);
    ResumeThread(suspended);
    set("ended", ended, 1);
    set("ended", ended, 15);
    set("ended", ended, 9);
    boost("ended", ended);
    CloseHandle(ended);
    set("closed", ended, 1);
    static const struct {
        const char *name;
        DWORD access;
    } rights[] = {
        {"SET_INFORMATION", THREAD_SET_INFORMATION}, {"QUERY_INFORMATION", THREAD_QUERY_INFORMATION}, {"SET_LIMITED", THREAD_SET_LIMITED_INFORMATION},
        {"QUERY_LIMITED", THREAD_QUERY_LIMITED_INFORMATION}, {"SYNCHRONIZE", SYNCHRONIZE}, {"GENERIC_READ", GENERIC_READ},
        {"GENERIC_WRITE", GENERIC_WRITE}, {"GENERIC_EXECUTE", GENERIC_EXECUTE}, {"GENERIC_ALL", GENERIC_ALL},
    };
    for (int i = 0; i < 9; i++) {
        HANDLE h;
        DuplicateHandle(GetCurrentProcess(), t, GetCurrentProcess(), &h, rights[i].access, FALSE, 0);
        set(rights[i].name, h, 1);
        set(rights[i].name, h, THREAD_MODE_BACKGROUND_BEGIN);
        boost(rights[i].name, h);
        SetLastError(0);
        BOOL ok = SetThreadPriorityBoost(h, FALSE);
        printf("  SetThreadPriorityBoost %d, error %lu\n", ok, GetLastError());
        CloseHandle(h);
    }
    SetThreadPriority(t, 0);
    CloseHandle(event);
    CloseHandle(suspended);
}

static void boosts(HANDLE t)
{
    static const BOOL values[] = {TRUE, FALSE, 5, 0};
    printf("the boost flag:\n");
    boost("at first", t);
    for (int i = 0; i < 4; i++) {
        BOOL ok = SetThreadPriorityBoost(t, values[i]);
        printf("set %d: %d; ", values[i], ok);
        boost("then", t);
    }
}

static void native(HANDLE t)
{
    static const ULONG kinds[] = {2, 3, 14};
    HANDLE bad = (HANDLE)(ULONG_PTR)0x7FF0;
    DECLSPEC_ALIGN(8) LONG value[2] = {1, 1};
    printf("NtSetInformationThread:\n");
    for (int k = 0; k < 3; k++) {
        ULONG kind = kinds[k];
        for (ULONG n = 0; n <= 8; n++)
            printf("%s%lx", n ? " " : "  lengths: ", set_thread(t, kind, value, n));
        LONG off1 = set_thread(t, kind, (char *)value + 1, 4), off2 = set_thread(t, kind, (char *)value + 2, 4), off4 = set_thread(t, kind, value + 1, 4);
        LONG null = set_thread(t, kind, NULL, 4), order1 = set_thread(bad, kind, value, 3), order2 = set_thread(bad, kind, NULL, 4), order3 = set_thread(bad, kind, value, 4);
        printf("\n  class %lu: at +1 %lx, +2 %lx, +4 %lx, NULL %lx; no handle: length %lx, NULL %lx, else %lx\n", kind, off1, off2, off4, null, order1, order2, order3);
    }
    SetThreadPriorityBoost(t, FALSE);
    for (LONG v = -18; v <= 18; v++) {
        LONG x = v;
        SetThreadPriority(t, 0);
        LONG s = set_thread(t, 3, &x, 4);
        if (s == 0 || v < -14 || v > 14)
            printf("  base priority %ld: %lx, increment %d\n", v, s, increment(t));
    }
    SetThreadPriority(t, 0);
    for (LONG v = -1; v <= 33; v++) {
        LONG x = v;
        printf("%s%ld %lx", v < 0 ? "  priority: " : ", ", v, set_thread(t, 2, &x, 4));
    }
    SetThreadPriority(t, 0);
    ULONG got = 77, length = 99;
    LONG s = query_thread(t, 14, &got, 4, &length);
    printf("\nNtQueryInformationThread(14): %lx, %lu, length %lu;", s, got, length);
    printf(" 3 bytes %lx,", query_thread(t, 14, value, 3, NULL));
    printf(" 8 bytes %lx,", query_thread(t, 14, value, 8, NULL));
    printf(" at +2 %lx\n", query_thread(t, 14, (char *)value + 2, 4, NULL));
}

int main(void)
{
    start();
    HANDLE t = waiting_thread();
    printf("at first: ");
    where(t);
    levels(t);
    background(t);
    handles(t);
    boosts(t);
    native(t);
    printf("at the end: ");
    where(t);
    return 0;
}
