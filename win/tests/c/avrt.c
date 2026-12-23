/* avrt.dll, multimedia threads: every task and AVRT_PRIORITY with the
   priority that comes of it, names, task indexes, what is refused, handles
   used from other threads, SetThreadPriority and SetPriorityClass on a
   thread in a task, what leaving brings back, a thread that ends in its
   task, the higher of two tasks, thread ordering groups.

   Two things differ on purpose and are not shown: tasks of the category
   High (Pro Audio, Games) run at 23 to 26 on Windows and at 23 in OpOS, so
   priorities above 23 are printed as 23; and index values, of which
   Windows has one count for all programs. */
// libs: avrt
#include "helpers/priority.h"
#include <avrt.h>

#define CLASS(c) SetPriorityClass(GetCurrentProcess(), c)

static int task_base(int *level)
{
    int process, thread;
    /* A task's threads fall to a low priority for a part of every 10 ms,
       to leave the others their share: wait until that is over. It can
       also happen between the two reads of the base; the level shows it. */
    for (int i = 0; i < 2000; i++) {
        bases(GetCurrentThreadId(), &process, &thread);
        *level = GetThreadPriority(GetCurrentThread());
        int before = thread;
        bases(GetCurrentThreadId(), &process, &thread);
        if (thread == before && thread >= 16 && *level > 2)
            return thread;
        Sleep(1);
    }
    return thread;
}

/* Where the calling thread, which is in a task, is. */
static void in_task(const char *what)
{
    int level, base = task_base(&level);
    if (base >= 23)
        printf("%s: base 23\n", what);
    else
        printf("%s: base %d, level %d\n", what, base, level);
}

static void out(const char *what)
{
    printf("%s: ", what);
    where(GetCurrentThread());
}

/* SetThreadPriority on the calling thread, in a task, and its level at once
   and in a higher class. Windows gives a thread that has used up its share
   the task's priority back, so: a rested thread, and no slow calls. */
static void set_in_task(int to)
{
    HANDLE me = GetCurrentThread();
    Sleep(20);
    BOOL ok = SetThreadPriority(me, to);
    int level = GetThreadPriority(me);
    CLASS(HIGH_PRIORITY_CLASS);
    int higher = GetThreadPriority(me);
    CLASS(NORMAL_PRIORITY_CLASS);
    printf("SetThreadPriority(%d) in it: %d, level %d, in a higher class %d\n", to, ok, level, higher);
}

static HANDLE join(const char *name, DWORD *index)
{
    DWORD before = *index;
    SetLastError(0);
    HANDLE h = AvSetMmThreadCharacteristicsA(name, index);
    DWORD error = GetLastError();
    printf("join \"%s\": %s, error %lu, index %s\n", name, h ? "ok" : "refused", error, *index == before ? "as it was" : *index ? "given" : "0");
    return h;
}

static void leave(HANDLE h)
{
    SetLastError(0);
    BOOL ok = AvRevertMmThreadCharacteristics(h);
    printf("leave: %d, error %lu\n", ok, GetLastError());
}

static void priority(HANDLE h, int p)
{
    SetLastError(0);
    BOOL ok = AvSetMmThreadPriority(h, (AVRT_PRIORITY)p);
    printf("AvSetMmThreadPriority(%d): %d, error %lu\n", p, ok, GetLastError());
}

static void tasks(void)
{
    static const char *const names[] = {"Audio", "Capture", "Distribution", "Playback", "Window Manager", "DisplayPostProcessing", "Games", "Pro Audio"};
    for (int i = 0; i < 8; i++) {
        DWORD index = 0;
        HANDLE h = join(names[i], &index);
        in_task("in it");
        for (int p = -3; p <= 3; p++) {
            priority(h, p);
            in_task("  then");
        }
        leave(h);
        out("left");
    }
}

static void names(void)
{
    static const char *const names[] = {"audio", "PRO AUDIO", "Nope", "", " Audio", "Audio ", "Audi", "Low Latency"};
    printf("names:\n");
    for (int i = 0; i < 8; i++) {
        DWORD index = 0;
        HANDLE h = join(names[i], &index);
        if (h)
            leave(h);
    }
    static const WCHAR *const wide[] = {L"Audio", L"wINDOW mANAGER", L"Nope"};
    for (int i = 0; i < 3; i++) {
        DWORD index = 0;
        SetLastError(0);
        HANDLE h = AvSetMmThreadCharacteristicsW(wide[i], &index);
        printf("wide \"%ls\": %s, error %lu\n", wide[i], h ? "ok" : "refused", GetLastError());
        if (h)
            leave(h);
    }
}

static HANDLE shared;
static DWORD shared_index;

static DWORD WINAPI join_shared(LPVOID name)
{
    DWORD index = shared_index;
    printf("another thread: ");
    HANDLE h = join(name, &index);
    if (h) {
        in_task("  in it");
        leave(h);
    }
    return 0;
}

static DWORD WINAPI use_shared(LPVOID arg)
{
    ULONG percent = 0;
    (void)arg;
    printf("from another thread:\n");
    priority(shared, 1);
    printf("AvQuerySystemResponsiveness: %d\n", AvQuerySystemResponsiveness(shared, &percent));
    leave(shared);
    return 0;
}

static DWORD WINAPI end_in_task(LPVOID arg)
{
    (void)arg;
    shared_index = 0;
    shared = join("Audio", &shared_index);
    return 0;
}

static void run(LPTHREAD_START_ROUTINE f, const char *arg)
{
    HANDLE t = CreateThread(NULL, 0, f, (LPVOID)arg, 0, NULL);
    WaitForSingleObject(t, INFINITE);
    CloseHandle(t);
}

static void indexes(void)
{
    printf("indexes:\n");
    DWORD index = 0x7777777;
    join("Audio", &index);
    shared_index = 0;
    shared = join("Audio", &shared_index);
    run(join_shared, "Audio");
    run(join_shared, "Capture");
    run(join_shared, "Nope");
    printf("twice on one thread: ");
    index = 0;
    join("Audio", &index);
    printf("twice, by its index: ");
    index = shared_index;
    join("Audio", &index);
    leave(shared);
    leave(shared);
    run(join_shared, "Audio");
    printf("a thread that ends in its task: ");
    run(end_in_task, NULL);
    run(join_shared, "Audio");
    leave(shared);
}

static void handles(void)
{
    ULONG percent = 77;
    printf("handles:\n");
    priority(NULL, 1);
    priority(NULL, 9);
    priority((HANDLE)(ULONG_PTR)0x7FF0, 1);
    leave(NULL);
    leave((HANDLE)(ULONG_PTR)0x7FF0);
    SetLastError(0);
    BOOL ok = AvQuerySystemResponsiveness(NULL, &percent);
    printf("AvQuerySystemResponsiveness(NULL): %d, error %lu, %lu\n", ok, GetLastError(), percent);
    DWORD index = 0;
    shared = join("Audio", &index);
    ok = AvQuerySystemResponsiveness(shared, &percent);
    printf("AvQuerySystemResponsiveness: %d, a share: %s\n", ok, percent <= 100 ? "yes" : "no");
    SetLastError(0);
    ok = AvQuerySystemResponsiveness(shared, NULL);
    printf("AvQuerySystemResponsiveness(no place): %d, error %lu\n", ok, GetLastError());
    printf("a wait for the handle: %lu\n", WaitForSingleObject(shared, 0));
    run(use_shared, NULL);
    out("then");
    priority(shared, 0);
    leave(shared);
}

static void levels(void)
{
    HANDLE me = GetCurrentThread();
    static const int before[] = {2, -1, 15, -15};
    printf("levels:\n");
    for (int i = 0; i < 4; i++) {
        DWORD index = 0;
        SetThreadPriority(me, before[i]);
        out("before");
        HANDLE h = join("Audio", &index);
        in_task("in it");
        leave(h);
        out("left");
    }
    SetThreadPriority(me, 1);
    DWORD index = 0;
    HANDLE h = join("Audio", &index);
    set_in_task(-2);
    priority(h, 2);
    in_task("in it again");
    set_in_task(2);
    leave(h);
    out("left");
    SetThreadPriority(me, 0);

    printf("classes:\n");
    static const DWORD classes[] = {IDLE_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS, ABOVE_NORMAL_PRIORITY_CLASS, HIGH_PRIORITY_CLASS};
    index = 0;
    h = join("Capture", &index);
    for (int i = 0; i < 4; i++) {
        CLASS(classes[i]);
        in_task("in it");
    }
    leave(h);
    out("left");
    CLASS(NORMAL_PRIORITY_CLASS);
}

static void two_tasks(void)
{
    static const char *const pairs[][2] = {{"Audio", "Pro Audio"}, {"Pro Audio", "Audio"}, {"Playback", "Capture"}, {"Capture", "Playback"},
                                           {"Audio", NULL}, {"Audio", "Nope"}, {"Nope", "Audio"}};
    printf("the higher of two:\n");
    for (int i = 0; i < 7; i++) {
        DWORD index = 0;
        SetLastError(0);
        HANDLE h = AvSetMmMaxThreadCharacteristicsA(pairs[i][0], pairs[i][1], &index);
        DWORD error = GetLastError();
        printf("%s, %s: %s, error %lu, index %s\n", pairs[i][0], pairs[i][1] ? pairs[i][1] : "none", h ? "ok" : "refused", error, index ? "given" : "0");
        if (h) {
            in_task("  in it");
            leave(h);
        }
    }
    DWORD index = 0;
    HANDLE h = AvSetMmMaxThreadCharacteristicsW(L"Distribution", L"Audio", &index);
    in_task("wide: in it");
    shared_index = index;
    run(join_shared, "Distribution");
    run(join_shared, "Audio");
    leave(h);
}

static void ordering_groups(void)
{
    HANDLE group = NULL;
    LARGE_INTEGER period;
    GUID id;
    memset(&id, 0, sizeof id);
    period.QuadPart = -100000;
    printf("thread ordering groups:\n");
    SetLastError(0);
    BOOL ok = AvRtCreateThreadOrderingGroup(&group, &period, &id, NULL);
    printf("create: %d, error %lu, group %s\n", ok, GetLastError(), group ? "given" : "none");
    SetLastError(0);
    ok = AvRtJoinThreadOrderingGroup(&group, &id, FALSE);
    printf("join: %d, error %lu\n", ok, GetLastError());
    SetLastError(0);
    ok = AvRtWaitOnThreadOrderingGroup(NULL);
    printf("wait: %d, error %lu\n", ok, GetLastError());
    SetLastError(0);
    ok = AvRtLeaveThreadOrderingGroup(NULL);
    printf("leave: %d, error %lu\n", ok, GetLastError());
    SetLastError(0);
    ok = AvRtDeleteThreadOrderingGroup(NULL);
    printf("delete: %d, error %lu\n", ok, GetLastError());
}

int main(void)
{
    start();
    tasks();
    names();
    indexes();
    handles();
    levels();
    two_tasks();
    ordering_groups();
    return 0;
}
