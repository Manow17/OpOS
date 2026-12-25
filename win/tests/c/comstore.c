/* OleSaveToStream, OleLoadFromStream, WriteClassStm, ReadClassStm: an object
   that writes itself into a stream behind its class, and what is asked of it. */
// libs: ole32 uuid
#define COBJMACROS
#include <windows.h>
#include <ole2.h>
#include <stdio.h>

static const GUID CLSID_Own = {0x0F05C0DE, 1, 2, {3, 4, 5, 6, 7, 8, 9, 10}};
static const GUID CLSID_None = {0x0F05C0DE, 9, 9, {3, 4, 5, 6, 7, 8, 9, 10}};

static HRESULT class_answer = S_OK, save_answer = S_OK, load_answer = S_OK;
static int persists = 1, value = 42;
static LONG refs = 1;

static const char *name(REFIID iid)
{
    return IsEqualGUID(iid, &IID_IUnknown) ? "IUnknown" : IsEqualGUID(iid, &IID_IPersistStream) ? "IPersistStream"
         : IsEqualGUID(iid, &IID_IPersist) ? "IPersist" : IsEqualGUID(iid, &IID_IClassFactory) ? "IClassFactory" : "another";
}

static HRESULT STDMETHODCALLTYPE query(IPersistStream *this, REFIID iid, void **out)
{
    BOOL has = IsEqualGUID(iid, &IID_IUnknown) || IsEqualGUID(iid, &IID_IPersist) || (persists && IsEqualGUID(iid, &IID_IPersistStream));
    printf("  asked for %s\n", name(iid));
    *out = has ? this : NULL;
    if (has)
        refs++;
    return has ? S_OK : E_NOINTERFACE;
}

static ULONG STDMETHODCALLTYPE addref(IPersistStream *this)
{
    (void)this;
    return ++refs;
}

static ULONG STDMETHODCALLTYPE release(IPersistStream *this)
{
    (void)this;
    return --refs;
}

static HRESULT STDMETHODCALLTYPE class_of(IPersistStream *this, CLSID *out)
{
    (void)this;
    printf("  GetClassID\n");
    *out = CLSID_Own;
    return class_answer;
}

static HRESULT STDMETHODCALLTYPE is_dirty(IPersistStream *this)
{
    (void)this;
    printf("  IsDirty\n");
    return S_OK;
}

static HRESULT STDMETHODCALLTYPE load(IPersistStream *this, IStream *s)
{
    ULONG n = 0;
    HRESULT r = IStream_Read(s, &value, 4, &n);
    (void)this;
    printf("  Load: %lx, %lu bytes, %d\n", (unsigned long)r, (unsigned long)n, value);
    return load_answer;
}

static HRESULT STDMETHODCALLTYPE save(IPersistStream *this, IStream *s, BOOL clear)
{
    (void)this;
    printf("  Save, clear %d\n", clear);
    IStream_Write(s, &value, 4, NULL);
    return save_answer;
}

static HRESULT STDMETHODCALLTYPE most(IPersistStream *this, ULARGE_INTEGER *size)
{
    (void)this;
    size->QuadPart = 4;
    return S_OK;
}

static IPersistStreamVtbl table = {query, addref, release, class_of, is_dirty, load, save, most};
static IPersistStream object = {&table};

static HRESULT STDMETHODCALLTYPE factory_query(IClassFactory *this, REFIID iid, void **out)
{
    BOOL has = IsEqualGUID(iid, &IID_IUnknown) || IsEqualGUID(iid, &IID_IClassFactory);
    *out = has ? this : NULL;
    return has ? S_OK : E_NOINTERFACE;
}

static ULONG STDMETHODCALLTYPE same(IClassFactory *this)
{
    (void)this;
    return 1;
}

static HRESULT STDMETHODCALLTYPE create(IClassFactory *this, IUnknown *outer, REFIID iid, void **out)
{
    (void)this;
    printf("  CreateInstance of %s, part of another %d\n", name(iid), outer != NULL);
    return query(&object, iid, out);
}

static HRESULT STDMETHODCALLTYPE lock(IClassFactory *this, BOOL on)
{
    (void)this;
    (void)on;
    return S_OK;
}

static IClassFactoryVtbl factory_table = {factory_query, same, same, create, lock};
static IClassFactory factory = {&factory_table};

static void at(IStream *s, LONG where)
{
    LARGE_INTEGER to;
    to.QuadPart = where;
    IStream_Seek(s, to, STREAM_SEEK_SET, NULL);
}

static ULONG here(IStream *s)
{
    LARGE_INTEGER none;
    ULARGE_INTEGER now;
    none.QuadPart = 0;
    IStream_Seek(s, none, STREAM_SEEK_CUR, &now);
    return (ULONG)now.QuadPart;
}

static void loaded(const char *what, IStream *s, REFIID iid)
{
    void *out = (void *)1;
    HRESULT r;
    printf("%s\n", what);
    r = OleLoadFromStream(s, iid, &out);
    printf("%lx, %s, at %lu, %ld references\n", (unsigned long)r, out == &object ? "the object" : out ? "something" : "nothing", (unsigned long)here(s), (long)refs);
    refs = 1;
}

int main(void)
{
    IStream *s;
    CLSID id;
    DWORD cookie;
    HRESULT r;
    int i;
    setvbuf(stdout, NULL, _IONBF, 0);
    CoInitialize(NULL);
    CreateStreamOnHGlobal(NULL, TRUE, &s);
    CoRegisterClassObject(&CLSID_Own, (IUnknown *)&factory, CLSCTX_INPROC_SERVER, REGCLS_MULTIPLEUSE, &cookie);

    printf("save\n");
    r = OleSaveToStream(&object, s);
    printf("%lx, at %lu\n", (unsigned long)r, (unsigned long)here(s));
    at(s, 0);
    r = ReadClassStm(s, &id);
    printf("the class: %lx, %d, at %lu\n", (unsigned long)r, IsEqualGUID(&id, &CLSID_Own), (unsigned long)here(s));
    class_answer = E_FAIL;
    r = OleSaveToStream(&object, s);
    printf("no class: %lx, at %lu\n", (unsigned long)r, (unsigned long)here(s));
    class_answer = S_OK;
    save_answer = 0x80049999;
    r = OleSaveToStream(&object, s);
    printf("not saved: %lx, at %lu\n", (unsigned long)r, (unsigned long)here(s));
    save_answer = S_FALSE;
    at(s, 0);
    r = OleSaveToStream(&object, s);
    printf("saved in another way: %lx\n", (unsigned long)r);
    save_answer = S_OK;
    at(s, 0);
    printf("nothing: %lx", (unsigned long)OleSaveToStream(NULL, s));
    printf(" at %lu", (unsigned long)here(s));
    printf(" %lx\n", (unsigned long)OleSaveToStream(&object, NULL));

    value = 0;
    at(s, 0);
    loaded("load", s, &IID_IUnknown);
    at(s, 0);
    loaded("as another", s, &IID_IClassFactory);
    at(s, 0);
    load_answer = 0x80049998;
    loaded("not loaded", s, &IID_IUnknown);
    load_answer = S_OK;
    persists = 0;
    at(s, 0);
    loaded("cannot load", s, &IID_IUnknown);
    persists = 1;
    at(s, 30);
    loaded("at the end", s, &IID_IUnknown);
    at(s, 10);
    loaded("a part of a class", s, &IID_IUnknown);
    at(s, 0);
    printf("write a class: %lx", (unsigned long)WriteClassStm(s, &CLSID_None));
    printf(" at %lu\n", (unsigned long)here(s));
    at(s, 0);
    loaded("a class nobody has", s, &IID_IUnknown);
    at(s, 0);
    WriteClassStm(s, &GUID_NULL);
    at(s, 0);
    loaded("no class", s, &IID_IUnknown);
    printf("no stream: %lx", (unsigned long)WriteClassStm(NULL, &CLSID_None));
    printf(" %lx", (unsigned long)ReadClassStm(NULL, &id));
    printf(" %lx\n", (unsigned long)ReadClassStm(s, NULL));
    at(s, 30);
    memset(&id, 1, sizeof id);
    r = ReadClassStm(s, &id);
    printf("read at the end: %lx,", (unsigned long)r);
    for (i = 0; i < 4; i++)
        printf(" %x", ((BYTE *)&id)[i]);
    printf("\n");
    CoRevokeClassObject(cookie);
    IStream_Release(s);
    CoUninitialize();
    return 0;
}
