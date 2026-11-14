/* A `noexcept` function that throws: the exception does not leave it,
   `std::terminate` is called there. Compared with Windows: the output up
   to that point and how the process ends. The first part checks that a
   noexcept function may throw and catch inside itself, and that one that
   does not throw is not in the way. */
// toolchains: mt md md3 mingw-msvcrt mingw-ucrt
#include <stdio.h>

static int inside(int v) noexcept
{
    try {
        if (v > 0)
            throw v;
    } catch (int w) {
        return w * 2;
    }
    return 0;
}

static void violates(int v) noexcept
{
    printf("  about to throw out of a noexcept function\n");
    fflush(stdout);
    throw v;
}

int main(void)
{
    printf("a noexcept function handling its own exception: %d %d\n", inside(0), inside(21));
    try {
        printf("before\n");
        fflush(stdout);
        violates(5);
        printf("not reached\n");
    } catch (int v) {
        printf("wrong: the exception left the noexcept function: %d\n", v);
    }
    return 0;
}
