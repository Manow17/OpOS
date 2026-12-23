/* CoRegisterClassObject and its relatives: class objects of this program, who
   sees them (contexts, apartments), how often (REGCLS), what comes first, the
   registry or they, suspending, and what CoUninitialize does with them. */
// libs: ole32 uuid advapi32 user32
#define COBJMACROS
#include "helpers/comserver.h"

/* A class object that only says that it was asked. */
struct factory {
    IClassFactory face;
    LONG refs;
    const char *name;
};

static HRESULT STDMETHODCALLTYPE query(IClassFactory *this, REFIID iid, void **out)
{
    int has = IsEqualGUID(iid, &IID_IUnknown) || IsEqualGUID(iid, &IID_IClassFactory);
    *out = has ? this : NULL;
    if (has)
        InterlockedIncrement(&((struct factory *)this)->refs);
    return has ? S_OK : E_NOINTERFACE;
}

static ULONG STDMETHODCALLTYPE addref(IClassFactory *this)
{
    return InterlockedIncrement(&((struct factory *)this)->refs);
}

static ULONG STDMETHODCALLTYPE release(IClassFactory *this)
{
    return InterlockedDecrement(&((struct factory *)this)->refs);
}

static HRESULT STDMETHODCALLTYPE create(IClassFactory *this, IUnknown *outer, REFIID iid, void **out)
{
    struct factory *f = (struct factory *)this;
    (void)outer;
    (void)iid;
    printf("  %s: CreateInstance, %ld references\n", f->name, (long)f->refs);
    *out = NULL;
    return 0x80049999;
}

static HRESULT STDMETHODCALLTYPE lock(IClassFactory *this, BOOL on)
{
    (void)this;
    (void)on;
    return S_OK;
}

static IClassFactoryVtbl table = { query, addref, release, create, lock };
static struct factory first = { { &table }, 1, "first" }, second = { { &table }, 1, "second" };

static DWORD add(const char *what, REFCLSID clsid, struct factory *f, DWORD context, DWORD flags)
{
    DWORD cookie = 0xDEAD;
    HRESULT hr = CoRegisterClassObject(clsid, (IUnknown *)&f->face, context, flags, &cookie);
    printf("%s (%lX, %lX): %08lX, cookie %s, %ld references\n", what, (unsigned long)context, (unsigned long)flags, (unsigned long)hr,
           cookie == 0xDEAD ? "untouched" : cookie ? "set" : "0", (long)f->refs);
    return cookie;
}

static void take_away(const char *what, DWORD cookie)
{
    HRESULT hr = CoRevokeClassObject(cookie);
    printf("%s revoked: %08lX, %ld and %ld references\n", what, (unsigned long)hr, (long)first.refs, (long)second.refs);
}

static void get(const char *what, REFCLSID clsid, DWORD context, REFIID iid)
{
    void *p = (void *)1;
    HRESULT hr = CoGetClassObject(clsid, context, NULL, iid, &p);
    const char *whose = p == NULL ? "NULL" : p == &first ? "first" : p == &second ? "second" : "another";
    printf("%s: %08lX, %s", what, (unsigned long)hr, whose);
    if (hr >= 0 && p) {
        printf(", %ld and %ld references", (long)first.refs, (long)second.refs);
        IUnknown_Release((IUnknown *)p);
    }
    printf("\n");
}

static void make(const char *what, REFCLSID clsid, DWORD context)
{
    void *p = (void *)1;
    HRESULT hr = CoCreateInstance(clsid, NULL, context, &IID_ICounter, &p);
    printf("%s: %08lX, %s\n", what, (unsigned long)hr, p ? "set" : "NULL");
    if (hr >= 0 && p)
        IUnknown_Release((IUnknown *)p);
}

static void arguments(void)
{
    static const DWORD contexts[] = { 0, 1, 2, 3, 4, 5, 8, 0x10, 0x15, 0x20, 0x401, 0x1001, 0x80001 };
    DWORD cookie = 0xDEAD, flags;
    HRESULT hr;
    int i;
    hr = CoRegisterClassObject(&CLSID_Unknown1, NULL, CLSCTX_INPROC_SERVER, REGCLS_MULTIPLEUSE, &cookie);
    printf("no object: %08lX\n", (unsigned long)hr);
    hr = CoRegisterClassObject(&CLSID_Unknown1, (IUnknown *)&first, CLSCTX_INPROC_SERVER, REGCLS_MULTIPLEUSE, NULL);
    printf("no place for the cookie: %08lX, %ld references\n", (unsigned long)hr, (long)first.refs);
    for (i = 0; i < 13; i++)
        for (flags = 0; flags < 3; flags++) {
            cookie = add("added", &CLSID_Unknown1, &first, contexts[i], flags);
            if (cookie == 0 || cookie == 0xDEAD)
                continue;
            get("  as server", &CLSID_Unknown1, CLSCTX_INPROC_SERVER, &IID_IClassFactory);
            get("  as server or handler", &CLSID_Unknown1, CLSCTX_INPROC, &IID_IClassFactory);
            get("  as handler", &CLSID_Unknown1, CLSCTX_INPROC_HANDLER, &IID_IClassFactory);
            take_away("  it", cookie);
        }
    for (flags = 3; flags < 0x42; flags++) {
        cookie = add("added", &CLSID_Unknown1, &first, CLSCTX_INPROC_SERVER, flags);
        if (cookie == 0 || cookie == 0xDEAD)
            continue;
        get("  as server", &CLSID_Unknown1, CLSCTX_INPROC_SERVER, &IID_IClassFactory);
        take_away("  it", cookie);
    }
    take_away("cookie 0", 0);
    take_away("a wrong cookie", 0x12345678);
}

static void uses(void)
{
    DWORD a, b;
    a = add("for many", &CLSID_Unknown1, &first, CLSCTX_INPROC_SERVER, REGCLS_MULTIPLEUSE);
    get("IClassFactory", &CLSID_Unknown1, CLSCTX_INPROC_SERVER, &IID_IClassFactory);
    get("IUnknown", &CLSID_Unknown1, CLSCTX_INPROC_SERVER, &IID_IUnknown);
    get("ICounter", &CLSID_Unknown1, CLSCTX_INPROC_SERVER, &IID_ICounter);
    make("an object", &CLSID_Unknown1, CLSCTX_INPROC_SERVER);
    take_away("it", a);
    take_away("it again", a);
    get("after that", &CLSID_Unknown1, CLSCTX_INPROC_SERVER, &IID_IClassFactory);

    a = add("for one", &CLSID_Unknown1, &first, CLSCTX_INPROC_SERVER, REGCLS_SINGLEUSE);
    get("one", &CLSID_Unknown1, CLSCTX_INPROC_SERVER, &IID_IClassFactory);
    get("two", &CLSID_Unknown1, CLSCTX_INPROC_SERVER, &IID_IClassFactory);
    take_away("it", a);
    a = add("for one", &CLSID_Unknown1, &first, CLSCTX_INPROC_SERVER, REGCLS_SINGLEUSE);
    get("one, a wrong interface", &CLSID_Unknown1, CLSCTX_INPROC_SERVER, &IID_ICounter);
    get("two", &CLSID_Unknown1, CLSCTX_INPROC_SERVER, &IID_IClassFactory);
    take_away("it", a);

    a = add("the first", &CLSID_Unknown1, &first, CLSCTX_INPROC_SERVER, REGCLS_MULTIPLEUSE);
    b = add("the second", &CLSID_Unknown1, &second, CLSCTX_INPROC_SERVER, REGCLS_MULTIPLEUSE);
    make("two are there", &CLSID_Unknown1, CLSCTX_INPROC_SERVER);
    take_away("the second", b);
    make("one is there", &CLSID_Unknown1, CLSCTX_INPROC_SERVER);
    b = add("the second for one", &CLSID_Unknown1, &second, CLSCTX_INPROC_SERVER, REGCLS_SINGLEUSE);
    make("two are there", &CLSID_Unknown1, CLSCTX_INPROC_SERVER);
    make("again", &CLSID_Unknown1, CLSCTX_INPROC_SERVER);
    take_away("the first", a);
    make("again", &CLSID_Unknown1, CLSCTX_INPROC_SERVER);
    take_away("the second", b);
}

static void registry_or_object(void)
{
    DWORD cookie;
    server_register(&CLSID_Plain, "comserver.dll", "Both");
    cookie = add("a class with a server", &CLSID_Plain, &first, CLSCTX_INPROC_SERVER, REGCLS_MULTIPLEUSE);
    make("both there", &CLSID_Plain, CLSCTX_INPROC_SERVER);
    take_away("the object", cookie);
    make("the server", &CLSID_Plain, CLSCTX_INPROC_SERVER);
    cookie = add("the server is loaded", &CLSID_Plain, &first, CLSCTX_INPROC_SERVER, REGCLS_MULTIPLEUSE);
    make("both there", &CLSID_Plain, CLSCTX_INPROC_SERVER);
    take_away("the object", cookie);
    server_register(&CLSID_Plain, "comserver.dll", "Nonsense");
    add("a wrong ThreadingModel", &CLSID_Plain, &first, CLSCTX_INPROC_SERVER, REGCLS_MULTIPLEUSE);
    server_remove(&CLSID_Plain);
    CoFreeUnusedLibrariesEx(0, 0);
}

/* -------------------------------------------------------- apartments ---- */

static DWORD shared;

static DWORD WINAPI look(void *how)
{
    if (how)
        CoInitializeEx(NULL, how == (void *)1 ? COINIT_APARTMENTTHREADED : COINIT_MULTITHREADED);
    get("  a thread", &CLSID_Unknown1, CLSCTX_INPROC_SERVER, &IID_IClassFactory);
    make("  a thread", &CLSID_Unknown1, CLSCTX_INPROC_SERVER);
    if (how) {
        take_away("  by the thread,", shared);
        shared = add("  by a thread", &CLSID_Unknown1, &second, CLSCTX_INPROC_SERVER, REGCLS_MULTIPLEUSE);
        get("  a thread", &CLSID_Unknown1, CLSCTX_INPROC_SERVER, &IID_IClassFactory);
        CoUninitialize();
        printf("  the thread leaves: %ld references\n", (long)second.refs);
    }
    return 0;
}

static void on_thread(const char *where, int how)
{
    HANDLE t;
    MSG m;
    printf("%s:\n", where);
    t = CreateThread(NULL, 0, look, (void *)(INT_PTR)how, 0, NULL);
    while (MsgWaitForMultipleObjects(1, &t, FALSE, INFINITE, QS_ALLINPUT) == WAIT_OBJECT_0 + 1)
        while (PeekMessageA(&m, NULL, 0, 0, PM_REMOVE))
            DispatchMessageA(&m);
    CloseHandle(t);
}

static void apartments(void)
{
    static const char *const where[] = { "no CoInitialize", "an STA", "the MTA" };
    int i;
    for (i = 0; i < 3; i++) {
        DWORD mine = shared = add("by the main thread", &CLSID_Unknown1, &first, CLSCTX_INPROC_SERVER, REGCLS_MULTIPLEUSE);
        on_thread(where[i], i);
        get("the main thread", &CLSID_Unknown1, CLSCTX_INPROC_SERVER, &IID_IClassFactory);
        take_away("the thread's", shared);
        take_away("the main thread's", mine);
    }
}

/* -------------------------------------------------------- suspending ---- */

static void say(const char *what, HRESULT hr)
{
    printf("%s: %08lX\n", what, (unsigned long)hr);
}

static void look_at_both(void)
{
    get("  first", &CLSID_Unknown1, CLSCTX_INPROC_SERVER, &IID_IClassFactory);
    get("  second", &CLSID_Unknown2, CLSCTX_INPROC_SERVER, &IID_IClassFactory);
}

static void suspending(void)
{
    DWORD a, b;
    ULONG n;
    say("nothing to resume", CoResumeClassObjects());
    say("nothing to suspend", CoSuspendClassObjects());
    a = add("in-process", &CLSID_Unknown1, &first, CLSCTX_INPROC_SERVER, REGCLS_MULTIPLEUSE);
    b = add("for others too", &CLSID_Unknown2, &second, CLSCTX_LOCAL_SERVER, REGCLS_MULTIPLEUSE);
    say("nothing to resume", CoResumeClassObjects());
    look_at_both();
    say("suspend", CoSuspendClassObjects());
    look_at_both();
    say("resume", CoResumeClassObjects());
    look_at_both();
    n = CoAddRefServerProcess();
    printf("server uses: %lu\n", (unsigned long)n);
    n = CoAddRefServerProcess();
    printf("server uses: %lu\n", (unsigned long)n);
    n = CoReleaseServerProcess();
    printf("server uses: %lu\n", (unsigned long)n);
    look_at_both();
    n = CoReleaseServerProcess();
    printf("server uses: %lu\n", (unsigned long)n);
    look_at_both();
    n = CoAddRefServerProcess();
    printf("server uses: %lu\n", (unsigned long)n);
    look_at_both();
    n = CoReleaseServerProcess();
    printf("server uses: %lu\n", (unsigned long)n);
    take_away("first", a);
    take_away("second", b);
    a = add("suspended", &CLSID_Unknown1, &first, CLSCTX_INPROC_SERVER, REGCLS_MULTIPLEUSE | REGCLS_SUSPENDED);
    say("resume", CoResumeClassObjects());
    b = add("suspended", &CLSID_Unknown2, &second, CLSCTX_LOCAL_SERVER, REGCLS_MULTIPLEUSE | REGCLS_SUSPENDED);
    look_at_both();
    say("resume", CoResumeClassObjects());
    look_at_both();
    say("resume again", CoResumeClassObjects());
    take_away("first", a);
    take_away("second", b);
}

static void in_apartment(DWORD model)
{
    HRESULT hr;
    CoInitializeEx(NULL, model);
    uses();
    printf("- the registry\n");
    registry_or_object();
    printf("- apartments\n");
    apartments();
    printf("- suspending\n");
    suspending();
    printf("- left behind\n");
    add("the first", &CLSID_Unknown1, &first, CLSCTX_INPROC_SERVER, REGCLS_MULTIPLEUSE);
    add("the second", &CLSID_Unknown2, &second, CLSCTX_LOCAL_SERVER, REGCLS_SINGLEUSE);
    CoUninitialize();
    printf("CoUninitialize: %ld and %ld references\n", (long)first.refs, (long)second.refs);
    hr = CoInitializeEx(NULL, model);
    printf("CoInitializeEx: %08lX\n", (unsigned long)hr);
    look_at_both();
    CoUninitialize();
}

int main(void)
{
    ULONG n;
    setvbuf(stdout, NULL, _IONBF, 0);
    server_remove_all();
    printf("-- before CoInitialize\n");
    add("the first", &CLSID_Unknown1, &first, CLSCTX_INPROC_SERVER, REGCLS_MULTIPLEUSE);
    take_away("cookie 1", 1);
    say("resume", CoResumeClassObjects());
    say("suspend", CoSuspendClassObjects());
    n = CoAddRefServerProcess();
    printf("server uses: %lu\n", (unsigned long)n);
    n = CoReleaseServerProcess();
    printf("server uses: %lu\n", (unsigned long)n);
    n = CoReleaseServerProcess();
    printf("server uses: %lu\n", (unsigned long)n);
    n = CoAddRefServerProcess();
    printf("server uses: %lu\n", (unsigned long)n);
    printf("-- arguments\n");
    CoInitialize(NULL);
    arguments();
    CoUninitialize();
    printf("-- STA\n");
    in_apartment(COINIT_APARTMENTTHREADED);
    printf("-- MTA\n");
    in_apartment(COINIT_MULTITHREADED);
    server_remove_all();
    return 0;
}
