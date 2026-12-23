/* Objects that go to other apartments by themselves: with the free-threaded
   marshaler, alone and as a part of an object, and with an IMarshal of their
   own. */
// libs: ole32 uuid
#include "helpers/comobj.h"
#include "helpers/comstream.h"
#include "helpers/comcustom.h"

static struct object thing = { { &object_table }, 1, &IID_IStream, NULL, NULL, "thing", 0 };
static IStream *stream;

#define COUNT(call) \
    do { \
        HRESULT hr_ = (HRESULT)(call); \
        printf("  %-58s %08lX, references %ld\n", #call, (unsigned long)hr_, (long)thing.refs); \
    } while (0)

static void take(const IID *iid)
{
    IUnknown *u = (IUnknown *)JUNK;
    HRESULT hr;
    rewind_stream(stream);
    hr = CoUnmarshalInterface(stream, iid, (void **)&u);
    printf("  unmarshal as %s: %08lX, %s, references %ld, at %lu\n", name_of(iid), (unsigned long)hr, u == &thing.face ? "the object" : place(u), (long)thing.refs, (unsigned long)at(stream));
}

static HRESULT drop(void)
{
    rewind_stream(stream);
    return CoReleaseMarshalData(stream);
}

static DWORD WINAPI take_in_mta(void *arg)
{
    (void)arg;
    CoInitializeEx(NULL, COINIT_MULTITHREADED);
    printf("in the MTA\n");
    take(&ID_OWN);
    CoUninitialize();
    return 0;
}

static void faces(const char *whose, IUnknown *of)
{
    static const IID *const iids[] = { &IID_IUnknown, &IID_IMarshal, &ID_AGILE, &IID_IStream, &ID_NO_MARSHAL };
    int i;
    for (i = 0; i < 5; i++) {
        IUnknown *u = (IUnknown *)JUNK;
        HRESULT hr = IUnknown_QueryInterface(of, iids[i], (void **)&u);
        printf("  %s, %s: %08lX, %s, references %ld\n", whose, name_of(iids[i]), (unsigned long)hr, u == of ? "itself" : place(u), (long)thing.refs);
        if (u)
            IUnknown_Release(u);
    }
}

/* The marshaler's own functions, with a stream and nothing around. */
static void by_hand(IMarshal *m)
{
    IUnknown *u;
    CLSID class_;
    DWORD flags, size, i;
    HRESULT hr;
    printf("-- by hand\n");
    for (i = 0; i < 5; i++) {
        size = 7;
        class_.Data1 = 7;
        hr = IMarshal_GetUnmarshalClass(m, &ID_OWN, &thing, i, NULL, 0, &class_);
        printf("  context %lu: %08lX %08lX,", (unsigned long)i, (unsigned long)hr, (unsigned long)class_.Data1);
        if (i == MSHCTX_INPROC || i == MSHCTX_CROSSCTX) {
            hr = IMarshal_GetMarshalSizeMax(m, &ID_OWN, &thing, i, NULL, 0, &size);
            printf(" at most %08lX %lu", (unsigned long)hr, (unsigned long)size);
        }
        printf("\n");
    }
    for (flags = 0; flags < 3; flags++) {
        printf("-- flags %lu\n", (unsigned long)flags);
        thing.refs = 10;
        empty_stream(stream);
        COUNT(IMarshal_MarshalInterface(m, stream, &ID_OWN, &thing, MSHCTX_INPROC, NULL, flags));
        show_packet(stream, 4, 28);
        u = NULL;
        COUNT(IMarshal_UnmarshalInterface(m, stream, &ID_OWN, (void **)&u));
        printf("  %s, at %lu\n", u == &thing.face ? "the object" : place(u), (unsigned long)at(stream));
        rewind_stream(stream);
        COUNT(IMarshal_ReleaseMarshalData(m, stream));
        rewind_stream(stream);
        COUNT(IMarshal_ReleaseMarshalData(m, stream));
    }
    empty_stream(stream);
    COUNT(IMarshal_MarshalInterface(m, stream, &IID_IPersist, &thing, MSHCTX_INPROC, NULL, 0));
    COUNT(IMarshal_ReleaseMarshalData(m, stream));
    COUNT(IMarshal_UnmarshalInterface(m, stream, &ID_OWN, (void **)&u));
    COUNT(IMarshal_DisconnectObject(m, 0));
}

static void free_threaded(void)
{
    IUnknown *inner = (IUnknown *)JUNK;
    IMarshal *m = NULL;
    IStream *s = NULL;
    IUnknown *u = NULL;
    DWORD flags;
    ULONG size;
    printf("== the free-threaded marshaler\n");
    COUNT(CoCreateFreeThreadedMarshaler(NULL, NULL));
    COUNT(CoCreateFreeThreadedMarshaler(NULL, &inner));
    faces("alone", inner);
    printf("  released: %lu\n", (unsigned long)IUnknown_Release(inner));
    COUNT(CoCreateFreeThreadedMarshaler(&thing.face, &inner));
    faces("the part", inner);
    thing.inner = inner;
    COUNT(IUnknown_QueryInterface(&thing.face, &IID_IMarshal, (void **)&m));
    faces("the object's IMarshal", (IUnknown *)m);
    by_hand(m);
    thing.refs = 2;
    IMarshal_Release(m);
    CoInitialize(NULL);
    for (flags = 0; flags < 3; flags++) {
        printf("-- CoMarshalInterface, flags %lu\n", (unsigned long)flags);
        thing.refs = 10;
        empty_stream(stream);
        thing.loud = 1;
        COUNT(CoGetMarshalSizeMax(&size, &ID_OWN, &thing.face, MSHCTX_INPROC, NULL, flags));
        printf("  at most %lu\n", (unsigned long)size);
        COUNT(CoMarshalInterface(stream, &ID_OWN, &thing.face, MSHCTX_INPROC, NULL, flags));
        show_packet(stream, 52, 76);
        take(&ID_OWN);
        take(&IID_IStream);
        thing.loud = 0;
        on_thread(take_in_mta, NULL);
        COUNT(drop());
        COUNT(drop());
    }
    printf("-- through a stream of COM's\n");
    thing.refs = 1;
    COUNT(CoMarshalInterThreadInterfaceInStream(&ID_OWN, &thing.face, &s));
    COUNT(CoGetInterfaceAndReleaseStream(s, &ID_OWN, (void **)&u));
    printf("  %s\n", u == &thing.face ? "the object" : place(u));
    empty_stream(stream);
    COUNT(CoMarshalInterface(stream, &IID_IPersist, &thing.face, MSHCTX_INPROC, NULL, 0));
    printf("  written to %lu\n", (unsigned long)at(stream));
    COUNT(CoMarshalInterface(stream, &ID_OWN, &thing.face, MSHCTX_LOCAL, NULL, 0));
    COUNT(CoDisconnectObject(&thing.face, 0));
    thing.inner = NULL;
    printf("  the part goes: %lu\n", (unsigned long)IUnknown_Release(inner));
    printf("-- IAgileObject alone, and INoMarshal\n");
    thing.refs = 1;
    thing.also = &ID_AGILE;
    COUNT(CoMarshalInterface(stream, &ID_OWN, &thing.face, MSHCTX_INPROC, NULL, 0));
    thing.also = &ID_NO_MARSHAL;
    COUNT(CoMarshalInterface(stream, &IID_IUnknown, &thing.face, MSHCTX_INPROC, NULL, 0));
    COUNT(CoMarshalInterThreadInterfaceInStream(&IID_IUnknown, &thing.face, &s));
    printf("  %s\n", place(s));
    thing.also = &IID_IStream;
    CoUninitialize();
}

static void own(void)
{
    DWORD cookie = 0;
    ULONG size = 0;
    printf("== an IMarshal of its own\n");
    CoInitialize(NULL);
    custom_object = &thing;
    thing.marshal = &letters;
    thing.refs = 1;
    empty_stream(stream);
    TRY(CoRegisterClassObject(&CLSID_LETTERS, (IUnknown *)&letters_factory, CLSCTX_INPROC_SERVER, REGCLS_MULTIPLEUSE, &cookie));
    thing.loud = 1;
    COUNT(CoGetMarshalSizeMax(&size, &ID_OWN, &thing.face, MSHCTX_INPROC, NULL, 0));
    printf("  at most %lu\n", (unsigned long)size);
    COUNT(CoMarshalInterface(stream, &ID_OWN, &thing.face, MSHCTX_INPROC, NULL, MSHLFLAGS_TABLESTRONG));
    show_packet(stream, 0, 0);
    take(&ID_OWN);
    take(&IID_IStream);
    take(&ID_NULL);
    COUNT(drop());
    printf("  at %lu\n", (unsigned long)at(stream));
    COUNT(CoDisconnectObject(&thing.face, 0));
    printf("-- GetUnmarshalClass fails\n");
    empty_stream(stream);
    class_answer = E_FAIL;
    COUNT(CoMarshalInterface(stream, &ID_OWN, &thing.face, MSHCTX_INPROC, NULL, 0));
    printf("  written to %lu\n", (unsigned long)at(stream));
    class_answer = S_OK;
    printf("-- MarshalInterface fails\n");
    marshal_answer = E_ACCESSDENIED;
    COUNT(CoMarshalInterface(stream, &ID_OWN, &thing.face, MSHCTX_INPROC, NULL, 0));
    printf("  written to %lu\n", (unsigned long)at(stream));
    marshal_answer = S_OK;
    printf("-- an interface the object has not\n");
    empty_stream(stream);
    COUNT(CoMarshalInterface(stream, &IID_IPersist, &thing.face, MSHCTX_INPROC, NULL, 0));
    take(&ID_OWN);
    printf("-- a class that is not there any more\n");
    thing.loud = 0;
    TRY(CoRevokeClassObject(cookie));
    take(&ID_OWN);
    COUNT(drop());
    thing.marshal = NULL;
    CoUninitialize();
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    CreateStreamOnHGlobal(NULL, TRUE, &stream);
    free_threaded();
    own();
    return 0;
}
