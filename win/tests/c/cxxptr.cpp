/* Exceptions that outlive their catch block: `std::current_exception`,
   `std::exception_ptr`, `std::rethrow_exception`, `std::make_exception_ptr`
   and nested exceptions. The runtimes copy the exception (MSVC) or count
   references to it (libstdc++) and throw it again later, possibly in
   another thread. */
// toolchains: mt md md3 mingw-msvcrt mingw-ucrt
#include <windows.h>
#include <stdio.h>
#include <exception>
#include <stdexcept>
#include <string>

struct Tagged {
    int tag;
    explicit Tagged(int t) : tag(t) {}
};

static std::exception_ptr keep(int what)
{
    try {
        if (what == 0)
            throw Tagged(7);
        if (what == 1)
            throw std::runtime_error("kept runtime_error");
        throw 3.5;
    } catch (...) {
        return std::current_exception();
    }
}

static void saved(void)
{
    printf("saved exceptions:\n");
    std::exception_ptr empty;
    printf("  an empty pointer is %s\n", empty ? "set" : "empty");
    std::exception_ptr a = keep(0), b = keep(1), c = keep(2);
    printf("  three kept: %s\n", a && b && c ? "all set" : "wrong");
    std::exception_ptr copy = a;
    printf("  copies compare equal: %s, different exceptions do not: %s\n", copy == a ? "yes" : "no", a != b ? "yes" : "no");
    try {
        std::rethrow_exception(a);
    } catch (Tagged &t) {
        printf("  rethrown Tagged %d\n", t.tag);
    }
    try {
        std::rethrow_exception(b);
    } catch (std::exception &e) {
        printf("  rethrown std::exception: %s\n", e.what());
    }
    try {
        std::rethrow_exception(c);
    } catch (double d) {
        printf("  rethrown double %g\n", d);
    }
    /* Again: the saved exception can be thrown any number of times. */
    for (int i = 0; i < 3; i++) {
        try {
            std::rethrow_exception(a);
        } catch (Tagged &t) {
            printf("  again %d: Tagged %d\n", i, t.tag);
        }
    }
    std::exception_ptr made = std::make_exception_ptr(std::string("made"));
    try {
        std::rethrow_exception(made);
    } catch (std::string &s) {
        printf("  make_exception_ptr: %s\n", s.c_str());
    }
    try {
        std::rethrow_exception(std::make_exception_ptr(std::logic_error("logic")));
    } catch (std::logic_error &e) {
        printf("  make_exception_ptr(logic_error): %s\n", e.what());
    }
}

static std::exception_ptr in_thread;

static DWORD WINAPI thread_main(void *)
{
    try {
        throw std::runtime_error("from another thread");
    } catch (...) {
        in_thread = std::current_exception();
    }
    return 0;
}

static void across_threads(void)
{
    printf("across threads:\n");
    HANDLE h = CreateThread(nullptr, 0, thread_main, nullptr, 0, nullptr);
    WaitForSingleObject(h, INFINITE);
    CloseHandle(h);
    try {
        std::rethrow_exception(in_thread);
    } catch (std::runtime_error &e) {
        printf("  the thread's exception, thrown here: %s\n", e.what());
    }
}

static void level2(void)
{
    try {
        throw std::runtime_error("inner");
    } catch (...) {
        std::throw_with_nested(std::logic_error("outer"));
    }
}

static void print_nested(const std::exception &e, int depth)
{
    printf("  %*s%s\n", depth * 2, "", e.what());
    try {
        std::rethrow_if_nested(e);
    } catch (const std::exception &inner) {
        print_nested(inner, depth + 1);
    }
}

static void nested(void)
{
    printf("nested exceptions:\n");
    try {
        level2();
    } catch (const std::exception &e) {
        print_nested(e, 0);
    }
}

static void current_in_flight(void)
{
    printf("current_exception outside a handler: %s\n", std::current_exception() ? "set" : "empty");
    try {
        throw 11;
    } catch (int) {
        std::exception_ptr p = std::current_exception();
        printf("  in a handler: %s\n", p ? "set" : "empty");
    }
    printf("  after it: %s\n", std::current_exception() ? "set" : "empty");
}

int main(void)
{
    saved();
    across_threads();
    nested();
    current_in_flight();
    printf("done\n");
    return 0;
}
