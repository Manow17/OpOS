/* An exception nothing catches: `std::terminate` is called and ends the
   process. The exit code is what is compared with Windows (MSVC's default
   handler ends in `abort`, libstdc++'s prints "terminate called after
   throwing..." to standard error first). The destructors of the frames
   between the throw and `main` do not run when no handler is found. */
// toolchains: mt md md3 mingw-msvcrt mingw-ucrt
#include <stdio.h>

struct Guard {
    ~Guard() { printf("  ~Guard (runs on Windows only if the frames are unwound)\n"); }
};

static void thrower(void)
{
    Guard g;
    throw 42;
}

int main(void)
{
    printf("before the throw\n");
    fflush(stdout);
    thrower();
    printf("not reached\n");
    return 0;
}
