/* Aggregation: an object of this program with a server's object inside
   (helpers/comserver.dll.c), whose interfaces it hands out as its own. */
// libs: ole32 uuid advapi32
#define COBJMACROS
#include "helpers/comserver.h"

struct outer {
    IUnknown face;
    LONG refs;
    IUnknown *inner;
};

static HRESULT STDMETHODCALLTYPE outer_query(IUnknown *this, REFIID iid, void **out)
{
    struct outer *o = (struct outer *)this;
    printf("  outer: QueryInterface %s\n", IsEqualGUID(iid, &IID_IUnknown) ? "IUnknown" : IsEqualGUID(iid, &IID_ICounter) ? "ICounter" : IsEqualGUID(iid, &IID_ILabel) ? "ILabel" : "another interface");
    if (IsEqualGUID(iid, &IID_IUnknown)) {
        *out = this;
        o->refs++;
        return S_OK;
    }
    if (o->inner)
        return IUnknown_QueryInterface(o->inner, iid, out);
    *out = NULL;
    return E_NOINTERFACE;
}

static ULONG STDMETHODCALLTYPE outer_addref(IUnknown *this)
{
    ULONG n = ++((struct outer *)this)->refs;
    printf("  outer: AddRef: %lu\n", (unsigned long)n);
    return n;
}

static ULONG STDMETHODCALLTYPE outer_release(IUnknown *this)
{
    ULONG n = --((struct outer *)this)->refs;
    printf("  outer: Release: %lu\n", (unsigned long)n);
    return n;
}

static IUnknownVtbl outer_table = { outer_query, outer_addref, outer_release };

static void whole(struct outer *o)
{
    ICounter *counter = NULL;
    ILabel *label = NULL;
    IUnknown *own = NULL;
    void *none = (void *)1;
    LONG value = 0;
    char text[16];
    HRESULT hr = CoCreateInstance(&CLSID_Aggregate, &o->face, CLSCTX_INPROC_SERVER, &IID_IUnknown, (void **)&o->inner);
    printf("the inside: %08lX, %s, %ld references to the outside\n", (unsigned long)hr, o->inner ? "set" : "NULL", (long)o->refs);
    if (hr < 0)
        return;
    hr = IUnknown_QueryInterface(&o->face, &IID_ICounter, (void **)&counter);
    printf("ICounter of the outside: %08lX, %ld references\n", (unsigned long)hr, (long)o->refs);
    hr = ICounter_QueryInterface(counter, &IID_ILabel, (void **)&label);
    printf("ILabel of ICounter: %08lX, %ld references\n", (unsigned long)hr, (long)o->refs);
    hr = ILabel_QueryInterface(label, &IID_IUnknown, (void **)&own);
    printf("IUnknown of ILabel: %08lX, the outside's: %d\n", (unsigned long)hr, own == &o->face);
    hr = ILabel_QueryInterface(label, &IID_INobody, &none);
    printf("nobody's interface: %08lX, %s\n", (unsigned long)hr, none ? "set" : "NULL");
    ICounter_Next(counter, &value);
    ILabel_Text(label, text, sizeof text);
    printf("%s counted to %ld\n", text, (long)value);
    IUnknown_Release(own);
    ILabel_Release(label);
    ICounter_Release(counter);
    IUnknown_Release(o->inner);
    o->inner = NULL;
    printf("at the end %ld references to the outside\n", (long)o->refs);
}

static void refused(struct outer *o, const char *what, REFCLSID clsid, REFIID iid)
{
    void *p = (void *)1;
    HRESULT hr = CoCreateInstance(clsid, &o->face, CLSCTX_INPROC_SERVER, iid, &p);
    printf("%s: %08lX, %s, %ld references to the outside\n", what, (unsigned long)hr, p ? "set" : "NULL", (long)o->refs);
}

int main(void)
{
    struct outer o = { { &outer_table }, 1, NULL };
    MULTI_QI q[3];
    HRESULT hr;
    int i;
    setvbuf(stdout, NULL, _IONBF, 0);
    server_remove_all();
    server_register(&CLSID_Aggregate, "comserver.dll", "Both");
    server_register(&CLSID_Plain, "comserver.dll", "Both");
    CoInitialize(NULL);
    whole(&o);
    server_hold("comserver.dll", 2);
    whole(&o);
    refused(&o, "another interface than IUnknown", &CLSID_Aggregate, &IID_ICounter);
    refused(&o, "a class that cannot", &CLSID_Plain, &IID_IUnknown);
    refused(&o, "a class that cannot, again", &CLSID_Plain, &IID_IUnknown);
    refused(&o, "no class", &CLSID_Unknown1, &IID_IUnknown);

    memset(q, 0, sizeof q);
    q[0].pIID = &IID_IUnknown;
    q[1].pIID = &IID_ICounter;
    q[2].pIID = &IID_INobody;
    hr = CoCreateInstanceEx(&CLSID_Aggregate, &o.face, CLSCTX_INPROC_SERVER, NULL, 3, q);
    printf("several: %08lX, %ld references to the outside\n", (unsigned long)hr, (long)o.refs);
    for (i = 0; i < 3; i++)
        printf("  %08lX, %s\n", (unsigned long)q[i].hr, q[i].pItf ? "set" : "NULL");
    IUnknown_Release(q[1].pItf);
    IUnknown_Release(q[0].pItf);
    server_hold("comserver.dll", 0);
    CoUninitialize();
    server_remove_all();
    return 0;
}
