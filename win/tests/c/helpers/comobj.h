/* An object that counts its references and says what it is asked for. */
#include "comtest.h"

/* An object with IUnknown, ID_OWN and one interface more, which can have a
   marshaler: a part of it (IMarshal is asked of `inner`), or `marshal`. */
struct object {
    IUnknown face;
    LONG refs;
    const IID *also;
    IUnknown *inner;
    IMarshal *marshal;
    const char *name;
    int loud;
};

static const char *name_of(REFIID iid)
{
    return IsEqualGUID(iid, &IID_IUnknown) ? "IUnknown"
        : IsEqualGUID(iid, &ID_OWN) ? "own"
        : IsEqualGUID(iid, &ID_NULL) ? "null"
        : IsEqualGUID(iid, &ID_AGILE) ? "IAgileObject"
        : IsEqualGUID(iid, &ID_NO_MARSHAL) ? "INoMarshal"
        : IsEqualGUID(iid, &IID_IMarshal) ? "IMarshal"
        : IsEqualGUID(iid, &IID_IStream) ? "IStream"
        : IsEqualGUID(iid, &IID_IClassFactory) ? "IClassFactory"
        : IsEqualGUID(iid, &IID_IMalloc) ? "IMalloc"
        : IsEqualGUID(iid, &IID_IDispatch) ? "IDispatch"
        : IsEqualGUID(iid, &IID_IPersist) ? "IPersist"
        : IsEqualGUID(iid, &IID_IMessageFilter) ? "IMessageFilter"
        : NULL;
}

static HRESULT STDMETHODCALLTYPE object_query(IUnknown *this_, REFIID iid, void **out)
{
    struct object *o = (struct object *)this_;
    HRESULT hr = E_NOINTERFACE;
    *out = NULL;
    if (IsEqualGUID(iid, &IID_IUnknown) || IsEqualGUID(iid, &ID_OWN) || (o->also && IsEqualGUID(iid, o->also)))
        *out = this_;
    else if (o->marshal && IsEqualGUID(iid, &IID_IMarshal))
        *out = o->marshal;
    else if (o->inner && IsEqualGUID(iid, &IID_IMarshal))
        hr = IUnknown_QueryInterface(o->inner, iid, out);
    if (*out && hr != S_OK) {
        o->refs++;
        hr = S_OK;
    }
    /* COM asks for more than is documented: those stay unsaid. */
    if (o->loud && name_of(iid))
        printf("    %s: QueryInterface %s: %08lX\n", o->name, name_of(iid), (unsigned long)hr);
    return hr;
}

static ULONG STDMETHODCALLTYPE object_add_ref(IUnknown *this_)
{
    return InterlockedIncrement(&((struct object *)this_)->refs);
}

static ULONG STDMETHODCALLTYPE object_release(IUnknown *this_)
{
    struct object *o = (struct object *)this_;
    LONG left = InterlockedDecrement(&o->refs);
    if (o->loud && left == 0)
        printf("    %s: the last reference\n", o->name);
    return left;
}

static IUnknownVtbl object_table = { object_query, object_add_ref, object_release };
