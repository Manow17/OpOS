/* A COM server for the com* programs: the classes of comserver.h. It says
   what is called, in order, and works with whichever ole32 the process has
   (it links none). comother.dll.c is the same without DllCanUnloadNow. */
// link: /NODEFAULTLIB /ENTRY:DllEntry kernel32.lib user32.lib
// link: /EXPORT:DllGetClassObject,PRIVATE /EXPORT:DllCanUnloadNow,PRIVATE /EXPORT:ServerObjects /EXPORT:ServerLocks /EXPORT:ServerTrace
#define COBJMACROS
#include "comserver.h"
#include "helper.h"

#ifndef SERVER
#define SERVER "server"
#endif

static const char *const names[SERVER_CLASSES] = {
    "Plain", "Aggregate", "Free", "Refused", "Broken", "Nothing", "Unmade", "Ungiven", "Loner", "Spare", "Unknown1", "Unknown2",
};
static const GUID clsid_first = SERVER_CLSID(0);
static const GUID iid_unknown = { 0, 0, 0, { 0xC0, 0, 0, 0, 0, 0, 0, 0x46 } };
static const GUID iid_factory = { 1, 0, 0, { 0xC0, 0, 0, 0, 0, 0, 0, 0x46 } };
static const GUID iid_marshal = { 3, 0, 0, { 0xC0, 0, 0, 0, 0, 0, 0, 0x46 } };

static LONG objects, locks;
static int trace = 1;

static int same(const GUID *a, const GUID *b)
{
    const DWORD *x = (const DWORD *)a, *y = (const DWORD *)b;
    return x[0] == y[0] && x[1] == y[1] && x[2] == y[2] && x[3] == y[3];
}

static const char *iid_name(const GUID *iid)
{
    return same(iid, &iid_unknown) ? "IUnknown" : same(iid, &iid_factory) ? "IClassFactory" : same(iid, &iid_marshal) ? "IMarshal"
         : same(iid, &IID_ICounter) ? "ICounter" : same(iid, &IID_ILabel) ? "ILabel" : "another interface";
}

/* One line, in one piece. */
static void tell(int level, const char *format, ...)
{
    char line[300];
    va_list args;
    if (level > trace)
        return;
    va_start(args, format);
    wvsprintfA(line, format, args);
    va_end(args);
    say(line);
}

/* ------------------------------------------------------------ objects ---- */

/* `inner` is the IUnknown that is the object's own; the others hand
   everything to `outer`, which is `inner` or the object around it. */
struct object {
    ICounter counter;
    ILabel label;
    IUnknown inner;
    IUnknown *outer;
    IUnknown *marshaler;
    LONG refs, count;
    int kind;
};
#define OBJECT(p, face) CONTAINING_RECORD(p, struct object, face)

static HRESULT STDMETHODCALLTYPE inner_query(IUnknown *this, REFIID iid, void **out)
{
    struct object *o = OBJECT(this, inner);
    HRESULT hr = S_OK;
    *out = NULL;
    if (same(iid, &iid_unknown))
        *out = &o->inner;
    else if (same(iid, &IID_ICounter))
        *out = &o->counter;
    else if (same(iid, &IID_ILabel))
        *out = &o->label;
    else if (same(iid, &iid_marshal) && o->marshaler)
        hr = IUnknown_QueryInterface(o->marshaler, iid, out);
    else
        hr = E_NOINTERFACE;
    tell(2, "  " SERVER ": %s object: QueryInterface %s: %08lX\n", names[o->kind], iid_name(iid), hr);
    if (*out && !same(iid, &iid_marshal))
        IUnknown_AddRef((IUnknown *)*out);
    return hr;
}

static ULONG STDMETHODCALLTYPE inner_addref(IUnknown *this)
{
    struct object *o = OBJECT(this, inner);
    ULONG n = InterlockedIncrement(&o->refs);
    tell(2, "  " SERVER ": %s object: AddRef: %lu\n", names[o->kind], n);
    return n;
}

static ULONG STDMETHODCALLTYPE inner_release(IUnknown *this)
{
    struct object *o = OBJECT(this, inner);
    ULONG n = InterlockedDecrement(&o->refs);
    tell(2, "  " SERVER ": %s object: Release: %lu\n", names[o->kind], n);
    if (n == 0) {
        tell(1, "  " SERVER ": %s object ends\n", names[o->kind]);
        if (o->marshaler)
            IUnknown_Release(o->marshaler);
        HeapFree(GetProcessHeap(), 0, o);
        InterlockedDecrement(&objects);
    }
    return n;
}

static HRESULT STDMETHODCALLTYPE counter_query(ICounter *this, REFIID iid, void **out) { return IUnknown_QueryInterface(OBJECT(this, counter)->outer, iid, out); }
static ULONG STDMETHODCALLTYPE counter_addref(ICounter *this) { return IUnknown_AddRef(OBJECT(this, counter)->outer); }
static ULONG STDMETHODCALLTYPE counter_release(ICounter *this) { return IUnknown_Release(OBJECT(this, counter)->outer); }
static HRESULT STDMETHODCALLTYPE label_query(ILabel *this, REFIID iid, void **out) { return IUnknown_QueryInterface(OBJECT(this, label)->outer, iid, out); }
static ULONG STDMETHODCALLTYPE label_addref(ILabel *this) { return IUnknown_AddRef(OBJECT(this, label)->outer); }
static ULONG STDMETHODCALLTYPE label_release(ILabel *this) { return IUnknown_Release(OBJECT(this, label)->outer); }

static HRESULT STDMETHODCALLTYPE counter_next(ICounter *this, LONG *value)
{
    if (!value)
        return E_POINTER;
    *value = InterlockedIncrement(&OBJECT(this, counter)->count);
    return S_OK;
}

static HRESULT STDMETHODCALLTYPE label_text(ILabel *this, char *text, int size)
{
    if (!text || size <= 0)
        return E_INVALIDARG;
    lstrcpynA(text, names[OBJECT(this, label)->kind], size);
    return S_OK;
}

static IUnknownVtbl inner_table = { inner_query, inner_addref, inner_release };
static ICounterVtbl counter_table = { counter_query, counter_addref, counter_release, counter_next };
static ILabelVtbl label_table = { label_query, label_addref, label_release, label_text };

static HRESULT make(int kind, IUnknown *outer, REFIID iid, void **out)
{
    typedef HRESULT (STDAPICALLTYPE *Marshaler)(IUnknown *, IUnknown **);
    struct object *o = HeapAlloc(GetProcessHeap(), HEAP_ZERO_MEMORY, sizeof *o);
    HRESULT hr;
    if (!o)
        return E_OUTOFMEMORY;
    InterlockedIncrement(&objects);
    o->counter.lpVtbl = &counter_table;
    o->label.lpVtbl = &label_table;
    o->inner.lpVtbl = &inner_table;
    o->outer = outer ? outer : &o->inner;
    o->refs = 1;
    o->kind = kind;
    if (kind == FREE) {
        Marshaler f = (Marshaler)GetProcAddress(GetModuleHandleA("ole32.dll"), "CoCreateFreeThreadedMarshaler");
        if (f)
            f(o->outer, &o->marshaler);
    }
    hr = inner_query(&o->inner, iid, out);
    inner_release(&o->inner);
    return hr;
}

/* ------------------------------------------------------ class objects ---- */

/* One for each class, for as long as the DLL is loaded. LONER's is an
   ICounter instead of an IClassFactory. */
struct factory {
    IClassFactory factory;
    ICounter counter;
    LONG refs, count;
};
#define FACTORY(p, face) CONTAINING_RECORD(p, struct factory, face)

static struct factory factories[SERVER_CLASSES];

static int kind_of(struct factory *f)
{
    return (int)(f - factories);
}

static HRESULT factory_query(struct factory *f, REFIID iid, void **out)
{
    int loner = kind_of(f) == LONER;
    HRESULT hr = S_OK;
    if (same(iid, &iid_unknown) || (!loner && same(iid, &iid_factory)))
        *out = &f->factory;
    else if (loner && same(iid, &IID_ICounter))
        *out = &f->counter;
    else {
        *out = NULL;
        hr = E_NOINTERFACE;
    }
    if (hr == S_OK)
        InterlockedIncrement(&f->refs);
    tell(2, "  " SERVER ": %s class: QueryInterface %s: %08lX\n", names[kind_of(f)], iid_name(iid), hr);
    return hr;
}

static ULONG factory_addref(struct factory *f)
{
    ULONG n = InterlockedIncrement(&f->refs);
    tell(2, "  " SERVER ": %s class: AddRef: %lu\n", names[kind_of(f)], n);
    return n;
}

static ULONG factory_release(struct factory *f)
{
    ULONG n = InterlockedDecrement(&f->refs);
    tell(2, "  " SERVER ": %s class: Release: %lu\n", names[kind_of(f)], n);
    return n;
}

static HRESULT STDMETHODCALLTYPE cf_query(IClassFactory *this, REFIID iid, void **out) { return factory_query(FACTORY(this, factory), iid, out); }
static ULONG STDMETHODCALLTYPE cf_addref(IClassFactory *this) { return factory_addref(FACTORY(this, factory)); }
static ULONG STDMETHODCALLTYPE cf_release(IClassFactory *this) { return factory_release(FACTORY(this, factory)); }
static HRESULT STDMETHODCALLTYPE cc_query(ICounter *this, REFIID iid, void **out) { return factory_query(FACTORY(this, counter), iid, out); }
static ULONG STDMETHODCALLTYPE cc_addref(ICounter *this) { return factory_addref(FACTORY(this, counter)); }
static ULONG STDMETHODCALLTYPE cc_release(ICounter *this) { return factory_release(FACTORY(this, counter)); }

static HRESULT STDMETHODCALLTYPE cc_next(ICounter *this, LONG *value)
{
    *value = InterlockedIncrement(&FACTORY(this, counter)->count);
    return S_OK;
}

static HRESULT STDMETHODCALLTYPE cf_create(IClassFactory *this, IUnknown *outer, REFIID iid, void **out)
{
    int kind = kind_of(FACTORY(this, factory));
    HRESULT hr;
    if (!out)
        return E_POINTER;
    tell(1, "  " SERVER ": %s: CreateInstance %s%s, the pointer %s\n", names[kind], iid_name(iid), outer ? " inside another object" : "", *out ? "set" : "NULL");
    *out = NULL;
    if (kind == UNMADE)
        hr = 0x80045678;
    else if (kind == UNGIVEN)
        hr = S_OK;
    else if (outer && kind != AGGREGATE && kind != FREE)
        hr = CLASS_E_NOAGGREGATION;
    else if (outer && !same(iid, &iid_unknown))
        hr = CLASS_E_NOAGGREGATION; /* the outer object has to get `inner` */
    else
        hr = make(kind, outer, iid, out);
    return hr;
}

static HRESULT STDMETHODCALLTYPE cf_lock(IClassFactory *this, BOOL lock)
{
    LONG n = lock ? InterlockedIncrement(&locks) : InterlockedDecrement(&locks);
    tell(1, "  " SERVER ": %s: LockServer: %ld\n", names[kind_of(FACTORY(this, factory))], n);
    return S_OK;
}

static IClassFactoryVtbl factory_table = { cf_query, cf_addref, cf_release, cf_create, cf_lock };
static ICounterVtbl class_counter_table = { cc_query, cc_addref, cc_release, cc_next };

/* ------------------------------------------------------------ exports ---- */

STDAPI DllGetClassObject(REFCLSID clsid, REFIID iid, void **out)
{
    GUID first = *clsid;
    int kind = first.Data4[7];
    struct factory *f = &factories[kind % SERVER_CLASSES];
    first.Data2 = clsid_first.Data2;
    first.Data4[7] = 0;
    if (!same(&first, &clsid_first) || kind >= UNKNOWN_1) {
        tell(1, "  " SERVER ": DllGetClassObject of an unknown class\n");
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    tell(1, "  " SERVER ": DllGetClassObject %s, %s, the pointer %s\n", names[kind], iid_name(iid), *out ? "set" : "NULL");
    f->factory.lpVtbl = &factory_table;
    f->counter.lpVtbl = &class_counter_table;
    if (kind == REFUSED)
        return CLASS_E_CLASSNOTAVAILABLE;
    if (kind == NOTHING)
        return S_OK;
    if (kind == BROKEN) {
        *out = f;
        return 0x80041234;
    }
    return factory_query(f, iid, out);
}

/* Class objects do not count: a program that keeps one locks the server. */
STDAPI DllCanUnloadNow(void)
{
    HRESULT hr = objects || locks ? S_FALSE : S_OK;
    tell(1, "  " SERVER ": DllCanUnloadNow: %lu\n", hr);
    return hr;
}

LONG WINAPI ServerObjects(void)
{
    return objects;
}

LONG WINAPI ServerLocks(void)
{
    return locks;
}

void WINAPI ServerTrace(int level)
{
    trace = level;
}

BOOL WINAPI DllEntry(HINSTANCE module, DWORD reason, LPVOID exiting)
{
    (void)module;
    if (reason == DLL_PROCESS_ATTACH || reason == DLL_PROCESS_DETACH)
        tell(1, "  " SERVER ": %s%s\n", reason_name(reason), exiting && reason == DLL_PROCESS_DETACH ? " (the process ends)" : "");
    return TRUE;
}
