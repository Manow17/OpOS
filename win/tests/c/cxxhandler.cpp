/* `std::set_terminate`: the handler runs when a destructor throws while
   another exception is already unwinding (the exception reaches the
   unwinder's own frame, so the runtime calls `std::terminate`), and ends
   the process itself with its own exit code. Before that, a handler that is
   set and never used, and `std::terminate` called directly in a thread
   other than main are not exercised: one terminate ends the process. */
// toolchains: mt md md3 mingw-msvcrt mingw-ucrt
#include <stdio.h>
#include <stdlib.h>
#include <exception>

struct Throwing {
    ~Throwing() noexcept(false)
    {
        printf("  ~Throwing throws while unwinding\n");
        fflush(stdout);
        throw 2;
    }
};

static void my_handler(void)
{
    printf("  my terminate handler runs\n");
    fflush(stdout);
    exit(9);
}

static void unwinding(void)
{
    Throwing t;
    printf("  throwing 1\n");
    fflush(stdout);
    throw 1;
}

int main(void)
{
    std::terminate_handler old = std::set_terminate(my_handler);
    printf("the old handler was %s, the current one is mine: %s\n", old ? "set" : "null", std::get_terminate() == my_handler ? "yes" : "no");
    /* A throw that is caught is not a terminate. */
    try {
        Throwing t;
        (void)t;
    } catch (int v) {
        printf("  a destructor's throw outside unwinding is caught normally: %d\n", v);
    }
    try {
        unwinding();
    } catch (int v) {
        printf("wrong: caught %d\n", v);
    }
    printf("not reached\n");
    return 0;
}
