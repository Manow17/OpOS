/* TLS and FLS slots across threads: freeing a slot clears it in every
   thread (also one ended with TerminateThread), callbacks of FlsFree, and
   running out of TLS indexes. */
#include <windows.h>
#include <stdio.h>

/* A call's result, then the last error (read after the call: the caller
   does SetLastError(0xDEAD) and passes the call as `r`). */
static void show(const char *what, long long r)
{
    DWORD e = GetLastError();
    printf("  %s: %lld, error %lu\n", what, r, e);
}

static DWORD idx_low, idx_high;
static HANDLE ready, stop;

/* Sets both TLS slots, says so, then waits to be killed or stopped. */
static DWORD WINAPI holder(LPVOID p)
{
    TlsSetValue(idx_low, p);
    TlsSetValue(idx_high, p);
    SetEvent(ready);
    WaitForSingleObject(stop, INFINITE);
    printf("  live thread after TlsFree: low %p, high %p\n", TlsGetValue(idx_low), TlsGetValue(idx_high));
    return 0;
}

static DWORD fls_index;
static DWORD main_id;
static int calls;
static void *values[8];
static int on_main[8];

static void WINAPI fls_callback(void *v)
{
    if (calls < 8) {
        values[calls] = v;
        on_main[calls] = GetCurrentThreadId() == main_id;
    }
    calls++;
}

static DWORD WINAPI fls_holder(LPVOID p)
{
    FlsSetValue(fls_index, p);
    SetEvent(ready);
    WaitForSingleObject(stop, INFINITE);
    printf("  other thread's value after FlsFree: %p\n", FlsGetValue(fls_index));
    DWORD again = FlsAlloc(fls_callback);
    printf("  index reused: %d, value there: %p\n", again == fls_index, FlsGetValue(again));
    FlsFree(again);
    return 0;
}

static void report_calls(const char *what)
{
    /* The order between threads is not fixed: sort by value. */
    for (int i = 0; i < calls && i < 8; i++)
        for (int j = i + 1; j < calls && j < 8; j++)
            if ((ULONG_PTR)values[j] < (ULONG_PTR)values[i]) {
                void *t = values[i];
                values[i] = values[j];
                values[j] = t;
                int m = on_main[i];
                on_main[i] = on_main[j];
                on_main[j] = m;
            }
    printf("  %s: %d callback calls:", what, calls);
    for (int i = 0; i < calls && i < 8; i++)
        printf(" %p%s", values[i], on_main[i] ? " (on the freeing thread)" : "");
    printf("\n");
    calls = 0;
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    main_id = GetCurrentThreadId();
    ready = CreateEventA(NULL, FALSE, FALSE, NULL);
    stop = CreateEventA(NULL, TRUE, FALSE, NULL);

    printf("== TlsFree with a thread ended by TerminateThread\n");
    /* An index in TlsSlots and one in the expansion slots. */
    DWORD taken[80];
    int n = 0;
    idx_low = TlsAlloc();
    do
        taken[n] = TlsAlloc();
    while (taken[n] < 64 && ++n < 80);
    idx_high = taken[n];
    for (int i = 0; i < n; i++)
        TlsFree(taken[i]);
    printf("  indexes: low below 64 %d, high at least 64 %d\n", idx_low < 64, idx_high >= 64 && idx_high != TLS_OUT_OF_INDEXES);
    HANDLE killed = CreateThread(NULL, 0, holder, (void *)0x111, 0, NULL);
    WaitForSingleObject(ready, INFINITE);
    HANDLE live = CreateThread(NULL, 0, holder, (void *)0x222, 0, NULL);
    WaitForSingleObject(ready, INFINITE);
    TlsSetValue(idx_low, (void *)0x333);
    TlsSetValue(idx_high, (void *)0x333);
    printf("  TerminateThread: %d\n", TerminateThread(killed, 9));
    WaitForSingleObject(killed, INFINITE);
    DWORD code = 0;
    GetExitCodeThread(killed, &code);
    printf("  its exit code: %lu\n", code);
    SetLastError(0xDEAD);
    show("TlsFree(low)", TlsFree(idx_low));
    SetLastError(0xDEAD);
    show("TlsFree(high)", TlsFree(idx_high));
    printf("  this thread after TlsFree: low %p, high %p\n", TlsGetValue(idx_low), TlsGetValue(idx_high));
    SetLastError(0xDEAD);
    show("TlsFree again", TlsFree(idx_low));
    SetEvent(stop);
    WaitForSingleObject(live, INFINITE);
    CloseHandle(live);
    CloseHandle(killed);
    ResetEvent(stop);

    printf("== running out of TLS indexes\n");
    static DWORD all[2000];
    int count = 0;
    for (;;) {
        DWORD i = TlsAlloc();
        if (i == TLS_OUT_OF_INDEXES) {
            DWORD e = GetLastError();
            printf("  TLS_OUT_OF_INDEXES after more than 1000: %d, error %lu\n", count > 1000, e);
            break;
        }
        all[count++] = i;
        if (count == 2000) {
            printf("  no limit\n");
            break;
        }
    }
    int freed = 0;
    for (int i = 0; i < count; i++)
        freed += TlsFree(all[i]);
    printf("  all freed: %d\n", freed == count);
    DWORD again = TlsAlloc();
    printf("  TlsAlloc works again: %d\n", again != TLS_OUT_OF_INDEXES);
    TlsFree(again);

    printf("== FlsFree with values in two threads\n");
    fls_index = FlsAlloc(fls_callback);
    FlsSetValue(fls_index, (void *)0x10);
    HANDLE other = CreateThread(NULL, 0, fls_holder, (void *)0x20, 0, NULL);
    WaitForSingleObject(ready, INFINITE);
    SetLastError(0xDEAD);
    show("FlsFree", FlsFree(fls_index));
    report_calls("FlsFree");
    printf("  this thread's value after FlsFree: %p\n", FlsGetValue(fls_index));
    SetEvent(stop);
    WaitForSingleObject(other, INFINITE);
    CloseHandle(other);
    report_calls("after the other thread ended");
    SetLastError(0xDEAD);
    show("FlsFree again", FlsFree(fls_index));

    printf("== indexes out of range or free\n");
    SetLastError(0xDEAD);
    show("TlsFree(5000)", TlsFree(5000));
    SetLastError(0xDEAD);
    show("TlsGetValue(5000)", (long long)(LONG_PTR)TlsGetValue(5000));
    SetLastError(0xDEAD);
    show("TlsSetValue(5000)", TlsSetValue(5000, NULL));
    SetLastError(0xDEAD);
    show("FlsFree(5000)", FlsFree(5000));
    SetLastError(0xDEAD);
    show("FlsGetValue(5000)", (long long)(LONG_PTR)FlsGetValue(5000));
    SetLastError(0xDEAD);
    show("FlsSetValue(5000)", FlsSetValue(5000, NULL));
    SetLastError(0xDEAD);
    show("FlsSetValue(a free index)", FlsSetValue(fls_index, NULL));
    SetLastError(0xDEAD);
    show("FlsGetValue(a free index)", (long long)(LONG_PTR)FlsGetValue(fls_index));
    SetLastError(0xDEAD);
    show("TlsGetValue(a free index)", (long long)(LONG_PTR)TlsGetValue(idx_low));
    SetLastError(0xDEAD);
    show("TlsSetValue(a free index)", TlsSetValue(idx_low, (void *)1));
    TlsSetValue(idx_low, NULL);
    return 0;
}
