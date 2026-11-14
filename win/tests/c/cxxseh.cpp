/* A C++ exception and Windows' structured exception handling meet: the C++
   exception passes through a C-style function with `__try`/`__finally`
   (the termination handler runs, as an abnormal one), is seen by
   `__except` as the exception 0xE06D7363 with the C++ runtime's arguments,
   and a `__try` block inside a catch block works. MSVC only (MinGW's
   compiler has no `__try`). */
// toolchains: mt md md3
#include <windows.h>
#include <stdio.h>

struct Obj {
    const char *name;
    explicit Obj(const char *n) : name(n) { printf("  ctor %s\n", n); }
    ~Obj() { printf("  dtor %s\n", name); }
};

__declspec(noinline) static void throw_int(void)
{
    Obj o("thrower's local");
    throw 5;
}

/* No C++ objects here: `__try` cannot be used in a function that has them. */
__declspec(noinline) static void c_style(void (*f)(void))
{
    __try {
        printf("  in the __try block\n");
        f();
        printf("  not reached\n");
    } __finally {
        printf("  __finally runs, abnormal termination: %d\n", AbnormalTermination());
    }
}

__declspec(noinline) static void c_style_nested(void (*f)(void))
{
    __try {
        __try {
            f();
        } __finally {
            printf("  inner __finally: %d\n", AbnormalTermination());
        }
    } __finally {
        printf("  outer __finally: %d\n", AbnormalTermination());
    }
}

static void through_finally(void)
{
    printf("a C++ exception through __try/__finally:\n");
    try {
        c_style(throw_int);
    } catch (int v) {
        printf("  caught %d\n", v);
    }
    try {
        c_style_nested(throw_int);
    } catch (int v) {
        printf("  caught %d from two nested __finally blocks\n", v);
    }
}

static int cxx_filter(EXCEPTION_POINTERS *p)
{
    if (p->ExceptionRecord->ExceptionCode != 0xE06D7363)
        return EXCEPTION_CONTINUE_SEARCH;
    printf("  filter: the C++ exception code, %lu arguments, magic %s\n", p->ExceptionRecord->NumberParameters, p->ExceptionRecord->ExceptionInformation[0] == 0x19930520 ? "ok" : "no");
    return EXCEPTION_EXECUTE_HANDLER;
}

__declspec(noinline) static int look(void (*f)(void))
{
    int result = 0;
    __try {
        f();
    } __except (cxx_filter(GetExceptionInformation())) {
        printf("  __except block\n");
        result = 1;
    }
    return result;
}

static void seen_by_except(void)
{
    printf("__except sees a C++ exception:\n");
    printf("  result %d\n", look(throw_int));
}

/* Called from a catch block: a structured exception raised and taken. */
__declspec(noinline) static int raise_and_take(void)
{
    int result = 0;
    __try {
        printf("  a __try block called from the handler\n");
        RaiseException(0xE0001234, 0, 0, nullptr);
    } __except (GetExceptionCode() == 0xE0001234 ? EXCEPTION_EXECUTE_HANDLER : EXCEPTION_CONTINUE_SEARCH) {
        printf("  __except took the structured exception\n");
        result = 2;
    }
    return result;
}

__declspec(noinline) static int seh_in_handler(void (*f)(void))
{
    int result = 0;
    try {
        f();
    } catch (int v) {
        printf("  handler for %d\n", v);
        result = raise_and_take();
    }
    return result;
}

static void in_a_handler(void)
{
    printf("a __try block in a catch block:\n");
    printf("  result %d\n", seh_in_handler(throw_int));
}

__declspec(noinline) static void structured(void)
{
    Obj o("structured exception's local");
    RaiseException(0xE0004321, 0, 0, nullptr);
}

/* Has a C++ handler (and so no `__try`). */
__declspec(noinline) static int cxx_catch_all(void)
{
    try {
        structured();
    } catch (...) {
        printf("  catch (...) took a structured exception\n");
        return 1;
    }
    return 0;
}

__declspec(noinline) static int catch_all_does_not_take_it(void)
{
    int result = 0;
    __try {
        result = cxx_catch_all();
    } __except (EXCEPTION_EXECUTE_HANDLER) {
        printf("  only __except took the structured exception\n");
        result = 2;
    }
    return result;
}

static void structured_through_cxx(void)
{
    printf("a structured exception through C++ frames:\n");
    printf("  result %d\n", catch_all_does_not_take_it());
}

int main(void)
{
    through_finally();
    seen_by_except();
    in_a_handler();
    structured_through_cxx();
    printf("done\n");
    return 0;
}
