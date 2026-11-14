// C++ functions whose exception tables the cxxeh host tests read. The
// tests build this file with MSVC twice, as a DLL with the FH3 tables
// (`/d2FH4-`) and with the FH4 ones (the default), and check that both
// decode to the same states, try blocks and handlers. (`/EHs`, not
// `/EHsc`: with `c` the compiler assumes extern "C" functions never throw.)
#include <stdexcept>
#include <string>

#define EXPORT extern "C" __declspec(dllexport) __declspec(noinline)

struct T {
    int v;
    explicit T(int x);
    ~T();
};

__declspec(noinline) T::T(int x) : v(x) {}
__declspec(noinline) T::~T() { v = -1; }

struct Base {
    virtual ~Base() {}
};
struct Derived : Base {
    int d = 1;
};

EXPORT void may_throw(int x)
{
    if (x > 1000)
        throw x;
    if (x < -1000)
        throw std::runtime_error("negative");
}

EXPORT int f_locals(int x)
{
    T a(x);
    T b(x + 1);
    may_throw(x);
    T c(2);
    may_throw(x + 2);
    return a.v + b.v + c.v;
}

EXPORT int f_try(int x)
{
    try {
        may_throw(x);
    } catch (int v) {
        return v;
    }
    return 0;
}

EXPORT int f_handlers(int x)
{
    try {
        T t(x);
        may_throw(x);
    } catch (int &v) {
        return v;
    } catch (const std::exception &e) {
        return e.what()[0];
    } catch (Base *b) {
        return b ? 1 : 2;
    } catch (volatile long &) {
        return 3;
    } catch (const char *) {
        return 4;
    } catch (...) {
        return -1;
    }
    return 0;
}

EXPORT int f_nested(int x)
{
    int r = 0;
    try {
        T a(1);
        try {
            T b(2);
            may_throw(x);
            T b2(3);
            may_throw(x + 1);
        } catch (int) {
            T c(3);
            may_throw(x + 2);
            r = c.v;
        }
        T d(4);
        may_throw(x + 3);
    } catch (...) {
        r = -1;
    }
    return r;
}

EXPORT int f_try_in_catch(int x)
{
    try {
        may_throw(x);
    } catch (int v) {
        T in(v);
        try {
            may_throw(v);
        } catch (std::exception &) {
            return 1;
        } catch (int w) {
            try {
                may_throw(w + 1);
            } catch (...) {
                return 3;
            }
            return 2;
        }
    }
    return 0;
}

EXPORT int f_noexcept(int x) noexcept
{
    T a(x);
    may_throw(x);
    return a.v;
}

EXPORT int f_rethrow(int x)
{
    try {
        T a(x);
        may_throw(x);
    } catch (...) {
        T b(1);
        throw;
    }
    return 0;
}

EXPORT int f_objects(int x)
{
    T arr[3] = {T(1), T(2), T(3)};
    T *p = new T(x);
    may_throw(p->v);
    int r = T(4).v + T(5).v + arr[1].v;
    delete p;
    std::string s(static_cast<size_t>(x & 31), 'a');
    may_throw(static_cast<int>(s.size()));
    return r + static_cast<int>(s.size());
}

EXPORT int f_derived(int x)
{
    try {
        Derived d;
        may_throw(x + d.d);
    } catch (Derived &d) {
        return d.d;
    } catch (Base &) {
        return 2;
    }
    return 0;
}
