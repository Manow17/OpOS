/* For exitpool.c: callbacks of the thread pool that never return, and at
   DLL_PROCESS_DETACH, when ExitProcess has ended the threads they ran on,
   every call that waits for them. */
// link: /NODEFAULTLIB /ENTRY:DllEntry kernel32.lib
#include "helper.h"

static HANDLE running, never, told;
static PTP_POOL pool;
static TP_CALLBACK_ENVIRON grouped;
static PTP_CLEANUP_GROUP group;
static PTP_WORK work;
static PTP_TIMER timer;
static PTP_WAIT wait;
static HANDLE queue, first, second, third, registered;

static void stay(void)
{
    SetEvent(running);
    Sleep(INFINITE);
}

static VOID CALLBACK on_work(PTP_CALLBACK_INSTANCE inst, PVOID ctx, PTP_WORK w)
{
    (void)inst, (void)ctx, (void)w;
    stay();
}

static VOID CALLBACK on_timer(PTP_CALLBACK_INSTANCE inst, PVOID ctx, PTP_TIMER t)
{
    (void)inst, (void)ctx, (void)t;
    stay();
}

static VOID CALLBACK on_wait(PTP_CALLBACK_INSTANCE inst, PVOID ctx, PTP_WAIT w, TP_WAIT_RESULT r)
{
    (void)inst, (void)ctx, (void)w, (void)r;
    stay();
}

static VOID CALLBACK on_old(PVOID ctx, BOOLEAN timed_out)
{
    (void)ctx, (void)timed_out;
    stay();
}

static VOID CALLBACK on_cancel(PVOID ctx, PVOID cleanup)
{
    (void)ctx, (void)cleanup;
    say("  the group's cancel callback ran\n");
}

static void runs(void)
{
    WaitForSingleObject(running, INFINITE);
}

/* Returns when every callback runs. */
__declspec(dllexport) void exitpool_start(void)
{
    FILETIME now = {0, 0};
    running = CreateEventW(NULL, FALSE, FALSE, NULL);
    never = CreateEventW(NULL, TRUE, FALSE, NULL);
    told = CreateEventW(NULL, TRUE, FALSE, NULL);

    work = CreateThreadpoolWork(on_work, NULL, NULL);
    SubmitThreadpoolWork(work);
    runs();
    timer = CreateThreadpoolTimer(on_timer, NULL, NULL);
    SetThreadpoolTimer(timer, &now, 0, 0);
    runs();
    wait = CreateThreadpoolWait(on_wait, NULL, NULL);
    SetThreadpoolWait(wait, never, &now);
    runs();

    /* One that runs and one that waits for its thread. */
    pool = CreateThreadpool(NULL);
    SetThreadpoolThreadMaximum(pool, 1);
    group = CreateThreadpoolCleanupGroup();
    InitializeThreadpoolEnvironment(&grouped);
    SetThreadpoolCallbackPool(&grouped, pool);
    SetThreadpoolCallbackCleanupGroup(&grouped, group, on_cancel);
    SubmitThreadpoolWork(CreateThreadpoolWork(on_work, NULL, &grouped));
    runs();
    SubmitThreadpoolWork(CreateThreadpoolWork(on_work, NULL, &grouped));

    queue = CreateTimerQueue();
    CreateTimerQueueTimer(&first, queue, on_old, NULL, 0, 0, 0);
    runs();
    CreateTimerQueueTimer(&second, queue, on_old, NULL, 0, 0, 0);
    runs();
    CreateTimerQueueTimer(&third, queue, on_old, NULL, 0, 0, 0);
    runs();
    RegisterWaitForSingleObject(&registered, never, on_old, NULL, 0, WT_EXECUTEONLYONCE);
    runs();
}

/* A call that deletes something, its result and the last error it left. */
#define TRY(call)                                \
    do {                                         \
        SetLastError(777);                       \
        BOOL ok_ = (call);                       \
        DWORD error_ = GetLastError();           \
        say("  " #call);                         \
        say_num(": ", ok_);                      \
        say_num("    last error ", error_);      \
    } while (0)

BOOL WINAPI DllEntry(HINSTANCE h, DWORD reason, LPVOID reserved)
{
    HANDLE all = INVALID_HANDLE_VALUE, none = NULL;
    (void)h;
    if (reason != DLL_PROCESS_DETACH || !reserved || !running)
        return TRUE;
    WaitForThreadpoolWorkCallbacks(work, FALSE);
    WaitForThreadpoolWorkCallbacks(work, TRUE);
    say("  waited for the work\n");
    WaitForThreadpoolTimerCallbacks(timer, FALSE);
    WaitForThreadpoolTimerCallbacks(timer, TRUE);
    say("  waited for the timer\n");
    WaitForThreadpoolWaitCallbacks(wait, FALSE);
    WaitForThreadpoolWaitCallbacks(wait, TRUE);
    say("  waited for the wait\n");
    CloseThreadpoolCleanupGroupMembers(group, TRUE, NULL);
    say("  closed the group's members\n");
    TRY(DeleteTimerQueueTimer(queue, first, all));
    TRY(DeleteTimerQueueTimer(queue, second, none));
    TRY(DeleteTimerQueueTimer(queue, third, told));
    TRY(UnregisterWaitEx(registered, all));
    TRY(DeleteTimerQueueEx(queue, all));
    TRY(DeleteTimerQueueEx(none, all));
    TRY(UnregisterWaitEx(none, all));
    say(WaitForSingleObject(told, 0) == WAIT_OBJECT_0 ? "  the event is set\n" : "  the event is not set\n");
    return TRUE;
}
