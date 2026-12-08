/* type_info: hash_code() (vcruntime140's __std_type_info_hash in the /MD
   builds), and what follows from it, the order in which an unordered_map
   keyed by std::type_index holds its types. The /MT build carries its own
   runtime's copy, so only the /MD builds test OpOS's. */
// toolchains: mt md md3
#include <stdio.h>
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
    return 0;
}
