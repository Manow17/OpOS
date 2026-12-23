/* A packet is unmarshaled while the last other one is given back, and nobody
   else has the object: it must not go before the program has its reference.
   The object gives the other packet back itself, inside the AddRef that
   unmarshaling calls, which on two threads would need luck. */
// libs: ole32 uuid
#include "helpers/comobj.h"
#include "helpers/comstream.h"

static struct object thing = { { NULL }, 1, &IID_IStream, NULL, NULL, "thing", 0 };
static IStream *one, *two;
static int armed, gone;
static HRESULT given;

static ULONG STDMETHODCALLTYPE add_ref(IUnknown *this_)
{
    if (armed) {
        armed = 0;
        rewind_stream(two);
        given = CoReleaseMarshalData(two);
    }
    return object_add_ref(this_);
}

static ULONG STDMETHODCALLTYPE release(IUnknown *this_)
{
    ULONG left = object_release(this_);
    gone |= left == 0;
    return left;
}

static IUnknownVtbl thing_table = { object_query, add_ref, release };

static void unmarshal(const char *where, DWORD apartment, const IID *iid)
{
    IUnknown *u = NULL;
    HRESULT hr;
    printf("%s, %s\n", where, name_of(iid));
    CoInitializeEx(NULL, apartment);
    thing.refs = 1;
    gone = 0;
    empty_stream(one);
    empty_stream(two);
    TRY(CoMarshalInterface(one, iid, &thing.face, MSHCTX_INPROC, NULL, MSHLFLAGS_NORMAL));
    TRY(CoMarshalInterface(two, iid, &thing.face, MSHCTX_INPROC, NULL, MSHLFLAGS_NORMAL));
    IUnknown_Release(&thing.face);
    rewind_stream(one);
    armed = 1;
    hr = CoUnmarshalInterface(one, iid, (void **)&u);
    printf("  unmarshaled %08lX, the other one given back %08lX, %s\n", (unsigned long)hr, (unsigned long)given, u == &thing.face ? "the object" : place(u));
    printf("  the object %s, references %ld\n", gone ? "went meanwhile" : "stayed", (long)thing.refs);
    CoUninitialize();
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    thing.face.lpVtbl = &thing_table;
    CreateStreamOnHGlobal(NULL, TRUE, &one);
    CreateStreamOnHGlobal(NULL, TRUE, &two);
    unmarshal("in an STA", COINIT_APARTMENTTHREADED, &IID_IStream);
    unmarshal("in an STA", COINIT_APARTMENTTHREADED, &IID_IUnknown);
    unmarshal("in the MTA", COINIT_MULTITHREADED, &IID_IStream);
    unmarshal("in the MTA", COINIT_MULTITHREADED, &IID_IUnknown);
    return 0;
}
