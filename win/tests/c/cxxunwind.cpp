/* Destructors while an exception unwinds the stack: which run, and in what
   order (printed), for locals of the frames being left, for objects that
   were only partly built (members, array elements, `new`), for the
   exception object itself, for temporaries, and for a destructor that
   throws and catches inside while another exception is on its way.
   MSVC /MT and MinGW g++ -static, compared with Windows (the order the
   compiler chose is what both show). */
// toolchains: mt md md3 mingw-msvcrt mingw-ucrt
#include <stdio.h>
#include <string.h>
#include <exception>
#include <new>

#define NOINLINE __declspec(noinline)

struct T {
    const char *name;
    explicit T(const char *n) : name(n) { printf("  ctor %s\n", n); }
    T(const T &o) : name(o.name) { printf("  copy %s\n", name); }
    ~T() { printf("  dtor %s\n", name); }
};

NOINLINE static void thrower(int v)
{
    throw v;
}

/* ------------------------------------------------- locals in the frames -- */

NOINLINE static void inner(void)
{
    T c("c");
    thrower(3);
    printf("  not reached\n");
}

NOINLINE static void middle(void)
{
    T b1("b1");
    {
        T b2("b2");
        inner();
    }
    printf("  not reached\n");
}

NOINLINE static void outer(void)
{
    T a("a");
    try {
        middle();
    } catch (int v) {
        printf("  caught %d\n", v);
    }
    printf("  after the handler\n");
}

static void locals(void)
{
    printf("locals of the frames left:\n");
    outer();
    printf("  outer returned\n");
}

/* ------------------------------------------------- the exception object -- */

struct E {
    int id;
    explicit E(int i) : id(i) { printf("  E(%d) made\n", id); }
    E(const E &o) : id(o.id + 100) { printf("  E(%d) copied from E(%d)\n", id, o.id); }
    ~E() { printf("  E(%d) destroyed\n", id); }
};

static void exception_object(void)
{
    printf("the exception object:\n");
    try {
        throw E(1);
    } catch (E &e) {
        printf("  by reference: E(%d)\n", e.id);
    }
    printf("  after the reference handler\n");
    try {
        throw E(2);
    } catch (E e) {
        printf("  by value: E(%d)\n", e.id);
    }
    printf("  after the value handler\n");
    try {
        try {
            throw E(3);
        } catch (E &e) {
            printf("  rethrowing E(%d)\n", e.id);
            throw;
        }
    } catch (E &e) {
        printf("  outer: E(%d)\n", e.id);
    }
    printf("  after the rethrow\n");
    try {
        throw E(4);
    } catch (...) {
        printf("  in catch (...)\n");
    }
    printf("  after catch (...)\n");
}

/* ------------------------------------------------ partly built objects -- */

struct Members {
    T first;
    T second;
    explicit Members(bool fail) : first("first"), second("second")
    {
        if (fail)
            throw 7;
        printf("  Members built\n");
    }
    ~Members() { printf("  ~Members\n"); }
};

struct SecondFails {
    T first;
    struct Bad {
        Bad() { printf("  Bad throws\n"); throw 8; }
    } bad;
    T third;
    SecondFails() : first("sf-first"), bad(), third("sf-third") {}
    ~SecondFails() { printf("  ~SecondFails\n"); }
};

struct Base1 {
    Base1() { printf("  Base1\n"); }
    ~Base1() { printf("  ~Base1\n"); }
};
struct Derived1 : Base1 {
    T member;
    Derived1() : member("d-member") { printf("  Derived1 throws\n"); throw 9; }
    ~Derived1() { printf("  ~Derived1\n"); }
};

static int built;

struct Elem {
    int n;
    Elem() : n(built++)
    {
        if (n == 3) {
            printf("  Elem %d throws\n", n);
            throw n;
        }
        printf("  Elem %d\n", n);
    }
    ~Elem() { printf("  ~Elem %d\n", n); }
};

struct Heap {
    Heap() { printf("  Heap throws\n"); throw 10; }
    static void *operator new(size_t n)
    {
        printf("  Heap::operator new(%u)\n", (unsigned)n);
        return ::operator new(n);
    }
    static void operator delete(void *p)
    {
        printf("  Heap::operator delete\n");
        ::operator delete(p);
    }
};

static void partly_built(void)
{
    printf("partly built objects:\n");
    try {
        Members m(true);
    } catch (int v) {
        printf("  caught %d (no ~Members: it was never built)\n", v);
    }
    try {
        Members m(false);
        printf("  Members used\n");
    } catch (int) {
        printf("  wrong\n");
    }
    try {
        SecondFails s;
    } catch (int v) {
        printf("  caught %d\n", v);
    }
    try {
        Derived1 d;
    } catch (int v) {
        printf("  caught %d\n", v);
    }
    try {
        built = 0;
        Elem array[6];
    } catch (int v) {
        printf("  array: caught %d\n", v);
    }
    try {
        Heap *h = new Heap;
        printf("  wrong: %p\n", (void *)h);
    } catch (int v) {
        printf("  new: caught %d\n", v);
    }
}

/* ------------------------------------------------ temporaries and loops -- */

NOINLINE static int use(const T &, const T &)
{
    printf("  use throws\n");
    throw 11;
}

static void temporaries(void)
{
    printf("temporaries and loops:\n");
    try {
        use(T("t1"), T("t2"));
    } catch (int v) {
        printf("  caught %d after the temporaries\n", v);
    }
    try {
        for (int i = 0; i < 5; i++) {
            char name[8];
            snprintf(name, sizeof name, "loop%d", i);
            T t(name);
            if (i == 2)
                thrower(i);
        }
    } catch (int v) {
        printf("  loop: caught %d\n", v);
    }
}

/* ---------------------------------------------- constructors with try -- */

struct Guarded {
    T member;
    Guarded() try : member("guarded-member") {
        printf("  Guarded body throws\n");
        throw 12;
    } catch (int v) {
        printf("  function-try-block handler sees %d (member destroyed first: see above)\n", v);
    }
};

static void function_try_block(void)
{
    printf("function try block:\n");
    try {
        Guarded g;
        printf("  wrong: constructed\n");
    } catch (int v) {
        printf("  the handler's exception reaches the caller: %d\n", v);
    }
}

/* ------------------------------ a destructor that handles its own throw -- */

struct Careful {
    const char *name;
    explicit Careful(const char *n) : name(n) {}
    ~Careful()
    {
        printf("  ~Careful %s: %d uncaught\n", name, (int)std::uncaught_exceptions());
        try {
            throw 13;
        } catch (int v) {
            printf("  ~Careful %s handles its own %d: %d uncaught\n", name, v, (int)std::uncaught_exceptions());
        }
    }
};

NOINLINE static void with_careful(void)
{
    Careful c1("one");
    T t("between");
    Careful c2("two");
    thrower(14);
}

static void destructor_throws_inside(void)
{
    printf("a destructor that throws and catches while unwinding:\n");
    try {
        with_careful();
    } catch (int v) {
        printf("  caught %d: %d uncaught\n", v, (int)std::uncaught_exceptions());
    }
    printf("  normal path: ");
    {
        Careful c("normal");
    }
}

/* --------------------------------------- several exceptions in a row -- */

NOINLINE static void cleanup_and_throw(int n)
{
    T t("cleanup");
    thrower(n);
}

static void one_after_another(void)
{
    printf("one after another:\n");
    for (int i = 0; i < 3; i++) {
        try {
            cleanup_and_throw(i);
        } catch (int v) {
            printf("  caught %d\n", v);
        }
    }
    /* A handler that throws a new exception: the first one is over; the
       locals around the try are cleaned up for the second. */
    try {
        T outside("outside");
        try {
            T inside("inside");
            thrower(20);
        } catch (int v) {
            T in_handler("in-handler");
            printf("  handler for %d throws %d\n", v, v + 1);
            thrower(v + 1);
        }
    } catch (int v) {
        printf("  caught %d\n", v);
    }
}

int main(void)
{
    locals();
    exception_object();
    partly_built();
    temporaries();
    function_try_block();
    destructor_throws_inside();
    one_after_another();
    printf("done\n");
    return 0;
}
