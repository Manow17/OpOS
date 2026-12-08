/* type_info::name(): the readable names of many kinds of types (built-in,
   scoped, anonymous namespaces, pointers, references, arrays, functions,
   members, templates), which vcruntime140 makes from the decorated names.
   Only the /MD builds: the /MT build carries its own runtime's copy, which
   tests nothing of OpOS's. */
// toolchains: md md3
#include <stdio.h>
#include <array>
#include <functional>
#include <map>
#include <memory>
#include <stdexcept>
#include <string>
#include <typeinfo>
#include <vector>

namespace a {
struct a {
    virtual ~a() {}
};
}
namespace {
struct Anon {};
namespace inner {
struct X {};
}
}
namespace outer {
namespace inner {
class K {};
struct L {
    struct Nested {};
};
}
}
struct S {
    int m;
    void f(int);
    int g() const;
};
union Un {
    int i;
    float f;
};
enum En { e1 };
enum class EC : short { x };
template <class T> struct Box {};
template <int N> struct Num {};
template <class T, int N> struct Pair2 {};
template <bool B> struct Flag {};
template <class... T> struct Pack {};
template <class T> struct Outer {
    struct In {};
};

#define NAME(...) printf("  %s\n", typeid(__VA_ARGS__).name())

int main()
{
    printf("== built-in\n");
    NAME(void);
    NAME(char);
    NAME(signed char);
    NAME(unsigned short);
    NAME(int);
    NAME(long);
    NAME(long long);
    NAME(unsigned long long);
    NAME(float);
    NAME(long double);
    NAME(bool);
    NAME(wchar_t);
    NAME(char16_t);
    NAME(decltype(nullptr));

    printf("== classes, unions, enums\n");
    NAME(a::a);
    NAME(Anon);
    NAME(inner::X);
    NAME(outer::inner::K);
    NAME(outer::inner::L::Nested);
    NAME(Un);
    NAME(En);
    NAME(EC);
    NAME(std::runtime_error);

    printf("== pointers, references, arrays\n");
    NAME(const S *);
    NAME(volatile S *);
    NAME(S *const *);
    NAME(int **);
    NAME(const char *const *);
    NAME(const void *);
    NAME(char[4]);
    NAME(int[2][3]);
    NAME(const char[5]);
    NAME(int(*)[4]);

    printf("== functions and members\n");
    NAME(void (*)(int));
    NAME(int (*)(void));
    NAME(void (*)(int, ...));
    NAME(S * (*)(S *, S *));
    NAME(void (*)(const char *, const char *));
    NAME(void (*)(const S &));
    NAME(void (*)(int &&));
    NAME(void (**)(int));
    NAME(int (*(*)(int))(double));
    NAME(void (*)(int[3]));
    NAME(void(int));
    NAME(int S::*);
    NAME(const int S::*);
    NAME(void (S::*)(int));
    NAME(int (S::*)() const);

    printf("== templates\n");
    NAME(Box<S *>);
    NAME(Box<Box<int>>);
    NAME(Box<void (*)(int)>);
    NAME(Num<-100000>);
    NAME(Pair2<S, 3>);
    NAME(Flag<true>);
    NAME(Pack<>);
    NAME(Pack<S, S, S>);
    NAME(Outer<int>::In);
    NAME(Box<Anon>);
    NAME(Box<a::a>);
    NAME(std::string);
    NAME(std::vector<std::string>);
    NAME(std::map<int, std::string>);
    NAME(std::unique_ptr<int>);
    NAME(std::function<void(int)>);
    NAME(std::array<int, 3>);
    NAME(std::vector<int>::iterator);

    printf("== the same name twice (cached)\n");
    const char *first = typeid(Box<S *>).name();
    printf("  %s\n", first == typeid(Box<S *>).name() ? "same pointer" : "different pointers");
    return 0;
}
