/* msvcp140.dll in a program: it loads, its functions work. */
// toolchains: md md3
#include <stdio.h>
#include <exception>
#include <stdexcept>
#include <new>

int main(void)
{
    printf("start\n");
    fflush(stdout);
    printf("uncaught: %d\n", (int)std::uncaught_exceptions());
    fflush(stdout);
    try {
        throw std::length_error("too long");
    } catch (const std::exception &e) {
        printf("caught: %s\n", e.what());
    }
    fflush(stdout);
    std::exception_ptr p;
    try {
        throw 5;
    } catch (...) {
        p = std::current_exception();
    }
    fflush(stdout);
    try {
        std::rethrow_exception(p);
    } catch (int v) {
        printf("rethrown: %d\n", v);
    }
    printf("done\n");
    return 0;
}
