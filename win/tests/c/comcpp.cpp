// libs: ole32 uuid advapi32
/* COM as a C++ program uses it: a smart pointer, errors thrown as
 * exceptions, a class factory template, an object of the test server inside
 * another object, worker threads that share an object through the global
 * interface table and a stream, a settings record written to and read from
 * a memory stream. The program's own object prints its references, so every
 * AddRef and Release that ole32 makes shows. */
#ifndef _CRT_SECURE_NO_WARNINGS
#define _CRT_SECURE_NO_WARNINGS
#endif
#include <windows.h>
#include <objbase.h>
#include <stdio.h>
#include <string.h>
#include "helpers/comserver.h"

/* {5C0F1E72-...}: the program's own class and ole32's table. */
static const GUID CLSID_Clock = { 0x5C0F1E72, 0x0B5D, 0x4E0A, { 0x9A, 0x3C, 0x4F, 0x70, 0x4F, 0x53, 0x08, 0x01 } };
static const GUID CLSID_Table = { 0x00000323, 0, 0, { 0xC0, 0, 0, 0, 0, 0, 0, 0x46 } };
static const GUID IID_Table = { 0x00000146, 0, 0, { 0xC0, 0, 0, 0, 0, 0, 0, 0x46 } };

/* ------------------------------------------------------- the toolbox ---- */

struct ComError {
    HRESULT hr;
    const char *what;
};

static void check(HRESULT hr, const char *what)
{
    if (FAILED(hr))
        throw ComError{ hr, what };
}

struct Apartment {
    explicit Apartment(DWORD flags) { check(CoInitializeEx(NULL, flags), "CoInitializeEx"); }
    ~Apartment() { CoUninitialize(); }
};

template <class T> class Com {
    T *p;
public:
    Com() : p(NULL) {}
    Com(const Com &o) : p(o.p) { if (p) p->AddRef(); }
    ~Com() { reset(); }
    Com &operator=(Com o) { T *t = p; p = o.p; o.p = t; return *this; }
    void reset() { if (p) { T *t = p; p = NULL; t->Release(); } }
    T *get() const { return p; }
    T *operator->() const { return p; }
    T **put() { reset(); return &p; }
    void **putv() { return reinterpret_cast<void **>(put()); }
};

/* ------------------------------------------------- an object of ours ---- */

/* A counter that says what is done with it, and that holds an object of the
   server inside it: ILabel is the inner object's own. */
class Clock : public ICounter {
    LONG refs, value;
    IUnknown *inner;
public:
    static LONG living;
    Clock() : refs(1), value(100), inner(NULL)
    {
        living++;
        printf("  a clock begins\n");
    }
    virtual ~Clock()
    {
        /* The inner object may hand calls to us while it ends. */
        refs = 1000;
        if (inner)
            inner->Release();
        living--;
        printf("  a clock ends\n");
    }
    HRESULT build() { return CoCreateInstance(CLSID_Aggregate, static_cast<ICounter *>(this), CLSCTX_INPROC_SERVER, IID_IUnknown, reinterpret_cast<void **>(&inner)); }
    STDMETHODIMP QueryInterface(REFIID iid, void **out)
    {
        if (IsEqualIID(iid, IID_IUnknown) || IsEqualIID(iid, IID_ICounter)) {
            *out = static_cast<ICounter *>(this);
            AddRef();
            return S_OK;
        }
        *out = NULL;
        return inner ? inner->QueryInterface(iid, out) : E_NOINTERFACE;
    }
    STDMETHODIMP_(ULONG) AddRef() { return InterlockedIncrement(&refs); }
    STDMETHODIMP_(ULONG) Release()
    {
        ULONG n = InterlockedDecrement(&refs);
        if (n == 0)
            delete this;
        return n;
    }
    STDMETHODIMP Next(LONG *v)
    {
        *v = InterlockedIncrement(&value);
        return S_OK;
    }
};
LONG Clock::living;

template <class T> class Factory : public IClassFactory {
    LONG refs;
public:
    Factory() : refs(1) {}
    virtual ~Factory() { printf("  the factory ends\n"); }
    STDMETHODIMP QueryInterface(REFIID iid, void **out)
    {
        *out = IsEqualIID(iid, IID_IUnknown) || IsEqualIID(iid, IID_IClassFactory) ? static_cast<IClassFactory *>(this) : NULL;
        if (!*out)
            return E_NOINTERFACE;
        AddRef();
        return S_OK;
    }
    STDMETHODIMP_(ULONG) AddRef() { return InterlockedIncrement(&refs); }
    STDMETHODIMP_(ULONG) Release()
    {
        ULONG n = InterlockedDecrement(&refs);
        if (n == 0)
            delete this;
        return n;
    }
    STDMETHODIMP CreateInstance(IUnknown *outer, REFIID iid, void **out)
    {
        *out = NULL;
        if (outer)
            return CLASS_E_NOAGGREGATION;
        T *t = new T;
        HRESULT hr = t->build();
        if (SUCCEEDED(hr))
            hr = t->QueryInterface(iid, out);
        t->Release();
        return hr;
    }
    STDMETHODIMP LockServer(BOOL) { return S_OK; }
};

/* ------------------------------------------------------------- parts ---- */

static ULONG count(IUnknown *p)
{
    p->AddRef();
    return p->Release();
}

/* The class exists in this program only, and is made of two objects. */
static void own_class()
{
    printf("a class of the program\n");
    Com<ICounter> clock;
    HRESULT hr = CoCreateInstance(CLSID_Clock, NULL, CLSCTX_INPROC_SERVER, IID_ICounter, clock.putv());
    printf("before it is registered: %08lX\n", (unsigned long)hr);
    DWORD cookie = 0;
    {
        IClassFactory *f = new Factory<Clock>;
        hr = CoRegisterClassObject(CLSID_Clock, f, CLSCTX_INPROC_SERVER, REGCLS_MULTIPLEUSE, &cookie);
        f->Release();
        check(hr, "CoRegisterClassObject");
    }
    check(CoCreateInstance(CLSID_Clock, NULL, CLSCTX_INPROC_SERVER, IID_ICounter, clock.putv()), "a clock");
    LONG v = 0;
    clock->Next(&v);
    printf("the clock says %ld, %lu reference(s)\n", v, count(clock.get()));

    Com<ILabel> label;
    Com<IUnknown> a, b;
    check(clock->QueryInterface(IID_ILabel, label.putv()), "the inner object's label");
    char text[32];
    label->Text(text, sizeof text);
    check(clock->QueryInterface(IID_IUnknown, a.putv()), "IUnknown of the clock");
    check(label->QueryInterface(IID_IUnknown, b.putv()), "IUnknown of its label");
    printf("the label says %s; one object: %d; %lu reference(s)\n", text, a.get() == b.get(), count(clock.get()));

    check(CoRevokeClassObject(cookie), "CoRevokeClassObject");
    hr = CoCreateInstance(CLSID_Clock, NULL, CLSCTX_INPROC_SERVER, IID_ICounter, a.putv());
    printf("after it is revoked: %08lX\n", (unsigned long)hr);
}

/* A constructor's failure in the middle of a function gives everything back. */
static void thrown()
{
    printf("errors as exceptions\n");
    static const struct {
        const GUID *clsid;
        const GUID *iid;
        const char *what;
    } tries[] = {
        { &CLSID_Plain, &IID_ICounter, "Plain" },
        { &CLSID_Plain, &IID_INobody, "Plain without the interface" },
        { &CLSID_Unmade, &IID_ICounter, "Unmade" },
        { &CLSID_Refused, &IID_ICounter, "Refused" },
        { &CLSID_Unknown1, &IID_ICounter, "a class nobody registered" },
    };
    for (size_t i = 0; i < sizeof tries / sizeof *tries; i++) {
        try {
            Com<ICounter> first, p;
            check(CoCreateInstance(CLSID_Plain, NULL, CLSCTX_ALL, IID_ICounter, first.putv()), "the first");
            check(CoCreateInstance(*tries[i].clsid, NULL, CLSCTX_ALL, *tries[i].iid, p.putv()), tries[i].what);
            LONG v = 0;
            p->Next(&v);
            printf("%s: made, says %ld\n", tries[i].what, v);
        } catch (const ComError &e) {
            printf("%s: %08lX\n", e.what, (unsigned long)e.hr);
        }
    }
}

struct Job {
    IGlobalInterfaceTable *table;
    DWORD cookie;
    IStream *stream;
    LONG sum;
    HRESULT hr[3];
};

/* A worker in the MTA: the object marshals itself, so it comes as it is. */
static DWORD WINAPI worker(void *arg)
{
    Job *job = static_cast<Job *>(arg);
    try {
        Apartment mta(COINIT_MULTITHREADED);
        Com<ICounter> c, d;
        job->hr[0] = job->table->GetInterfaceFromGlobal(job->cookie, IID_ICounter, c.putv());
        check(job->hr[0], "from the table");
        job->hr[1] = CoGetInterfaceAndReleaseStream(job->stream, IID_ICounter, d.putv());
        check(job->hr[1], "from the stream");
        job->hr[2] = c.get() == d.get() ? S_OK : S_FALSE;
        for (int i = 0; i < 500; i++) {
            LONG v = 0;
            (i & 1 ? c : d)->Next(&v);
            InterlockedExchangeAdd(&job->sum, v);
        }
    } catch (const ComError &) {
    }
    return 0;
}

static void workers()
{
    printf("threads that share an object\n");
    Com<IGlobalInterfaceTable> table;
    check(CoCreateInstance(CLSID_Table, NULL, CLSCTX_INPROC_SERVER, IID_Table, table.putv()), "the table");
    Com<ICounter> counter;
    check(CoCreateInstance(CLSID_Free, NULL, CLSCTX_INPROC_SERVER, IID_ICounter, counter.putv()), "Free");
    Job job[4];
    HANDLE thread[4];
    memset(job, 0, sizeof job);
    for (int i = 0; i < 4; i++) {
        job[i].table = table.get();
        check(table->RegisterInterfaceInGlobal(counter.get(), IID_ICounter, &job[i].cookie), "into the table");
        check(CoMarshalInterThreadInterfaceInStream(IID_ICounter, counter.get(), &job[i].stream), "into a stream");
    }
    for (int i = 0; i < 4; i++)
        thread[i] = CreateThread(NULL, 0, worker, &job[i], 0, NULL);
    WaitForMultipleObjects(4, thread, TRUE, INFINITE);
    LONG sum = 0;
    for (int i = 0; i < 4; i++) {
        CloseHandle(thread[i]);
        printf("worker %d: %08lX %08lX %08lX\n", i, (unsigned long)job[i].hr[0], (unsigned long)job[i].hr[1], (unsigned long)job[i].hr[2]);
        sum += job[i].sum;
        check(table->RevokeInterfaceFromGlobal(job[i].cookie), "out of the table");
    }
    LONG v = 0;
    counter->Next(&v);
    printf("the sum of 1 to 2000 is %ld, next is %ld, %lu reference(s)\n", sum, v, count(counter.get()));
}

/* Settings as programs save them: PROPVARIANTs into a stream and back. */
static void settings()
{
    printf("settings in a stream\n");
    Com<IStream> s;
    check(CreateStreamOnHGlobal(NULL, TRUE, s.put()), "CreateStreamOnHGlobal");
    PROPVARIANT v, w;
    PropVariantInit(&v);
    PropVariantInit(&w);
    v.vt = VT_LPWSTR;
    v.pwszVal = static_cast<WCHAR *>(CoTaskMemAlloc(8 * sizeof(WCHAR)));
    if (!v.pwszVal)
        throw ComError{ E_OUTOFMEMORY, "task memory" };
    memcpy(v.pwszVal, L"Volume!", 8 * sizeof(WCHAR));
    check(PropVariantCopy(&w, &v), "PropVariantCopy");
    printf("a copy of its own: %d\n", v.pwszVal != w.pwszVal && memcmp(v.pwszVal, w.pwszVal, 16) == 0);
    ULONG n = 0;
    check(s->Write(w.pwszVal, 16, &n), "Write");
    PropVariantClear(&v);
    PropVariantClear(&w);
    GUID id = CLSID_Clock;
    check(s->Write(&id, sizeof id, &n), "Write");
    LARGE_INTEGER to;
    to.QuadPart = 16;
    check(s->Seek(to, STREAM_SEEK_SET, NULL), "Seek");
    GUID back;
    check(s->Read(&back, sizeof back, &n), "Read");
    LPOLESTR text = NULL;
    check(StringFromCLSID(back, &text), "StringFromCLSID");
    char ascii[40];
    for (int i = 0; i < 39; i++)
        ascii[i] = static_cast<char>(text[i]);
    CLSID again;
    HRESULT hr = CLSIDFromString(text, &again);
    CoTaskMemFree(text);
    printf("%lu bytes back: %s, %08lX, the same: %d\n", n, ascii, (unsigned long)hr, IsEqualGUID(again, id) != 0);
}

int main()
{
    setvbuf(stdout, NULL, _IONBF, 0);
    server_remove_all();
    server_register(CLSID_Plain, "comserver.dll", "Both");
    server_register(CLSID_Aggregate, "comserver.dll", "Both");
    server_register(CLSID_Free, "comserver.dll", "Both");
    server_register(CLSID_Unmade, "comserver.dll", "Both");
    server_register(CLSID_Refused, "comserver.dll", "Both");
    try {
        Apartment sta(COINIT_APARTMENTTHREADED);
        void (*const parts[])() = { own_class, thrown, workers, settings };
        for (size_t i = 0; i < sizeof parts / sizeof *parts; i++) {
            try {
                parts[i]();
            } catch (const ComError &e) {
                printf("stopped at %s: %08lX\n", e.what, (unsigned long)e.hr);
            }
        }
        printf("%ld clock(s) left\n", Clock::living);
    } catch (const ComError &e) {
        printf("stopped at %s: %08lX\n", e.what, (unsigned long)e.hr);
    }
    server_remove_all();
    return 0;
}
