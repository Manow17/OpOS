/* C++ exceptions in a program that carries its own C++ runtime: MSVC /MT
   (libvcruntime's frame handler and `_CxxThrowException`) and MinGW g++
   -static (libgcc's unwinder and libstdc++'s `__cxa_throw`). Both need only
   the system's exception functions (RaiseException, RtlLookupFunctionEntry,
   RtlVirtualUnwind, RtlUnwindEx, RtlRestoreContext...). The /MD build is
   left out: it uses vcruntime140's own handlers. Every build runs on
   Windows and in OpOS, and the outputs are compared.

   Covered: a throw caught by value, by reference, by a base class, by
   pointer and by `...`; the handler that matches first; `throw;`; an
   exception thrown inside a catch block (from the block itself, and
   through a nested try); an exception passing through functions that have
   handlers for other types; standard exceptions; an exception thrown in
   another thread. The order of destructors is in cxxunwind.cpp. */
// toolchains: mt md md3 mingw-msvcrt mingw-ucrt
#include <windows.h>
#include <stdio.h>
#include <string.h>
#include <exception>
#include <stdexcept>
#include <typeinfo>
#include <new>
#include <string>
#include <vector>

#define NOINLINE __declspec(noinline)

struct Base {
    virtual ~Base() {}
    virtual const char *name() const { return "Base"; }
};

struct Derived : Base {
    int extra;
    explicit Derived(int e = 7) : extra(e) {}
    const char *name() const override { return "Derived"; }
};

struct MoreDerived : Derived {
    MoreDerived() : Derived(9) {}
    const char *name() const override { return "MoreDerived"; }
};

struct Other {
    int code;
};

/* Two bases: a catch by the second one has to adjust the pointer. */
struct Left {
    int left = 1;
    virtual ~Left() {}
};
struct Right {
    int right = 2;
    virtual ~Right() {}
};
struct Both : Left, Right {
    int both = 3;
};

struct Counted {
    static int copies, moves;
    int v;
    explicit Counted(int x) : v(x) {}
    Counted(const Counted &o) : v(o.v) { copies++; }
    Counted(Counted &&o) noexcept : v(o.v) { moves++; }
};
int Counted::copies, Counted::moves;

NOINLINE static void throw_int(int v)
{
    throw v;
}

NOINLINE static void throw_derived(void)
{
    throw Derived(5);
}

NOINLINE static void throw_more(void)
{
    throw MoreDerived();
}

NOINLINE static void throw_both(void)
{
    throw Both();
}

static void by_value(void)
{
    printf("by value:\n");
    try {
        throw_int(42);
    } catch (int v) {
        printf("  int %d\n", v);
    }
    try {
        throw 2.5;
    } catch (double d) {
        printf("  double %g\n", d);
    }
    try {
        throw 'x';
    } catch (char c) {
        printf("  char %c\n", c);
    }
    try {
        throw "a string literal";
    } catch (const char *s) {
        printf("  const char * %s\n", s);
    }
    try {
        throw Other{11};
    } catch (Other o) {
        printf("  Other %d\n", o.code);
    }
    try {
        throw 3000000000u;
    } catch (unsigned u) {
        printf("  unsigned %u\n", u);
    }
    try {
        throw 123456789012345LL;
    } catch (long long v) {
        printf("  long long %lld\n", v);
    }
    /* Only the exact type matches a scalar: int is not long. */
    try {
        try {
            throw 5;
        } catch (long) {
            printf("  wrong: long took an int\n");
        } catch (short) {
            printf("  wrong: short took an int\n");
        }
    } catch (int v) {
        printf("  int %d passed the handlers for long and short\n", v);
    }
    Counted::copies = Counted::moves = 0;
    try {
        throw Counted(6);
    } catch (Counted c) {
        printf("  Counted %d (copies+moves in the throw and the handler: %s)\n", c.v, Counted::copies + Counted::moves >= 1 ? "at least one" : "none");
    }
}

static void by_reference(void)
{
    printf("by reference:\n");
    try {
        throw Other{1};
    } catch (Other &o) {
        o.code += 10;
        printf("  Other& %d\n", o.code);
    }
    try {
        throw Other{2};
    } catch (const Other &o) {
        printf("  const Other& %d\n", o.code);
    }
    /* The object a reference sees is the thrown one: a change survives a
       rethrow. */
    try {
        try {
            throw Other{3};
        } catch (Other &o) {
            o.code = 33;
            throw;
        }
    } catch (Other &o) {
        printf("  the outer handler sees %d\n", o.code);
    }
    /* By value the handler has its own copy; the rethrown one is the
       original. */
    try {
        try {
            throw Other{4};
        } catch (Other o) {
            o.code = 44;
            throw;
        }
    } catch (Other &o) {
        printf("  after a copy was changed, the outer handler sees %d\n", o.code);
    }
    /* `throw e;` throws the copy. */
    try {
        try {
            throw Other{5};
        } catch (Other &o) {
            o.code = 55;
            throw o;
        }
    } catch (Other &o) {
        printf("  throw o: the outer handler sees %d\n", o.code);
    }
}

static void by_base(void)
{
    printf("by base class:\n");
    try {
        throw_derived();
    } catch (Base &b) {
        printf("  Base& names it %s\n", b.name());
        Derived *d = dynamic_cast<Derived *>(&b);
        printf("  dynamic_cast to Derived: %s, extra %d\n", d ? "yes" : "no", d ? d->extra : -1);
    }
    try {
        throw_more();
    } catch (Derived &d) {
        printf("  Derived& names it %s, extra %d\n", d.name(), d.extra);
    } catch (Base &) {
        printf("  wrong: Base took it first\n");
    }
    try {
        throw_more();
    } catch (Base &b) {
        printf("  Base& named it %s\n", b.name());
    }
    try {
        throw_derived();
    } catch (Base b) {
        printf("  Base by value (sliced): %s\n", b.name());
    }
    try {
        throw_derived();
    } catch (Other &) {
        printf("  wrong: Other took a Derived\n");
    } catch (Base &b) {
        printf("  skipped Other, Base& %s\n", b.name());
    }
    /* A pointer: the derived pointer converts to a base pointer. */
    Derived object(21);
    try {
        throw &object;
    } catch (Base *b) {
        printf("  Base* %s\n", b->name());
    }
    try {
        throw (const char *)nullptr;
    } catch (const char *s) {
        printf("  null const char * %s\n", s ? "not null" : "is null");
    }
    /* The second base of a multiple inheritance: the handler's pointer
       is adjusted. */
    try {
        throw_both();
    } catch (Right &r) {
        printf("  Right& right %d (adjusted to the base: %s)\n", r.right, dynamic_cast<Both *>(&r) ? "yes" : "no");
    }
    try {
        throw_both();
    } catch (Left &l) {
        printf("  Left& left %d\n", l.left);
    }
}

static void catch_all(void)
{
    printf("catch (...):\n");
    try {
        throw_int(1);
    } catch (...) {
        printf("  caught an int\n");
    }
    try {
        throw_derived();
    } catch (...) {
        printf("  caught a Derived\n");
    }
    try {
        throw_int(2);
    } catch (Other &) {
        printf("  wrong: Other took an int\n");
    } catch (...) {
        printf("  skipped Other, caught the int\n");
    }
    try {
        try {
            throw_int(3);
        } catch (...) {
            printf("  rethrown from catch (...)\n");
            throw;
        }
    } catch (int v) {
        printf("  the outer handler sees int %d\n", v);
    }
}

static void rethrow(void)
{
    printf("rethrow:\n");
    int levels = 0;
    try {
        try {
            try {
                throw_int(7);
            } catch (int) {
                levels++;
                throw;
            }
        } catch (int) {
            levels++;
            throw;
        }
    } catch (int v) {
        levels++;
        printf("  int %d rethrown through %d handlers\n", v, levels);
    }
    /* The handler's own variable goes on being the same exception. */
    try {
        try {
            throw Derived(8);
        } catch (Base &b) {
            Base *first = &b;
            try {
                throw;
            } catch (Base &again) {
                printf("  the rethrown exception is the same object: %s\n", first == &again ? "yes" : "no");
            }
        }
    } catch (...) {
        printf("  wrong: the exception escaped\n");
    }
}

/* ------------------------------------------- an exception in a handler -- */

NOINLINE static void throw_from_handler(void)
{
    try {
        throw_int(1);
    } catch (int v) {
        printf("  handler for %d throws a Derived\n", v);
        throw Derived(v + 1);
    }
}

NOINLINE static void handler_with_inner_try(void)
{
    try {
        throw_int(2);
    } catch (int v) {
        try {
            throw Other{v * 10};
        } catch (Other &o) {
            printf("  inner handler took Other %d\n", o.code);
        }
        printf("  the outer handler goes on after the inner one\n");
    }
}

NOINLINE static void inner_passes_to_caller(void)
{
    try {
        throw_int(3);
    } catch (int v) {
        try {
            throw Other{v};
        } catch (int) {
            printf("  wrong: int took an Other\n");
        }
    }
}

static void exception_in_handler(void)
{
    printf("an exception in a catch block:\n");
    try {
        throw_from_handler();
    } catch (Derived &d) {
        printf("  the caller catches Derived %d\n", d.extra);
    }
    handler_with_inner_try();
    try {
        inner_passes_to_caller();
    } catch (Other &o) {
        printf("  the caller catches Other %d (the first exception is gone)\n", o.code);
    }
    /* A throw from a handler inside a handler, three deep. */
    try {
        try {
            try {
                throw_int(1);
            } catch (int v) {
                throw v + 1;
            }
        } catch (int v) {
            throw v + 1;
        }
    } catch (int v) {
        printf("  three levels: %d\n", v);
    }
    /* A handler that throws the same object it caught, by `throw;` after an
       inner exception was handled. */
    try {
        try {
            throw_int(9);
        } catch (int) {
            try {
                throw_derived();
            } catch (Base &) {
                printf("  inner handled\n");
            }
            throw;
        }
    } catch (int v) {
        printf("  `throw;` after an inner exception was handled: int %d\n", v);
    }
}

/* Each level catches, and handles by calling the next level inside its
   handler: the handlers are all active at once (their frames stay on the
   stack). A throw at the bottom leaves through all of them. */
NOINLINE static int handlers_in_handlers(int n)
{
    try {
        throw n;
    } catch (int v) {
        if (v == 40)
            throw std::string("from the 40th handler");
        return handlers_in_handlers(v + 1) + 1;
    }
}

NOINLINE static int handlers_that_return(int n)
{
    try {
        throw n;
    } catch (int v) {
        if (v == 0)
            return 0;
        return handlers_that_return(v - 1) + 1;
    }
}

static void deep_handlers(void)
{
    printf("handlers inside handlers:\n");
    printf("  40 levels, returning: %d\n", handlers_that_return(40));
    try {
        handlers_in_handlers(0);
    } catch (std::string &s) {
        printf("  caught \"%s\" through 40 active handlers\n", s.c_str());
    }
    /* And once more, so that nothing was left behind. */
    printf("  again: %d\n", handlers_that_return(25));
}

/* ------------------------------------- through functions with handlers -- */

NOINLINE static int level3(int what)
{
    try {
        if (what == 0)
            throw_int(30);
        if (what == 1)
            throw_derived();
        if (what == 2)
            throw Other{32};
        return what;
    } catch (double) {
        printf("  level3: wrong\n");
        return -3;
    }
}

NOINLINE static int level2(int what)
{
    try {
        int r = level3(what);
        printf("  level2: level3 returned %d\n", r);
        return r;
    } catch (Other &o) {
        printf("  level2 handles Other %d\n", o.code);
        return -2;
    }
}

NOINLINE static int level1(int what)
{
    try {
        return level2(what);
    } catch (Base &b) {
        printf("  level1 handles %s\n", b.name());
        return -1;
    }
}

static void nested_functions(void)
{
    printf("nested functions:\n");
    for (int what = 0; what < 4; what++) {
        try {
            printf("  case %d: level1 returned %d\n", what, level1(what));
        } catch (int v) {
            printf("  case %d: main handles int %d\n", what, v);
        }
    }
}

/* ---------------------------------------------------------- stress -- */

/* Where the stack is (an address in a callee's frame). */
NOINLINE static const char *stack_here(void)
{
    volatile char c = 0;
    return (const char *)&c;
}

NOINLINE static void deep(int n)
{
    if (n == 0)
        throw_int(1000);
    deep(n - 1);
}

static void many(void)
{
    printf("many throws:\n");
    int sum = 0;
    for (int i = 0; i < 2000; i++) {
        try {
            if (i % 3 == 0)
                throw_int(i);
            else if (i % 3 == 1)
                throw_derived();
            else
                throw Other{i};
        } catch (int v) {
            sum += v;
        } catch (Base &b) {
            sum += 1;
            (void)b;
        } catch (Other &o) {
            sum += o.code & 1;
        }
    }
    printf("  2000 throws, sum %d\n", sum);
    const char *before = stack_here();
    int caught = 0;
    for (int i = 0; i < 20; i++) {
        try {
            deep(150);
        } catch (int v) {
            caught += v;
        }
    }
    printf("  20 throws from 150 calls down: %d; the stack is where it was: %s\n", caught, before == stack_here() ? "yes" : "no");
}

/* ------------------------------------------- the standard exceptions -- */

NOINLINE static void standard(void)
{
    printf("standard exceptions:\n");
    try {
        throw std::runtime_error("a runtime error");
    } catch (std::exception &e) {
        printf("  std::exception& %s\n", e.what());
    }
    try {
        throw std::logic_error("a logic error");
    } catch (std::runtime_error &) {
        printf("  wrong: runtime_error took a logic_error\n");
    } catch (std::logic_error &e) {
        printf("  std::logic_error& %s\n", e.what());
    }
    try {
        std::vector<int> v(3);
        v.at(5) = 1;
    } catch (std::out_of_range &) {
        printf("  vector::at: out_of_range\n");
    }
    try {
        std::string s("abc");
        (void)s.substr(10);
    } catch (std::out_of_range &) {
        printf("  string::substr: out_of_range\n");
    }
    try {
        Base *b = new Derived;
        Base &r = *b;
        try {
            (void)dynamic_cast<MoreDerived &>(r);
            printf("  wrong: the cast worked\n");
        } catch (std::bad_cast &) {
            printf("  dynamic_cast to a reference: bad_cast\n");
        }
        delete b;
    } catch (...) {
        printf("  wrong: something else\n");
    }
    try {
        Base *p = nullptr;
        (void)typeid(*p);
        printf("  wrong: typeid of a null pointer worked\n");
    } catch (std::bad_typeid &) {
        printf("  typeid(*null): bad_typeid\n");
    }
    try {
        std::string s;
        s.reserve((size_t)-1 / 2);
        printf("  wrong: reserve worked\n");
    } catch (std::length_error &) {
        printf("  string::reserve: length_error\n");
    } catch (std::bad_alloc &) {
        printf("  string::reserve: bad_alloc\n");
    }
    try {
        volatile size_t huge = (size_t)-1 / 4;
        char *p = new char[huge];
        printf("  wrong: new worked %p\n", (void *)p);
    } catch (std::bad_alloc &) {
        printf("  new of a huge size: bad_alloc\n");
    }
    try {
        volatile size_t huge = (size_t)-1 / 4;
        char *p = new (std::nothrow) char[huge];
        printf("  nothrow new: %s\n", p ? "memory" : "null");
    } catch (...) {
        printf("  wrong: nothrow new threw\n");
    }
    /* Exceptions that pass through std algorithms. */
    try {
        std::vector<int> v{3, 1, 2};
        int n = 0;
        for (int x : v) {
            if (++n == 2)
                throw x;
        }
    } catch (int x) {
        printf("  thrown from a loop over a vector: %d\n", x);
    }
}

/* ------------------------------------------------------------ threads -- */

static DWORD WINAPI thread_main(void *arg)
{
    int id = (int)(INT_PTR)arg;
    int sum = 0;
    for (int i = 0; i < 200; i++) {
        try {
            if (i & 1)
                throw_int(i + id);
            else
                throw_derived();
        } catch (int v) {
            sum += v;
        } catch (Base &) {
            sum += 1;
        }
    }
    return (DWORD)sum;
}

static void threads(void)
{
    printf("another thread:\n");
    HANDLE h[3];
    for (int i = 0; i < 3; i++)
        h[i] = CreateThread(nullptr, 0, thread_main, (void *)(INT_PTR)(i * 1000), 0, nullptr);
    for (int i = 0; i < 3; i++) {
        WaitForSingleObject(h[i], INFINITE);
        DWORD sum = 0;
        GetExitCodeThread(h[i], &sum);
        printf("  thread %d: sum %lu\n", i, (unsigned long)sum);
        CloseHandle(h[i]);
    }
    /* An exception thrown here while another thread's is being handled is
       its own. */
    try {
        throw_int(77);
    } catch (int v) {
        HANDLE t = CreateThread(nullptr, 0, thread_main, (void *)(INT_PTR)5, 0, nullptr);
        WaitForSingleObject(t, INFINITE);
        CloseHandle(t);
        try {
            throw;
        } catch (int again) {
            printf("  this thread's exception is still int %d (was %d)\n", again, v);
        }
    }
}

int main(void)
{
    by_value();
    by_reference();
    by_base();
    catch_all();
    rethrow();
    exception_in_handler();
    nested_functions();
    deep_handlers();
    many();
    standard();
    threads();
    printf("done\n");
    return 0;
}
