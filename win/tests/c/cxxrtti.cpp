/* type_info: hash_code() (vcruntime140's __std_type_info_hash in the /MD
   builds), and what follows from it, the order in which an unordered_map
   keyed by std::type_index holds its types. Then typeid and dynamic_cast
   of an object whose virtual table pointer leads nowhere: the runtime
   takes the access violation and throws std::__non_rtti_object. The /MT
   build carries its own runtime's copy, so only the /MD builds test
   OpOS's. */
// toolchains: mt md md3
#include <stdio.h>
#include <exception>
#include <string>
#include <typeindex>
#include <typeinfo>
#include <unordered_map>
#include <vector>

struct A {};
struct B {};
class C {
  public:
    virtual ~C() {}
};
namespace space {
struct D {};
}

struct Poly {
    virtual ~Poly() {}
    int x;
};
struct Derived : Poly {};

/* An "object" whose virtual table pointer is 0x10: its RTTI pointer would
   be at 0x8, in the first page, which is never mapped. */
static void *bad_object[4] = {(void *)0x10, 0, 0, 0};
static Poly *volatile bad = reinterpret_cast<Poly *>(bad_object);

static void show(const char *what, const std::exception &e)
{
    printf("  %s: %s: %s\n", what, typeid(e).raw_name(), e.what());
}

#define HASH(T) printf("  %-24s %016llx\n", #T, (unsigned long long)typeid(T).hash_code())

int main()
{
    printf("== hash_code\n");
    HASH(int);
    HASH(double);
    HASH(char);
    HASH(A);
    HASH(C);
    HASH(space::D);
    HASH(A *);
    HASH(const char *);
    HASH(std::string);
    HASH(std::vector<int>);

    printf("== unordered_map<type_index> order\n");
    std::unordered_map<std::type_index, const char *> m;
    m[typeid(int)] = "int";
    m[typeid(double)] = "double";
    m[typeid(char)] = "char";
    m[typeid(A)] = "A";
    m[typeid(B)] = "B";
    m[typeid(C)] = "C";
    m[typeid(space::D)] = "D";
    m[typeid(std::string)] = "string";
    m[typeid(std::vector<int>)] = "vector<int>";
    printf(" ");
    for (auto &kv : m)
        printf(" %s", kv.second);
    printf("\n");

    printf("== RTTI of a bad object\n");
    try {
        printf("  typeid: %s\n", typeid(*bad).raw_name());
    } catch (std::bad_typeid &e) {
        show("typeid", e);
    }
    try {
        printf("  dynamic_cast to a pointer: %p\n", (void *)dynamic_cast<Derived *>(bad));
    } catch (std::bad_typeid &e) {
        show("dynamic_cast to a pointer", e);
    }
    try {
        printf("  dynamic_cast to a reference: %p\n", (void *)&dynamic_cast<Derived &>(*bad));
    } catch (std::bad_typeid &e) {
        show("dynamic_cast to a reference", e);
    } catch (std::bad_cast &e) {
        show("dynamic_cast to a reference", e);
    }
    try {
        printf("  dynamic_cast to void *: %p\n", dynamic_cast<void *>(bad));
    } catch (std::bad_typeid &e) {
        show("dynamic_cast to void *", e);
    }
    /* And of good ones, through the same functions. */
    Poly *good = new Derived;
    printf("  good: typeid %s, cast %s, to void * %s\n", typeid(*good).raw_name(), dynamic_cast<Derived *>(good) == good ? "yes" : "no",
           dynamic_cast<void *>(good) == good ? "yes" : "no");
    try {
        Poly plain;
        Poly *pp = &plain;
        (void)dynamic_cast<Derived &>(*pp);
        printf("  wrong: the cast worked\n");
    } catch (std::bad_cast &e) {
        show("a bad reference cast", e);
    }
    delete good;
    return 0;
}
