/* The Windows Runtime's strings, errors and activation, as games link them:
   the functions are taken from where the API sets lead. */
// libs: ole32 advapi32
#include <windows.h>
#include <stdio.h>
#include <string.h>

typedef struct Text *HS;
typedef struct {
    union {
        void *p;
        char room[24];
    } u;
} Header;

static HRESULT(WINAPI *create)(const WCHAR *, UINT32, HS *);
static HRESULT(WINAPI *refer)(const WCHAR *, UINT32, Header *, HS *);
static HRESULT(WINAPI *drop)(HS);
static HRESULT(WINAPI *dup)(HS, HS *);
static const WCHAR *(WINAPI *raw)(HS, UINT32 *);
static UINT32(WINAPI *length)(HS);
static BOOL(WINAPI *empty)(HS);
static HRESULT(WINAPI *hasnull)(HS, BOOL *);
static HRESULT(WINAPI *compare)(HS, HS, INT32 *);
static HRESULT(WINAPI *concat)(HS, HS, HS *);
static HRESULT(WINAPI *sub)(HS, UINT32, HS *);
static HRESULT(WINAPI *sublen)(HS, UINT32, UINT32, HS *);
static HRESULT(WINAPI *trims)(HS, HS, HS *);
static HRESULT(WINAPI *trime)(HS, HS, HS *);
static HRESULT(WINAPI *replace)(HS, HS, HS, HS *);
static HRESULT(WINAPI *prealloc)(UINT32, WCHAR **, void **);
static HRESULT(WINAPI *promote)(void *, HS *);
static HRESULT(WINAPI *delbuf)(void *);
static HRESULT(WINAPI *init)(int);
static void(WINAPI *uninit)(void);
static HRESULT(WINAPI *factory)(HS, const IID *, void **);
static HRESULT(WINAPI *activate)(HS, void **);
static HRESULT(WINAPI *getinfo)(void **);
static HRESULT(WINAPI *setinfo)(void *);
static BOOL(WINAPI *originate)(HRESULT, HS);
static BOOL(WINAPI *originatew)(HRESULT, UINT, const WCHAR *);
static BOOL(WINAPI *transform)(HRESULT, HRESULT, HS);
static HRESULT(WINAPI *apartment)(UINT64 *);

static void get(void *where, const char *set, const char *name)
{
    char dll[80];
    sprintf(dll, "api-ms-win-core-winrt-%sl1-1-0.dll", set);
    *(FARPROC *)where = GetProcAddress(LoadLibraryA(dll), name);
    if (!*(FARPROC *)where) {
        printf("%s is missing\n", name);
        ExitProcess(1);
    }
}

static HS made(const WCHAR *s)
{
    HS h = NULL;
    create(s, (UINT32)wcslen(s), &h);
    return h;
}

static void show(const char *what, HRESULT r, HS h)
{
    UINT32 n = 99;
    const WCHAR *s = raw(h, &n);
    printf("%s: %lx, %s %u [%ls]\n", what, r, h ? "a string" : "none", n, s);
    drop(h);
}

int main(void)
{
    static const IID factory_iid = {0x35, 0, 0, {0xC0, 0, 0, 0, 0, 0, 0, 0x46}};
    static const WCHAR text[] = L"Windows.None.Such";
    Header head;
    HS a, b, c, two;
    UINT32 n;
    WCHAR *buffer;
    void *v, *p;
    BOOL yes;
    INT32 order;
    UINT64 id = 0;
    HRESULT r;

    get(&create, "string-", "WindowsCreateString");
    get(&refer, "string-", "WindowsCreateStringReference");
    get(&drop, "string-", "WindowsDeleteString");
    get(&dup, "string-", "WindowsDuplicateString");
    get(&raw, "string-", "WindowsGetStringRawBuffer");
    get(&length, "string-", "WindowsGetStringLen");
    get(&empty, "string-", "WindowsIsStringEmpty");
    get(&hasnull, "string-", "WindowsStringHasEmbeddedNull");
    get(&compare, "string-", "WindowsCompareStringOrdinal");
    get(&concat, "string-", "WindowsConcatString");
    get(&sub, "string-", "WindowsSubstring");
    get(&sublen, "string-", "WindowsSubstringWithSpecifiedLength");
    get(&trims, "string-", "WindowsTrimStringStart");
    get(&trime, "string-", "WindowsTrimStringEnd");
    get(&replace, "string-", "WindowsReplaceString");
    get(&prealloc, "string-", "WindowsPreallocateStringBuffer");
    get(&promote, "string-", "WindowsPromoteStringBuffer");
    get(&delbuf, "string-", "WindowsDeleteStringBuffer");
    get(&init, "", "RoInitialize");
    get(&uninit, "", "RoUninitialize");
    get(&factory, "", "RoGetActivationFactory");
    get(&activate, "", "RoActivateInstance");
    get(&apartment, "", "RoGetApartmentIdentifier");
    get(&getinfo, "error-", "GetRestrictedErrorInfo");
    get(&setinfo, "error-", "SetRestrictedErrorInfo");
    get(&originate, "error-", "RoOriginateError");
    get(&originatew, "error-", "RoOriginateErrorW");
    get(&transform, "error-", "RoTransformError");

    a = (HS)1;
    r = create(L"abc", 3, &a);
    show("made", r, a);
    a = (HS)1;
    r = create(L"abc", 0, &a);
    show("of no length", r, a);
    a = (HS)1;
    r = create(NULL, 0, &a);
    show("of nothing", r, a);
    a = (HS)1;
    r = create(NULL, 3, &a);
    printf("of 3 from nowhere: %lx, %d\n", r, a == (HS)1);
    printf("to nowhere: %lx\n", create(L"abc", 3, NULL));

    r = refer(text, 17, &head, &a);
    printf("a reference: %lx, the header %d, the same text %d, length %u\n", r, (void *)a == (void *)&head, raw(a, NULL) == text, length(a));
    r = dup(a, &b);
    printf("its copy: %lx, another %d, its own text %d\n", r, a != b, raw(b, NULL) != text);
    r = dup(b, &c);
    printf("the copy's copy: %lx, the same %d\n", r, b == c);
    printf("dropped: %lx %lx %lx %lx\n", drop(a), drop(b), drop(c), drop(NULL));
    b = (HS)1;
    r = refer(text, 5, &head, &b);
    printf("a reference that does not end: %lx, %d\n", r, b == (HS)1);
    b = (HS)1;
    r = refer(text, 0, &head, &b);
    printf("one at no length: %lx, %d\n", r, b == NULL);
    r = refer(L"", 0, &head, &b);
    printf("an empty one: %lx, %d\n", r, b == NULL);
    r = refer(NULL, 2, &head, &b);
    printf("one to nowhere: %lx\n", r);
    r = refer(text, 17, NULL, &b);
    printf("one without a header: %lx\n", r);
    r = dup(NULL, &b);
    printf("a copy of none: %lx, %d\n", r, b == NULL);

    printf("empty: %d %d, length of none %u\n", empty(NULL), empty(a), length(NULL));
    create(L"a\0b", 3, &a);
    r = hasnull(a, &yes);
    printf("a zero inside: %lx %d", r, yes);
    two = made(L"b");
    r = hasnull(two, &yes);
    printf(", none %lx %d", r, yes);
    r = hasnull(NULL, &yes);
    printf(", of none %lx %d\n", r, yes);

    order = 9;
    r = compare(a, two, &order);
    printf("order: %lx %d", r, order);
    r = compare(two, a, &order);
    printf(", %lx %d", r, order);
    r = compare(NULL, NULL, &order);
    printf(", %lx %d", r, order);
    r = compare(NULL, a, &order);
    printf(", %lx %d, %lx\n", r, order, compare(a, two, NULL));
    drop(a);

    a = made(L"xxabxcxx");
    b = made(L"x");
    r = concat(a, b, &c);
    show("joined", r, c);
    r = concat(NULL, NULL, &c);
    show("nothing joined", r, c);
    r = sub(a, 2, &c);
    show("from 2", r, c);
    r = sub(a, 8, &c);
    show("from the end", r, c);
    c = NULL;
    r = sub(a, 9, &c);
    show("from behind", r, c);
    r = sublen(a, 2, 3, &c);
    show("3 from 2", r, c);
    c = NULL;
    r = sublen(a, 6, 3, &c);
    show("3 from 6", r, c);
    c = NULL;
    r = sublen(a, 2, 0xFFFFFFFF, &c);
    show("too many", r, c);
    r = trims(a, b, &c);
    show("start trimmed", r, c);
    r = trime(a, b, &c);
    show("end trimmed", r, c);
    c = NULL;
    r = trime(a, NULL, &c);
    show("trimmed of nothing", r, c);
    r = replace(a, b, two, &c);
    show("replaced", r, c);
    r = replace(a, b, NULL, &c);
    show("taken out", r, c);
    c = NULL;
    r = replace(a, NULL, b, &c);
    show("nothing replaced", r, c);

    r = prealloc(3, &buffer, &v);
    printf("a buffer: %lx, ends %d\n", r, buffer[3] == 0);
    memcpy(buffer, L"xyz", 6);
    c = NULL;
    r = promote(v, &c);
    show("a string of it", r, c);
    r = prealloc(3, &buffer, &v);
    memcpy(buffer, L"xyzw", 8);
    c = NULL;
    r = promote(v, &c);
    printf("written too far: %lx\n", r);
    buffer[3] = 0;
    printf("deleted: %lx %lx\n", delbuf(v), delbuf(NULL));
    v = (void *)1;
    r = prealloc(0, &buffer, &v);
    printf("an empty buffer: %lx, %d, %d\n", r, v == NULL, buffer && !*buffer);
    c = (HS)1;
    r = promote(v, &c);
    printf("a string of that: %lx, %d\n", r, c == NULL);

    p = (void *)1;
    refer(text, 17, &head, &c);
    r = factory(c, &factory_iid, &p);
    printf("before RoInitialize: %lx, %d\n", r, p == NULL);
    printf("initialized: %lx", init(1));
    printf(", again %lx, otherwise %lx, wrong %lx\n", init(1), init(0), init(7));
    p = (void *)1;
    r = factory(c, &factory_iid, &p);
    printf("a class nobody has: %lx, %d\n", r, p == NULL);
    p = (void *)1;
    r = factory(NULL, &factory_iid, &p);
    printf("without a name: %lx, %d\n", r, p == NULL);
    p = (void *)1;
    r = activate(c, &p);
    printf("an object of it: %lx, %d\n", r, p == NULL);
    r = apartment(&id);
    printf("the apartment: %lx, %d\n", r, id != 0);
    uninit();
    uninit();

    setinfo(NULL);
    p = (void *)1;
    r = getinfo(&p);
    printf("no error: %lx, %d\n", r, p == NULL);
    printf("not an error: %d %d\n", originate(S_OK, c), originatew(S_FALSE, 0, NULL));
    printf("transformed to the same: %d, no errors %d\n", transform(E_FAIL, E_FAIL, c), transform(S_OK, S_FALSE, c));
    setinfo(NULL);
    drop(a);
    drop(b);
    drop(two);
    n = 0;
    return (int)n;
}
