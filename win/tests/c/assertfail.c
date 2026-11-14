/* A failed `assert`: the message on standard error and how the process
   ends. MinGW's `assert` calls `_assert`, MSVC's `_wassert`; both the
   runtimes' own (MSVC /MT) and the system's (the others). A passing
   `assert` does nothing. */
#include <assert.h>
#include <stdio.h>

int main(void)
{
    int four = 2 + 2;
    printf("before\n");
    fflush(stdout);
    assert(four == 4);
    printf("the first assert passed\n");
    fflush(stdout);
    assert(four == 5 && "four is not five");
    printf("not reached\n");
    return 0;
}
