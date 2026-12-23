/* Interfaces in streams by the standard marshaler: packets, what they are
   good for, how many references an object has meanwhile, and which
   interfaces can go at all. */
// libs: ole32 uuid
#include "helpers/comobj.h"
#include "helpers/comstream.h"

static struct object thing = { { &object_table }, 1, &IID_IStream, NULL, NULL, "thing", 0 };
static IStream *one, *two;

#define COUNT(call) \
    do { \
        HRESULT hr_ = (HRESULT)(call); \
        printf("  %-58s %08lX, references %ld\n", #call, (unsigned long)hr_, (long)thing.refs); \
    } while (0)

static void fresh(const char *what)
{
    printf("-- %s\n", what);
    thing.refs = 1;
    empty_stream(one);
    empty_stream(two);
}

static HRESULT put(IStream *s, const IID *iid, DWORD flags)
{
    return CoMarshalInterface(s, iid, &thing.face, MSHCTX_INPROC, NULL, flags);
}

static HRESULT drop(IStream *s)
{
    rewind_stream(s);
    return CoReleaseMarshalData(s);
}

/* Unmarshals from the start of a stream, and keeps the reference. */
static void take(const char *name, IStream *s, const IID *iid)
{
    IUnknown *u = (IUnknown *)JUNK;
    HRESULT hr;
    rewind_stream(s);
    hr = CoUnmarshalInterface(s, iid, (void **)&u);
    printf("  unmarshal %s as %s: %08lX, %s, references %ld, at %lu\n", name, name_of(iid), (unsigned long)hr, u == &thing.face ? "the object" : place(u), (long)thing.refs, (unsigned long)at(s));
}

static void outside(void)
{
    IStream *s = (IStream *)JUNK;
    IMarshal *m = (IMarshal *)JUNK;
    IUnknown *u = (IUnknown *)JUNK;
    ULONG size = 7;
    CLSID class_;
    printf("== outside COM\n");
    COUNT(put(one, &IID_IUnknown, MSHLFLAGS_NORMAL));
    COUNT(CoGetMarshalSizeMax(&size, &IID_IUnknown, &thing.face, MSHCTX_INPROC, NULL, MSHLFLAGS_NORMAL));
    COUNT(CoReleaseMarshalData(one));
    take("nothing", one, &IID_IUnknown);
    COUNT(CoMarshalInterThreadInterfaceInStream(&IID_IStream, &thing.face, &s));
    printf("  %s\n", place(s));
    CreateStreamOnHGlobal(NULL, TRUE, &s);
    IStream_AddRef(s);
    COUNT(CoGetInterfaceAndReleaseStream(s, &IID_IStream, (void **)&u));
    printf("  %s, the stream has %lu\n", place(u), (unsigned long)IStream_Release(s));
    COUNT(CoLockObjectExternal(&thing.face, TRUE, FALSE));
    COUNT(CoDisconnectObject(&thing.face, 0));
    COUNT(CoGetStandardMarshal(&IID_IStream, &thing.face, MSHCTX_INPROC, NULL, MSHLFLAGS_NORMAL, &m));
    COUNT(CoGetStdMarshalEx(&thing.face, SMEXF_SERVER, &u));
    COUNT(CoIsHandlerConnected(&thing.face));
    COUNT(CoIsHandlerConnected(NULL));
    COUNT(CoDisconnectContext(0));
    COUNT(CoGetPSClsid(&IID_IStream, &class_));
    COUNT(CoRegisterPSClsid(&ID_OWN, &IID_IStream));
    COUNT(CoRegisterSurrogate((LPSURROGATE)&thing));
    COUNT(CoAllowUnmarshalerCLSID(&IID_IStream));
}

static void arguments(void)
{
    IUnknown *u;
    ULONG size;
    DWORD i;
    printf("== arguments\n");
    fresh("NULL and wrong numbers");
    COUNT(CoMarshalInterface(NULL, &IID_IUnknown, &thing.face, MSHCTX_INPROC, NULL, 0));
    COUNT(CoMarshalInterface(one, &IID_IUnknown, NULL, MSHCTX_INPROC, NULL, 0));
    COUNT(CoMarshalInterface(one, &IID_IUnknown, &thing.face, MSHCTX_INPROC, JUNK, 0));
    COUNT(CoUnmarshalInterface(NULL, &IID_IUnknown, (void **)&u));
    COUNT(CoUnmarshalInterface(one, &IID_IUnknown, NULL));
    COUNT(CoReleaseMarshalData(NULL));
    COUNT(CoGetMarshalSizeMax(NULL, &IID_IUnknown, &thing.face, MSHCTX_INPROC, NULL, 0));
    COUNT(CoGetMarshalSizeMax(&size, &IID_IUnknown, NULL, MSHCTX_INPROC, NULL, 0));
    for (i = 0; i < 8; i++) {
        HRESULT hr = CoMarshalInterface(one, &IID_IUnknown, &thing.face, i, NULL, MSHLFLAGS_TABLESTRONG);
        printf("  context %lu: %08lX\n", (unsigned long)i, (unsigned long)hr);
    }
    for (i = 2; i < 8; i++) {
        HRESULT hr;
        size = 7;
        hr = CoGetMarshalSizeMax(&size, &IID_IUnknown, &thing.face, i, NULL, 0);
        printf("  at most in context %lu: %08lX, %lu\n", (unsigned long)i, (unsigned long)hr, (unsigned long)size);
    }
    COUNT(CoDisconnectObject(&thing.face, 0));
    fresh("streams without a packet");
    COUNT(drop(one));
    take("nothing", one, &IID_IUnknown);
    for (i = 0; i < 20; i++)
        IStream_Write(one, "not a packet", 12, NULL);
    COUNT(drop(one));
    take("rubbish", one, &IID_IUnknown);
}

static void packets(void)
{
    static const IID *const iids[] = { &IID_IUnknown, &IID_IStream };
    DWORD i, flags;
    printf("== packets\n");
    for (i = 0; i < 2; i++) {
        for (flags = 0; flags < 3; flags++) {
            fresh(name_of(iids[i]));
            COUNT(put(one, iids[i], flags));
            show_packet(one, 32, 64);
            take("the first time", one, iids[i]);
            take("the second time", one, iids[i]);
            COUNT(drop(one));
            COUNT(drop(one));
            take("after all", one, iids[i]);
        }
    }
}

static void interfaces(void)
{
    static const IID *const iids[] = { &IID_IUnknown, &IID_IStream, &IID_IClassFactory, &IID_IDispatch, &IID_IPersist, &ID_OWN, &IID_IMalloc, &IID_IMessageFilter, &ID_NO_MARSHAL };
    CLSID proxy;
    int i;
    printf("== which interfaces can go\n");
    for (i = 0; i < 9; i++) {
        fresh(name_of(iids[i]));
        thing.also = iids[i];
        COUNT(put(one, iids[i], MSHLFLAGS_NORMAL));
        printf("  written to %lu\n", (unsigned long)at(one));
        COUNT(CoDisconnectObject(&thing.face, 0));
    }
    thing.also = &IID_IStream;
    fresh("one the object does not have");
    COUNT(put(one, &IID_IPersist, MSHLFLAGS_NORMAL));
    COUNT(put(one, &IID_IMalloc, MSHLFLAGS_NORMAL));
    printf("-- proxies\n");
    COUNT(CoGetPSClsid(&IID_IStream, &proxy));
    printf("  %08lX\n", (unsigned long)proxy.Data1);
    COUNT(CoGetPSClsid(&IID_IDispatch, &proxy));
    printf("  %08lX\n", (unsigned long)proxy.Data1);
    COUNT(CoGetPSClsid(&IID_IUnknown, &proxy));
    COUNT(CoGetPSClsid(&IID_IMalloc, &proxy));
    COUNT(CoGetPSClsid(&IID_IStream, NULL));
    proxy.Data1 = 7;
    COUNT(CoGetPSClsid(&ID_OWN, &proxy));
    printf("  %08lX\n", (unsigned long)proxy.Data1);
    COUNT(CoRegisterPSClsid(&ID_OWN, &IID_IMalloc));
    COUNT(CoRegisterPSClsid(&ID_OWN, &ID_AGILE));
    COUNT(CoGetPSClsid(&ID_OWN, &proxy));
    printf("  %08lX\n", (unsigned long)proxy.Data1);
    fresh("a proxy class that is not there");
    COUNT(put(one, &ID_OWN, MSHLFLAGS_NORMAL));
    COUNT(CoAllowUnmarshalerCLSID(&ID_AGILE));
    COUNT(CoRegisterSurrogate(NULL));
}

static void counts(void)
{
    printf("== what packets are good for\n");
    fresh("a weak one beside a normal one that is given back");
    COUNT(put(one, &IID_IStream, MSHLFLAGS_TABLEWEAK));
    COUNT(put(two, &IID_IStream, MSHLFLAGS_NORMAL));
    COUNT(drop(two));
    take("the weak one", one, &IID_IStream);
    fresh("a strong one that is given back beside a normal one");
    COUNT(put(one, &IID_IStream, MSHLFLAGS_TABLESTRONG));
    COUNT(put(two, &IID_IStream, MSHLFLAGS_NORMAL));
    COUNT(drop(one));
    take("the normal one", two, &IID_IStream);
    fresh("a strong one used three times");
    COUNT(put(one, &IID_IStream, MSHLFLAGS_TABLESTRONG));
    take("it", one, &IID_IStream);
    take("it", one, &IID_IStream);
    take("it as the object's own", one, &ID_OWN);
    take("it as it is", one, &ID_NULL);
    COUNT(drop(one));
    take("it", one, &IID_IStream);
    fresh("two strong ones, one given back twice");
    COUNT(put(one, &IID_IStream, MSHLFLAGS_TABLESTRONG));
    COUNT(put(two, &IID_IStream, MSHLFLAGS_TABLESTRONG));
    COUNT(drop(one));
    COUNT(drop(one));
    COUNT(drop(two));
    fresh("two weak ones");
    COUNT(put(one, &IID_IStream, MSHLFLAGS_TABLEWEAK));
    COUNT(put(two, &IID_IStream, MSHLFLAGS_TABLEWEAK));
    COUNT(drop(one));
    COUNT(drop(two));
    fresh("two interfaces, the first used twice");
    COUNT(put(one, &IID_IStream, MSHLFLAGS_NORMAL));
    COUNT(put(two, &IID_IUnknown, MSHLFLAGS_NORMAL));
    take("the first", one, &IID_IStream);
    take("the first", one, &IID_IStream);
    take("the second", two, &IID_IUnknown);
    fresh("two interfaces, the strong one given back");
    COUNT(put(one, &IID_IStream, MSHLFLAGS_TABLESTRONG));
    COUNT(put(two, &IID_IUnknown, MSHLFLAGS_NORMAL));
    COUNT(drop(one));
    take("the first", one, &IID_IStream);
    take("the second", two, &IID_IUnknown);
    fresh("asked for what the object has not");
    COUNT(put(one, &IID_IStream, MSHLFLAGS_NORMAL));
    take("it", one, &IID_IPersist);
    take("it", one, &IID_IStream);
}

static void locks(void)
{
    printf("== CoLockObjectExternal and CoDisconnectObject\n");
    COUNT(CoLockObjectExternal(NULL, TRUE, FALSE));
    COUNT(CoDisconnectObject(NULL, 0));
    COUNT(CoDisconnectObject(&thing.face, 1));
    COUNT(CoDisconnectContext(0));
    COUNT(CoIsHandlerConnected(&thing.face));
    fresh("two locks");
    COUNT(CoLockObjectExternal(&thing.face, TRUE, FALSE));
    COUNT(CoLockObjectExternal(&thing.face, TRUE, FALSE));
    COUNT(CoLockObjectExternal(&thing.face, FALSE, FALSE));
    COUNT(CoLockObjectExternal(&thing.face, FALSE, FALSE));
    COUNT(CoLockObjectExternal(&thing.face, FALSE, TRUE));
    fresh("a lock beside a strong packet");
    COUNT(CoLockObjectExternal(&thing.face, TRUE, FALSE));
    COUNT(put(one, &IID_IStream, MSHLFLAGS_TABLESTRONG));
    COUNT(CoLockObjectExternal(&thing.face, FALSE, TRUE));
    take("it", one, &IID_IStream);
    COUNT(CoLockObjectExternal(&thing.face, FALSE, TRUE));
    take("it, one unlock later", one, &IID_IStream);
    COUNT(drop(one));
    fresh("a lock beside a weak packet, let go with fLastUnlockReleases");
    COUNT(CoLockObjectExternal(&thing.face, TRUE, FALSE));
    COUNT(put(one, &IID_IStream, MSHLFLAGS_TABLEWEAK));
    COUNT(CoLockObjectExternal(&thing.face, FALSE, TRUE));
    take("it", one, &IID_IStream);
    fresh("and without");
    COUNT(CoLockObjectExternal(&thing.face, TRUE, FALSE));
    COUNT(put(one, &IID_IStream, MSHLFLAGS_TABLEWEAK));
    COUNT(CoLockObjectExternal(&thing.face, FALSE, FALSE));
    take("it", one, &IID_IStream);
    COUNT(drop(one));
    fresh("a strong packet given back under a lock");
    COUNT(CoLockObjectExternal(&thing.face, TRUE, FALSE));
    COUNT(put(one, &IID_IStream, MSHLFLAGS_TABLESTRONG));
    COUNT(drop(one));
    take("it", one, &IID_IStream);
    COUNT(CoLockObjectExternal(&thing.face, FALSE, TRUE));
    fresh("disconnected");
    COUNT(CoLockObjectExternal(&thing.face, TRUE, FALSE));
    COUNT(put(one, &IID_IStream, MSHLFLAGS_TABLESTRONG));
    COUNT(CoDisconnectObject(&thing.face, 0));
    take("it", one, &IID_IStream);
    COUNT(drop(one));
    COUNT(CoDisconnectObject(&thing.face, 0));
}

static void standard(void)
{
    static struct object whole = { { &object_table }, 1, &IID_IStream, NULL, NULL, "whole", 0 };
    IMarshal *m = (IMarshal *)JUNK;
    IUnknown *u = NULL, *inner = (IUnknown *)JUNK;
    CLSID class_;
    HRESULT hr;
    printf("== the standard marshaler\n");
    fresh("arguments");
    COUNT(CoGetStandardMarshal(&IID_IStream, &thing.face, 9, NULL, 0, &m));
    COUNT(CoGetStandardMarshal(&IID_IStream, &thing.face, MSHCTX_INPROC, NULL, 0, NULL));
    fresh("in use");
    COUNT(CoGetStandardMarshal(&IID_IStream, &thing.face, MSHCTX_INPROC, NULL, 0, &m));
    COUNT(IMarshal_GetUnmarshalClass(m, &IID_IStream, &thing, MSHCTX_INPROC, NULL, 0, &class_));
    printf("  %08lX\n", (unsigned long)class_.Data1);
    COUNT(IMarshal_MarshalInterface(m, one, &ID_OWN, &thing, MSHCTX_INPROC, NULL, MSHLFLAGS_TABLESTRONG));
    COUNT(IMarshal_MarshalInterface(m, one, &IID_IStream, &thing, MSHCTX_INPROC, NULL, MSHLFLAGS_TABLESTRONG));
    show_packet(one, 32, 64);
    COUNT(IMarshal_UnmarshalInterface(m, one, &IID_IStream, (void **)&u));
    printf("  %s\n", u == &thing.face ? "the object" : place(u));
    rewind_stream(one);
    COUNT(IMarshal_ReleaseMarshalData(m, one));
    take("it", one, &IID_IStream);
    COUNT(IMarshal_DisconnectObject(m, 0));
    COUNT(IMarshal_MarshalInterface(m, two, &IID_IStream, &thing, MSHCTX_INPROC, NULL, MSHLFLAGS_NORMAL));
    IMarshal_Release(m);
    printf("  released: references %ld\n", (long)thing.refs);
    fresh("while there is one, a strong packet is given back");
    COUNT(CoGetStandardMarshal(&IID_IStream, &thing.face, MSHCTX_INPROC, NULL, 0, &m));
    COUNT(put(one, &IID_IStream, MSHLFLAGS_TABLESTRONG));
    COUNT(drop(one));
    take("it", one, &IID_IStream);
    IMarshal_Release(m);
    fresh("while there is one, a normal packet is used");
    COUNT(CoGetStandardMarshal(&IID_IStream, &thing.face, MSHCTX_INPROC, NULL, 0, &m));
    COUNT(put(one, &IID_IStream, MSHLFLAGS_NORMAL));
    take("it", one, &IID_IStream);
    COUNT(CoDisconnectObject(&thing.face, 0));
    IMarshal_Release(m);
    fresh("without an object");
    COUNT(CoGetStandardMarshal(&IID_IStream, NULL, MSHCTX_INPROC, NULL, 0, &m));
    COUNT(IMarshal_MarshalInterface(m, one, &IID_IStream, &thing, MSHCTX_INPROC, NULL, 0));
    COUNT(IMarshal_QueryInterface(m, &IID_IStream, (void **)&u));
    IMarshal_Release(m);
    fresh("as a part of an object");
    COUNT(CoGetStdMarshalEx(&whole.face, SMEXF_HANDLER, &inner));
    printf("  %s\n", place(inner));
    COUNT(CoGetStdMarshalEx(&whole.face, 7, &inner));
    COUNT(CoGetStdMarshalEx(NULL, SMEXF_SERVER, &inner));
    COUNT(CoGetStdMarshalEx(&whole.face, SMEXF_SERVER, NULL));
    COUNT(CoGetStdMarshalEx(&whole.face, SMEXF_SERVER, &inner));
    printf("  the whole has %ld\n", (long)whole.refs);
    whole.inner = inner;
    COUNT(IUnknown_QueryInterface(inner, &IID_IMarshal, (void **)&m));
    printf("  the whole has %ld\n", (long)whole.refs);
    hr = CoMarshalInterface(one, &IID_IStream, &whole.face, MSHCTX_INPROC, NULL, MSHLFLAGS_NORMAL);
    printf("  marshaled: %08lX, the whole has %ld, written to %lu\n", (unsigned long)hr, (long)whole.refs, (unsigned long)at(one));
    rewind_stream(one);
    hr = CoUnmarshalInterface(one, &IID_IStream, (void **)&u);
    printf("  unmarshaled: %08lX, %s, the whole has %ld\n", (unsigned long)hr, u == &whole.face ? "the object" : place(u), (long)whole.refs);
    IMarshal_Release(m);
    whole.inner = NULL;
    printf("  the part goes: %lu\n", (unsigned long)IUnknown_Release(inner));
    fresh("too late for a part");
    COUNT(CoLockObjectExternal(&thing.face, TRUE, FALSE));
    COUNT(CoGetStdMarshalEx(&thing.face, SMEXF_SERVER, &inner));
    COUNT(CoDisconnectObject(&thing.face, 0));
}

static void between_threads(void)
{
    static const IID *const wanted[] = { &IID_IStream, &ID_OWN, &IID_IPersist };
    IStream *s = (IStream *)JUNK;
    IUnknown *u;
    HRESULT hr;
    int i;
    printf("== CoMarshalInterThreadInterfaceInStream\n");
    fresh("arguments");
    COUNT(CoMarshalInterThreadInterfaceInStream(&IID_IStream, &thing.face, NULL));
    COUNT(CoMarshalInterThreadInterfaceInStream(&IID_IStream, NULL, &s));
    printf("  %s\n", place(s));
    COUNT(CoMarshalInterThreadInterfaceInStream(&ID_OWN, &thing.face, &s));
    printf("  %s\n", place(s));
    COUNT(CoGetInterfaceAndReleaseStream(NULL, &IID_IStream, (void **)&u));
    for (i = 0; i < 3; i++) {
        fresh(name_of(wanted[i]));
        COUNT(CoMarshalInterThreadInterfaceInStream(&IID_IStream, &thing.face, &s));
        printf("  at %lu\n", (unsigned long)at(s));
        IStream_AddRef(s);
        u = (IUnknown *)JUNK;
        hr = CoGetInterfaceAndReleaseStream(s, wanted[i], (void **)&u);
        printf("  back: %08lX, %s, references %ld\n", (unsigned long)hr, u == &thing.face ? "the object" : place(u), (long)thing.refs);
        printf("  the stream has %lu\n", (unsigned long)IStream_Release(s));
    }
    fresh("HRESULTs");
    COUNT(CoMarshalHresult(NULL, S_OK));
    COUNT(CoMarshalHresult(one, E_ACCESSDENIED));
    show_packet(one, 0, 0);
    hr = 5;
    COUNT(CoUnmarshalHresult(one, &hr));
    printf("  %08lX\n", (unsigned long)hr);
    COUNT(CoUnmarshalHresult(one, &hr));
    printf("  %08lX\n", (unsigned long)hr);
    COUNT(CoUnmarshalHresult(NULL, &hr));
    COUNT(CoUnmarshalHresult(one, NULL));
}

static DWORD WINAPI use_in_mta(void *enters)
{
    if (enters)
        CoInitializeEx(NULL, COINIT_MULTITHREADED);
    printf("%s the MTA\n", enters ? "in" : "beside");
    take("it", one, &IID_IStream);
    if (enters)
        CoUninitialize();
    return 0;
}

static DWORD WINAPI from_mta(void *arg)
{
    (void)arg;
    CoInitializeEx(NULL, COINIT_MULTITHREADED);
    fresh("an object of the MTA");
    COUNT(put(one, &IID_IStream, MSHLFLAGS_TABLESTRONG));
    on_thread(use_in_mta, JUNK);
    on_thread(use_in_mta, NULL);
    COUNT(put(two, &IID_IUnknown, MSHLFLAGS_TABLESTRONG));
    CoUninitialize();
    printf("  after CoUninitialize: references %ld\n", (long)thing.refs);
    return 0;
}

/* Gives the main thread's packet back while that waits. */
static DWORD WINAPI drop_in_mta(void *arg)
{
    HRESULT hr;
    (void)arg;
    CoInitializeEx(NULL, COINIT_MULTITHREADED);
    hr = drop(one);
    printf("  given back in the MTA: %08lX\n", (unsigned long)hr);
    CoUninitialize();
    return 0;
}

static void apartments(void)
{
    HANDLE t;
    DWORD index;
    CLSID proxy;
    printf("== apartments\n");
    fresh("a packet given back by another one");
    COUNT(put(one, &IID_IStream, MSHLFLAGS_NORMAL));
    t = CreateThread(NULL, 0, drop_in_mta, NULL, 0, NULL);
    CoWaitForMultipleHandles(0, INFINITE, 1, &t, &index);
    CloseHandle(t);
    printf("  references %ld\n", (long)thing.refs);
    take("it", one, &IID_IStream);
    fresh("the end of an STA");
    COUNT(put(one, &IID_IStream, MSHLFLAGS_TABLESTRONG));
    COUNT(CoLockObjectExternal(&thing.face, TRUE, FALSE));
    CoUninitialize();
    printf("  after CoUninitialize: references %ld\n", (long)thing.refs);
    CoInitialize(NULL);
    take("the packet of before", one, &IID_IStream);
    COUNT(drop(one));
    COUNT(CoGetPSClsid(&ID_OWN, &proxy));
    CoUninitialize();
    on_thread(from_mta, NULL);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    CreateStreamOnHGlobal(NULL, TRUE, &one);
    CreateStreamOnHGlobal(NULL, TRUE, &two);
    outside();
    CoInitialize(NULL);
    arguments();
    packets();
    interfaces();
    counts();
    locks();
    standard();
    between_threads();
    apartments();
    return 0;
}
