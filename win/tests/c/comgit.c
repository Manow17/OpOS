/* The global interface table and agile references: objects kept for other
   apartments, on two threads that wait for each other. */
// libs: ole32 uuid
#include "helpers/comobj.h"
#include "helpers/comcustom.h"

NAMED(CLSID_TABLE, 0x00000323, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46);
NAMED(IID_TABLE, 0x00000146, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46);
NAMED(IID_REFERENCE, 0xC03F6A43, 0x65A4, 0x9818, 0x98, 0x7E, 0xE0, 0xB8, 0x10, 0xD2, 0xA6, 0xF2);

/* IAgileReference and RoGetAgileReference, for SDKs without them. */
struct reference;
struct reference_table {
    HRESULT(STDMETHODCALLTYPE *query)(struct reference *, REFIID, void **);
    ULONG(STDMETHODCALLTYPE *add_ref)(struct reference *);
    ULONG(STDMETHODCALLTYPE *release)(struct reference *);
    HRESULT(STDMETHODCALLTYPE *resolve)(struct reference *, REFIID, void **);
};
struct reference {
    const struct reference_table *table;
};
typedef HRESULT(STDAPICALLTYPE *get_reference)(int, REFIID, IUnknown *, struct reference **);
static get_reference reference_to;

static struct object thing = { { &object_table }, 1, NULL, NULL, NULL, "thing", 0 };
static IGlobalInterfaceTable *table;
static HANDLE ready, done;

#define COUNT(call) \
    do { \
        HRESULT hr_ = (HRESULT)(call); \
        printf("  %-58s %08lX, references %ld\n", #call, (unsigned long)hr_, (long)thing.refs); \
    } while (0)

static void the_class(void)
{
    static const IID *const iids[] = { &IID_IUnknown, &IID_IMarshal, &ID_AGILE, &IID_IClassFactory };
    IUnknown *u = (IUnknown *)JUNK, *other;
    IClassFactory *f = (IClassFactory *)JUNK;
    DWORD cookie = 7;
    int i;
    printf("== the class\n");
    TRY(CoCreateInstance(&CLSID_TABLE, NULL, CLSCTX_INPROC_SERVER, &IID_TABLE, (void **)&u));
    printf("  %s\n", place(u));
    CoInitialize(NULL);
    TRY(CoCreateInstance(&CLSID_TABLE, NULL, CLSCTX_INPROC_SERVER, &IID_TABLE, (void **)&table));
    TRY(CoCreateInstance(&CLSID_TABLE, NULL, CLSCTX_INPROC_SERVER, &IID_IUnknown, (void **)&u));
    printf("  %s\n", u == (IUnknown *)table ? "the same" : "another");
    TRY(CoCreateInstance(&CLSID_TABLE, &thing.face, CLSCTX_INPROC_SERVER, &IID_IUnknown, (void **)&other));
    TRY(CoCreateInstance(&CLSID_TABLE, NULL, CLSCTX_INPROC_SERVER, &ID_OWN, (void **)&other));
    TRY(CoGetClassObject(&CLSID_TABLE, CLSCTX_INPROC_SERVER, NULL, &ID_OWN, (void **)&other));
    TRY(CoGetClassObject(&CLSID_TABLE, CLSCTX_INPROC_SERVER, NULL, &IID_IClassFactory, (void **)&f));
    TRY(IClassFactory_CreateInstance(f, NULL, &IID_IUnknown, (void **)&other));
    printf("  %s\n", other == u ? "the same" : "another");
    IClassFactory_Release(f);
    for (i = 0; i < 4; i++) {
        HRESULT hr = IUnknown_QueryInterface(u, iids[i], (void **)&other);
        printf("  %s: %08lX, %s\n", name_of(iids[i]), (unsigned long)hr, other == u ? "itself" : place(other));
    }
    printf("  AddRef %lu,", (unsigned long)IUnknown_AddRef(u));
    printf(" Release %lu,", (unsigned long)IUnknown_Release(u));
    printf(" Release %lu\n", (unsigned long)IUnknown_Release(u));
    TRY(IGlobalInterfaceTable_RegisterInterfaceInGlobal(table, NULL, &ID_OWN, &cookie));
    TRY(IGlobalInterfaceTable_RevokeInterfaceFromGlobal(table, 0));
    TRY(IGlobalInterfaceTable_RevokeInterfaceFromGlobal(table, 0x12345));
    TRY(IGlobalInterfaceTable_GetInterfaceFromGlobal(table, 0x12345, &ID_OWN, (void **)&other));
    printf("  %s\n", place(other));
    CoUninitialize();
}

static DWORD WINAPI outside(void *cookie)
{
    IUnknown *u = (IUnknown *)JUNK;
    DWORD c = *(DWORD *)cookie;
    COUNT(IGlobalInterfaceTable_GetInterfaceFromGlobal(table, c, &ID_OWN, (void **)&u));
    printf("  %s\n", place(u));
    COUNT(IGlobalInterfaceTable_RevokeInterfaceFromGlobal(table, c));
    COUNT(IGlobalInterfaceTable_RegisterInterfaceInGlobal(table, &thing.face, &ID_OWN, &c));
    return 0;
}

static DWORD WINAPI revoke_in_mta(void *cookie)
{
    CoInitializeEx(NULL, COINIT_MULTITHREADED);
    TRY(IGlobalInterfaceTable_RevokeInterfaceFromGlobal(table, *(DWORD *)cookie));
    CoUninitialize();
    return 0;
}

/* The apartment the object is from does the work, when it answers calls. */
static void revoke_elsewhere(DWORD *cookie)
{
    HANDLE t = CreateThread(NULL, 0, revoke_in_mta, cookie, 0, NULL);
    DWORD index;
    CoWaitForMultipleHandles(0, INFINITE, 1, &t, &index);
    CloseHandle(t);
    CoWaitForMultipleHandles(0, 50, 1, &done, &index);
}

static void in_one_apartment(void)
{
    IUnknown *u = NULL;
    DWORD a = 0, b = 0;
    printf("== in one apartment\n");
    CoInitialize(NULL);
    thing.refs = 1;
    thing.also = &IID_IStream;
    COUNT(IGlobalInterfaceTable_RegisterInterfaceInGlobal(table, &thing.face, &ID_OWN, &a));
    COUNT(IGlobalInterfaceTable_RegisterInterfaceInGlobal(table, &thing.face, &IID_IPersist, &b));
    printf("  %s\n", a && b && a != b ? "two cookies" : "?");
    COUNT(IGlobalInterfaceTable_GetInterfaceFromGlobal(table, a, &ID_OWN, (void **)&u));
    printf("  %s\n", u == &thing.face ? "the object" : place(u));
    COUNT(IGlobalInterfaceTable_GetInterfaceFromGlobal(table, a, &IID_IStream, (void **)&u));
    COUNT(IGlobalInterfaceTable_GetInterfaceFromGlobal(table, b, &IID_IPersist, (void **)&u));
    printf("  %s\n", place(u));
    COUNT(IGlobalInterfaceTable_RevokeInterfaceFromGlobal(table, a));
    COUNT(IGlobalInterfaceTable_RevokeInterfaceFromGlobal(table, a));
    COUNT(IGlobalInterfaceTable_GetInterfaceFromGlobal(table, a, &ID_OWN, (void **)&u));
    CoUninitialize();
    printf("  after CoUninitialize: references %ld\n", (long)thing.refs);
    CoInitialize(NULL);
    COUNT(IGlobalInterfaceTable_GetInterfaceFromGlobal(table, b, &ID_OWN, (void **)&u));
    COUNT(IGlobalInterfaceTable_RevokeInterfaceFromGlobal(table, b));
    thing.refs = 1;
    thing.also = &ID_AGILE;
    printf("-- outside COM, and from another apartment\n");
    COUNT(IGlobalInterfaceTable_RegisterInterfaceInGlobal(table, &thing.face, &ID_OWN, &a));
    on_thread(outside, &a);
    revoke_elsewhere(&a);
    COUNT(IGlobalInterfaceTable_GetInterfaceFromGlobal(table, a, &ID_OWN, (void **)&u));
    COUNT(IGlobalInterfaceTable_RevokeInterfaceFromGlobal(table, a));
    thing.also = NULL;
    COUNT(IGlobalInterfaceTable_RegisterInterfaceInGlobal(table, &thing.face, &ID_OWN, &a));
    revoke_elsewhere(&a);
    COUNT(IGlobalInterfaceTable_RevokeInterfaceFromGlobal(table, a));
    CoUninitialize();
    printf("  after CoUninitialize: references %ld\n", (long)thing.refs);
}

static void references(void)
{
    static const IID *const iids[] = { &IID_IUnknown, &IID_IMarshal, &ID_AGILE, &IID_REFERENCE, &IID_IStream };
    struct reference *r = (struct reference *)JUNK;
    IUnknown *u;
    int i;
    printf("== agile references\n");
    thing.refs = 1;
    COUNT(reference_to(0, &IID_IUnknown, &thing.face, &r));
    CoInitialize(NULL);
    COUNT(reference_to(2, &IID_IUnknown, &thing.face, &r));
    COUNT(reference_to(0, &IID_IStream, &thing.face, &r));
    printf("  %s\n", place(r));
    printf("-- an interface without a proxy\n");
    COUNT(reference_to(0, &ID_OWN, &thing.face, &r));
    COUNT(reference_to(1, &ID_OWN, &thing.face, &r));
    COUNT(r->table->resolve(r, &ID_OWN, (void **)&u));
    COUNT(r->table->resolve(r, &IID_IStream, (void **)&u));
    printf("  %s\n", place(u));
    printf("  the last reference: %lu,", (unsigned long)r->table->release(r));
    printf(" references %ld\n", (long)thing.refs);
    printf("-- one with a proxy\n");
    thing.refs = 1;
    thing.also = &IID_IStream;
    COUNT(reference_to(0, &IID_IStream, &thing.face, &r));
    COUNT(r->table->resolve(r, &IID_IStream, (void **)&u));
    r->table->release(r);
    printf("  released: references %ld\n", (long)thing.refs);
    printf("-- an agile object\n");
    thing.refs = 1;
    thing.also = &ID_AGILE;
    COUNT(reference_to(0, &ID_OWN, &thing.face, &r));
    for (i = 0; i < 5; i++) {
        HRESULT hr = r->table->query(r, iids[i], (void **)&u);
        printf("  %s: %08lX, %s\n", i == 3 ? "IAgileReference" : name_of(iids[i]), (unsigned long)hr, u == (IUnknown *)r ? "itself" : place(u));
        if (u)
            IUnknown_Release(u);
    }
    CoUninitialize();
    printf("  after CoUninitialize: references %ld\n", (long)thing.refs);
    COUNT(r->table->resolve(r, &ID_OWN, (void **)&u));
    CoInitializeEx(NULL, COINIT_MULTITHREADED);
    COUNT(r->table->resolve(r, &ID_OWN, (void **)&u));
    r->table->release(r);
    printf("  released: references %ld\n", (long)thing.refs);
    printf("-- INoMarshal\n");
    thing.also = &ID_NO_MARSHAL;
    COUNT(reference_to(0, &ID_OWN, &thing.face, &r));
    COUNT(reference_to(1, &ID_OWN, &thing.face, &r));
    {
        DWORD cookie;
        COUNT(IGlobalInterfaceTable_RegisterInterfaceInGlobal(table, &thing.face, &ID_OWN, &cookie));
    }
    CoUninitialize();
    thing.also = NULL;
}

/* --------------------------------------------------- two apartments ---- */

enum { TABLE, REFERENCE, REFERENCE_LATER };
static const char *const ways[] = { "the table", "a reference", "a reference marshaled later" };
static int way;
static DWORD cookie;
static struct reference *kept;

static void get(const char *where)
{
    IUnknown *u = (IUnknown *)JUNK;
    HRESULT hr = way == TABLE ? IGlobalInterfaceTable_GetInterfaceFromGlobal(table, cookie, &ID_OWN, (void **)&u) : kept->table->resolve(kept, &ID_OWN, (void **)&u);
    printf("  %s: %08lX, %s, references %ld\n", where, (unsigned long)hr, u == &thing.face ? "the object" : place(u), (long)thing.refs);
}

static DWORD WINAPI home(void *arg)
{
    DWORD index;
    HRESULT hr;
    (void)arg;
    CoInitialize(NULL);
    thing.refs = 1;
    hr = way == TABLE ? IGlobalInterfaceTable_RegisterInterfaceInGlobal(table, &thing.face, &ID_OWN, &cookie) : reference_to(way == REFERENCE_LATER, &ID_OWN, &thing.face, &kept);
    printf("  kept: %08lX, references %ld\n", (unsigned long)hr, (long)thing.refs);
    get("at home");
    SetEvent(ready);
    CoWaitForMultipleHandles(0, INFINITE, 1, &done, &index);
    get("at home again");
    if (way == TABLE) {
        hr = IGlobalInterfaceTable_RevokeInterfaceFromGlobal(table, cookie);
        printf("  revoked: %08lX, references %ld\n", (unsigned long)hr, (long)thing.refs);
    } else {
        kept->table->release(kept);
        printf("  released: references %ld\n", (long)thing.refs);
    }
    CoUninitialize();
    printf("  after CoUninitialize: references %ld\n", (long)thing.refs);
    return 0;
}

static void across(const char *what, int how)
{
    HANDLE t;
    way = how;
    printf("-- %s, by %s\n", what, ways[how]);
    t = CreateThread(NULL, 0, home, NULL, 0, NULL);
    WaitForSingleObject(ready, INFINITE);
    get("in the MTA");
    get("in the MTA again");
    SetEvent(done);
    WaitForSingleObject(t, INFINITE);
    CloseHandle(t);
}

/* The packet of an object's own IMarshal is given back at home, by the class
   that can read it, but not when the apartment ends. */
static void packets(DWORD apartment)
{
    DWORD registered, c;
    CoInitializeEx(NULL, apartment);
    CoRegisterClassObject(&CLSID_LETTERS, (IUnknown *)&letters_factory, CLSCTX_INPROC_SERVER, REGCLS_MULTIPLEUSE, &registered);
    thing.refs = 1;
    thing.marshal = &letters;
    printf("-- in the table\n");
    COUNT(IGlobalInterfaceTable_RegisterInterfaceInGlobal(table, &thing.face, &ID_OWN, &c));
    COUNT(IGlobalInterfaceTable_RevokeInterfaceFromGlobal(table, c));
    if (apartment == COINIT_APARTMENTTHREADED) {
        printf("-- revoked in the MTA\n");
        COUNT(IGlobalInterfaceTable_RegisterInterfaceInGlobal(table, &thing.face, &ID_OWN, &c));
        revoke_elsewhere(&c);
        printf("  references %ld\n", (long)thing.refs);
    }
    printf("-- left in the table\n");
    COUNT(IGlobalInterfaceTable_RegisterInterfaceInGlobal(table, &thing.face, &ID_OWN, &c));
    CoUninitialize();
    printf("  after CoUninitialize: references %ld\n", (long)thing.refs);
    thing.marshal = NULL;
}

static void two_apartments(void)
{
    IUnknown *inner;
    DWORD registered;
    printf("== two apartments\n");
    CoInitializeEx(NULL, COINIT_MULTITHREADED);
    CoRegisterClassObject(&CLSID_LETTERS, (IUnknown *)&letters_factory, CLSCTX_INPROC_SERVER, REGCLS_MULTIPLEUSE, &registered);
    across("no proxy", TABLE);
    across("no proxy", REFERENCE_LATER);
    thing.also = &ID_AGILE;
    across("IAgileObject", TABLE);
    across("IAgileObject", REFERENCE);
    thing.also = NULL;
    CoCreateFreeThreadedMarshaler(&thing.face, &inner);
    thing.inner = inner;
    across("the free-threaded marshaler", TABLE);
    across("the free-threaded marshaler", REFERENCE);
    across("the free-threaded marshaler", REFERENCE_LATER);
    thing.inner = NULL;
    thing.marshal = &letters;
    across("an IMarshal of its own", TABLE);
    thing.marshal = NULL;
    IUnknown_Release(inner);
    CoRevokeClassObject(registered);
    CoUninitialize();
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    ready = CreateEventA(NULL, FALSE, FALSE, NULL);
    done = CreateEventA(NULL, FALSE, FALSE, NULL);
    reference_to = (get_reference)(void (*)(void))GetProcAddress(GetModuleHandleA("ole32.dll"), "RoGetAgileReference");
    custom_object = &thing;
    the_class();
    in_one_apartment();
    references();
    two_apartments();
    printf("== packets of an STA\n");
    packets(COINIT_APARTMENTTHREADED);
    printf("== packets of the MTA\n");
    packets(COINIT_MULTITHREADED);
    return 0;
}
