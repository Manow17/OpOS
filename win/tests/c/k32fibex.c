/* Exceptions inside a fiber: handled there, across several switches, in a
 * nested function, with __finally. (Not a stack that runs over: OpOS ends the
 * process then, on a thread's stack too.) */
// toolchains: mt md (MinGW's C has no __try)
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <stdio.h>

static void *home;

static int divide(int a, volatile int b)
{
    __try {
        return a / b;
    } __finally {
        printf("  finally, abnormal %d\n", AbnormalTermination());
    }
}

static void CALLBACK works(void *parameter)
{
    int n = (int)(ULONG_PTR)parameter, i;

    for (i = 0; i < 2; i++) {
        __try {
            printf("fiber %d: before\n", n);
            SwitchToFiber(home);
            printf("fiber %d: %d\n", n, divide(6, i));
        } __except (GetExceptionCode() == EXCEPTION_INT_DIVIDE_BY_ZERO ? EXCEPTION_EXECUTE_HANDLER : EXCEPTION_CONTINUE_SEARCH) {
            printf("fiber %d: divided by zero\n", n);
        }
    }
    __try {
        *(volatile int *)(ULONG_PTR)16 = 1;
    } __except (EXCEPTION_EXECUTE_HANDLER) {
        printf("fiber %d: %08lx\n", n, GetExceptionCode());
    }
    SwitchToFiber(home);
}

int main(void)
{
    void *a, *b;
    int i;

    home = ConvertThreadToFiber(NULL);
    a = CreateFiber(0, works, (void *)1);
    b = CreateFiber(0, works, (void *)2);
    for (i = 0; i < 3; i++) {
        SwitchToFiber(a);
        SwitchToFiber(b);
    }
    __try {
        RaiseException(0xE0001234, 0, 0, NULL);
    } __except (EXCEPTION_EXECUTE_HANDLER) {
        printf("home: %08lx\n", GetExceptionCode());
    }
    DeleteFiber(a);
    DeleteFiber(b);
    return 0;
}
