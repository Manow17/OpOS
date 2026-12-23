// PropVariantCopy, PropVariantClear and FreePropVariantArray for every type:
// what is copied, shared, freed, and left after an error.
// libs: ole32
//
// BSTRs are made by hand (4 unused bytes, the length, the text), and arrays
// are null only: OpOS has no oleaut32 yet.
#define COBJMACROS
#include <windows.h>
#include <objbase.h>
#include <propidl.h>
#include <stdio.h>
#include <string.h>

// A PROPVARIANT as its type and two words.
typedef struct {
    WORD vt, reserved[3];
    ULONG_PTR a, b;
} Raw;

static PROPVARIANT from, to;
static HRESULT copied;

static int live(void *p)
{
    return p ? HeapValidate(GetProcessHeap(), 0, p) : -1;
}

static int size(void *p)
{
    return p ? (int)HeapSize(GetProcessHeap(), 0, p) : -1;
}

static void *dup(const void *p, size_t n)
{
    void *q = CoTaskMemAlloc(n);
    memcpy(q, p, n);
    return q;
}

static void fresh(unsigned vt, ULONG_PTR a, ULONG_PTR b)
{
    Raw *r = (Raw *)&from;
    memset(&from, 0, sizeof from);
    memset(&to, 0xEE, sizeof to);
    r->vt = (WORD)vt;
    r->a = a;
    r->b = b;
}

static void copy(const char *what)
{
    printf("%s:", what);
    copied = PropVariantCopy(&to, &from);
    printf(" copy %08lX", (unsigned long)copied);
}

// Clears both, says whether the block each had is still there, and whether
// all of the struct is 0 afterwards.
static void clear(void *mine, void *its)
{
    static const char zero[sizeof(PROPVARIANT)];
    HRESULT h = PropVariantClear(&from);
    printf(" clear %08lX zero %d", (unsigned long)h, !memcmp(&from, zero, sizeof zero));
    if (mine)
        printf(" live %d", live(mine));
    if (copied == S_OK) {
        h = PropVariantClear(&to);
        printf(", the copy %08lX zero %d", (unsigned long)h, !memcmp(&to, zero, sizeof zero));
        if (its)
            printf(" live %d", live(its));
    }
    printf("\n");
}

// -------------------------------------------------- objects of the program's

static ULONG refs = 100;

static HRESULT STDMETHODCALLTYPE query(IUnknown *u, REFIID iid, void **out)
{
    printf(" [query]");
    *out = NULL;
    return E_NOINTERFACE;
}
static ULONG STDMETHODCALLTYPE add(IUnknown *u)
{
    printf(" [add %lu]", (unsigned long)++refs);
    return refs;
}
static ULONG STDMETHODCALLTYPE release(IUnknown *u)
{
    printf(" [release %lu]", (unsigned long)--refs);
    return refs;
}
static IUnknownVtbl unknown_table = {query, add, release};
static IUnknown object = {&unknown_table};

// An IRecordInfo, with only what is called.
static int bad_record;
static HRESULT STDMETHODCALLTYPE record_clear(void *me, void *r)
{
    printf(" [clear \"%s\"]", (char *)r);
    return S_OK;
}
static HRESULT STDMETHODCALLTYPE record_copy(void *me, void *old, void *made)
{
    printf(" [copy \"%s\"]", (char *)old);
    if (bad_record)
        return E_ACCESSDENIED;
    memcpy(made, old, 8);
    return S_OK;
}
static HRESULT STDMETHODCALLTYPE record_size(void *me, ULONG *n)
{
    printf(" [size]");
    *n = 8;
    return S_OK;
}
static void *record_table[19];
static void *record_info = record_table;

// --------------------------------------------------------------- sections

static void one(unsigned vt, int fill)
{
    static const char zero[sizeof(PROPVARIANT)];
    const BYTE *b = (const BYTE *)&to;
    HRESULT h, k;
    fresh(vt, 0, 0);
    if (fill)
        memset((BYTE *)&from + 2, 0x11, sizeof from - 2);
    h = PropVariantCopy(&to, &from);
    printf("%04X: copy %08lX ", vt, (unsigned long)h);
    if (h)
        printf("untouched %d", b[0] == 0xEE && !memcmp(b, b + 1, sizeof to - 1));
    else
        printf("same %d", !memcmp(&to, &from, sizeof to));
    k = PropVariantClear(&from);
    printf(" clear %08lX zero %d\n", (unsigned long)k, !memcmp(&from, zero, sizeof zero));
}

static void types(void)
{
    static const WORD plain[] = {0, 1, 2, 3, 4, 5, 6, 7, 10, 11, 14, 16, 17, 18, 19, 20, 21, 22, 23, 64, 12, 15, 24, 37, 63, 0x4003, 0x400C, 0x4001, 0x6003, 0x5003, 0x3003};
    unsigned m, t;
    printf("-- every type, empty\n");
    for (m = 0; m < 8; m++) {
        for (t = 0; t < 76; t++)
            one(m << 12 | t, 0);
        one(m << 12 | 0x100, 0);
        one(m << 12 | 0xFFF, 0);
    }
    one(0x8000, 0);
    one(0x8003, 0);
    one(0x9003, 0);
    one(0xFFFF, 0);
    printf("-- numbers and references\n");
    for (t = 0; t < sizeof plain / sizeof *plain; t++)
        one(plain[t], 1);
}

static void pointers(void)
{
    static const WORD blobs[] = {VT_BLOB, VT_BLOB_OBJECT, VT_BSTR_BLOB};
    static const WORD objects[] = {VT_UNKNOWN, VT_DISPATCH, VT_STREAM, VT_STORAGE, VT_STREAMED_OBJECT, VT_STORED_OBJECT};
    static const ULONG clips[][2] = {{14, 1}, {5, 1}, {4, 1}, {3, 1}, {0, 1}, {14, 0}, {5, 0}, {4, 0}, {0, 0}};
    HRESULT h;
    void *p, *q;
    unsigned i;
    printf("-- strings, blobs, objects\n");
    h = PropVariantClear(NULL);
    printf("clear nothing: %08lX\n", (unsigned long)h);
    h = PropVariantCopy(NULL, &from);
    printf("copy to nowhere: %08lX\n", (unsigned long)h);
    h = PropVariantCopy(&to, NULL);
    printf("copy nothing: %08lX\n", (unsigned long)h);
    p = dup("hello", 6);
    fresh(VT_LPSTR, (ULONG_PTR)p, 0);
    copy("LPSTR");
    q = to.pszVal;
    printf(" \"%s\" size %d another %d", to.pszVal, size(q), p != q);
    clear(p, q);
    p = dup(L"hello", 12);
    fresh(VT_LPWSTR, (ULONG_PTR)p, 0);
    copy("LPWSTR");
    q = to.pwszVal;
    printf(" the same text %d size %d another %d", !memcmp(p, q, 12), size(q), p != q);
    clear(p, q);
    for (i = 0; i < 3; i++) {
        p = dup("12345", 5);
        fresh(blobs[i], 5, (ULONG_PTR)p);
        copy("blob");
        q = to.blob.pBlobData;
        printf(" %lu \"%.5s\" size %d another %d", (unsigned long)to.blob.cbSize, (char *)q, size(q), p != q);
        clear(p, q);
        p = dup("12345", 5);
        fresh(blobs[i], 0, (ULONG_PTR)p);
        copy("blob of 0 bytes");
        q = to.blob.pBlobData;
        printf(" %lu size %d", (unsigned long)to.blob.cbSize, size(q));
        clear(p, q);
        fresh(blobs[i], 5, 0);
        copy("blob without data");
        if (!copied)
            printf(" %lu null %d", (unsigned long)to.blob.cbSize, to.blob.pBlobData == NULL);
        clear(NULL, NULL);
    }
    p = dup("0123456789abcdef", 16);
    fresh(VT_CLSID, (ULONG_PTR)p, 0);
    copy("CLSID");
    q = to.puuid;
    printf(" the same %d size %d another %d", !memcmp(p, q, 16), size(q), p != q);
    clear(p, q);
    for (i = 0; i < sizeof clips / sizeof *clips; i++) {
        CLIPDATA c;
        void *data = clips[i][1] ? dup("0123456789", 10) : NULL;
        c.cbSize = clips[i][0];
        c.ulClipFmt = -1;
        c.pClipData = data;
        p = dup(&c, sizeof c);
        fresh(VT_CF, (ULONG_PTR)p, 0);
        printf("%lu bytes, data %d ", (unsigned long)c.cbSize, data != NULL);
        copy("CF");
        q = NULL;
        if (!copied) {
            q = to.pclipdata;
            printf(" %lu format %ld data %d", (unsigned long)to.pclipdata->cbSize, (long)to.pclipdata->ulClipFmt, size(to.pclipdata->pClipData));
        }
        clear(p, q);
        printf("  its data live %d\n", live(data));
    }
    for (i = 0; i < 6; i++) {
        fresh(objects[i], (ULONG_PTR)&object, 0);
        copy("object");
        printf(" the same %d", to.punkVal == &object);
        clear(NULL, NULL);
    }
    {
        VERSIONEDSTREAM v;
        memcpy(&v.guidVersion, "0123456789abcdef", 16);
        for (i = 0; i < 2; i++) {
            v.pStream = i ? NULL : (IStream *)&object;
            p = dup(&v, sizeof v);
            fresh(VT_VERSIONED_STREAM, (ULONG_PTR)p, 0);
            copy("VERSIONED_STREAM");
            q = to.pVersionedStream;
            printf(" the same %d another %d", !memcmp(p, q, sizeof v), p != q);
            clear(p, q);
        }
    }
    for (i = 0; i < 5; i++) {
        p = i & 1 ? dup("record!", 8) : NULL;
        bad_record = i == 4;
        if (bad_record)
            p = dup("record!", 8);
        fresh(VT_RECORD, (ULONG_PTR)p, i & 2 || bad_record ? (ULONG_PTR)&record_info : 0);
        copy("RECORD");
        q = NULL;
        if (!copied) {
            q = (void *)((Raw *)&to)->a;
            printf(" another %d \"%s\" the same info %d", p != q, q ? (char *)q : "", ((Raw *)&to)->b == ((Raw *)&from)->b);
        }
        clear(p, q);
    }
    p = dup("abc", 4);
    fresh(VT_BYREF | VT_UI1, (ULONG_PTR)p, 0);
    copy("a reference");
    printf(" the same %d", to.pcVal == (char *)p);
    clear(p, NULL);
    CoTaskMemFree(p);
    p = dup("self", 5);
    fresh(VT_LPSTR, (ULONG_PTR)p, 0);
    h = PropVariantCopy(&from, &from);
    printf("to itself: %08lX \"%s\" another %d, the old one live %d\n", (unsigned long)h, from.pszVal, from.pszVal != p, live(p));
    PropVariantClear(&from);
    CoTaskMemFree(p);
    printf("-- what clear does with other types' pointers\n");
    {
        static const WORD odd[] = {VT_ILLEGAL, VT_VARIANT, 0x99, VT_BYREF | VT_LPSTR, VT_BYREF | VT_CLSID, VT_ARRAY | VT_CLSID, VT_BYREF | VT_ARRAY | VT_CLSID, VT_VECTOR | VT_ARRAY | VT_CLSID};
        for (i = 0; i < sizeof odd / sizeof *odd; i++) {
            p = dup("0123456789abcdef", 16);
            fresh(odd[i], (ULONG_PTR)p, 0);
            h = PropVariantClear(&from);
            printf("%04X: %08lX live %d\n", odd[i], (unsigned long)h, live(p));
            if (live(p))
                CoTaskMemFree(p);
        }
    }
}

static BSTR by_hand(const wchar_t *t, ULONG bytes)
{
    char *p = CoTaskMemAlloc(8 + bytes + 4);
    memset(p, 0, 8 + bytes + 4);
    memcpy(p + 4, &bytes, 4);
    memcpy(p + 8, t, bytes);
    return (BSTR)(p + 8);
}

static void bstr(BSTR s)
{
    ULONG n;
    unsigned i;
    if (!s) {
        printf(" null");
        return;
    }
    memcpy(&n, (char *)s - 4, 4);
    printf(" %lu:", (unsigned long)n);
    for (i = 0; i <= n / 2; i++)
        printf(" %x", s[i]);
}

static void vectors(void)
{
    static const WORD plain[] = {VT_I1, VT_UI1, VT_I2, VT_UI2, VT_BOOL, VT_I4, VT_UI4, VT_R4, VT_ERROR, VT_I8, VT_UI8, VT_R8, VT_CY, VT_DATE, VT_FILETIME, VT_CLSID};
    static const WORD all[] = {VT_I4, VT_LPSTR, VT_LPWSTR, VT_BSTR, VT_CF, VT_VARIANT, VT_CLSID, VT_BSTR_BLOB};
    static const char bytes[] = "0123456789abcdef0123456789ABCDEF0123456789abcdef";
    void *p, *q;
    unsigned i;
    HRESULT h;
    printf("-- vectors\n");
    for (i = 0; i < sizeof plain / sizeof *plain; i++) {
        p = dup(bytes, 48);
        fresh(VT_VECTOR | plain[i], 3, (ULONG_PTR)p);
        printf("%u ", plain[i]);
        copy("three");
        q = to.cal.pElems;
        printf(" %lu size %d the same %d another %d", (unsigned long)to.cal.cElems, size(q), !memcmp(p, q, size(q)), p != q);
        clear(p, q);
    }
    for (i = 0; i < sizeof all / sizeof *all; i++) {
        p = dup("0123", 4);
        fresh(VT_VECTOR | all[i], 0, (ULONG_PTR)p);
        printf("%u ", all[i]);
        copy("none");
        printf(" %lu null %d", (unsigned long)to.cal.cElems, to.cal.pElems == NULL);
        clear(p, NULL);
        fresh(VT_VECTOR | all[i], 2, 0);
        copy("  no pointer");
        printf(" %lu null %d", (unsigned long)to.cal.cElems, to.cal.pElems == NULL);
        clear(NULL, NULL);
    }
    {
        char *s[3], *t;
        s[0] = dup("one", 4);
        s[1] = NULL;
        s[2] = dup("three", 6);
        p = dup(s, sizeof s);
        fresh(VT_VECTOR | VT_LPSTR, 3, (ULONG_PTR)p);
        copy("LPSTRs");
        q = to.calpstr.pElems;
        t = to.calpstr.pElems[2];
        printf(" \"%s\" null %d \"%s\"", to.calpstr.pElems[0], to.calpstr.pElems[1] == NULL, t);
        clear(p, q);
        printf("  the strings live %d %d %d\n", live(s[0]), live(s[2]), live(t));
    }
    {
        wchar_t *s[2], *t;
        s[0] = NULL;
        s[1] = dup(L"three", 12);
        p = dup(s, sizeof s);
        fresh(VT_VECTOR | VT_LPWSTR, 2, (ULONG_PTR)p);
        copy("LPWSTRs");
        q = to.calpwstr.pElems;
        t = to.calpwstr.pElems[1];
        printf(" null %d the same %d", to.calpwstr.pElems[0] == NULL, !memcmp(t, s[1], 12));
        clear(p, q);
        printf("  the strings live %d %d\n", live(s[1]), live(t));
    }
    {
        BSTR s[2];
        fresh(VT_BSTR, (ULONG_PTR)by_hand(L"hello", 10), 0);
        copy("BSTR");
        bstr(to.bstrVal);
        clear(NULL, NULL);
        fresh(VT_BSTR, (ULONG_PTR)by_hand(L"a\0b", 6), 0);
        copy("BSTR with a NUL");
        bstr(to.bstrVal);
        clear(NULL, NULL);
        fresh(VT_BSTR, (ULONG_PTR)by_hand(L"abc", 5), 0);
        copy("BSTR of 5 bytes");
        bstr(to.bstrVal);
        clear(NULL, NULL);
        fresh(VT_BSTR, (ULONG_PTR)by_hand(L"", 0), 0);
        copy("BSTR of 0");
        bstr(to.bstrVal);
        clear(NULL, NULL);
        s[0] = by_hand(L"one", 6);
        s[1] = NULL;
        p = dup(s, sizeof s);
        fresh(VT_VECTOR | VT_BSTR, 2, (ULONG_PTR)p);
        copy("BSTRs");
        bstr(to.cabstr.pElems[0]);
        bstr(to.cabstr.pElems[1]);
        q = to.cabstr.pElems;
        clear(p, q);
    }
    {
        CLIPDATA c[2];
        for (i = 0; i < 2; i++) {
            memset(c, 0, sizeof c);
            c[0].cbSize = 9;
            c[0].ulClipFmt = 5;
            c[0].pClipData = dup("12345", 5);
            c[1].cbSize = i ? 9 : 4;
            p = dup(c, sizeof c);
            fresh(VT_VECTOR | VT_CF, 2, (ULONG_PTR)p);
            copy(i ? "CFs, one without data" : "CFs");
            q = NULL;
            if (!copied) {
                q = to.caclipdata.pElems;
                printf(" %lu %ld size %d, %lu size %d", (unsigned long)to.caclipdata.pElems[0].cbSize, (long)to.caclipdata.pElems[0].ulClipFmt,
                       size(to.caclipdata.pElems[0].pClipData), (unsigned long)to.caclipdata.pElems[1].cbSize, size(to.caclipdata.pElems[1].pClipData));
            }
            clear(p, q);
            printf("  the data live %d\n", live(c[0].pClipData));
        }
    }
    {
        BSTRBLOB c[3];
        memset(c, 0, sizeof c);
        c[0].cbSize = 5;
        c[0].pData = dup("12345", 5);
        c[1].cbSize = 0;
        c[1].pData = dup("1", 1);
        c[2].cbSize = 5;
        p = dup(c, sizeof c);
        fresh(VT_VECTOR | VT_BSTR_BLOB, 3, (ULONG_PTR)p);
        copy("BSTR_BLOBs");
        q = to.cabstrblob.pElems;
        for (i = 0; i < 3; i++)
            printf(" %lu size %d", (unsigned long)to.cabstrblob.pElems[i].cbSize, size(to.cabstrblob.pElems[i].pData));
        clear(p, q);
        printf("  the data live %d %d\n", live(c[0].pData), live(c[1].pData));
    }
    for (i = 0; i < 4; i++) {
        static const char *const what[] = {"PROPVARIANTs", "one of an unknown type", "one a VARIANT", "one a vector"};
        PROPVARIANT v[4], in[2];
        void *deep = NULL;
        memset(v, 0, sizeof v);
        memset(in, 0, sizeof in);
        v[0].vt = VT_LPSTR;
        v[0].pszVal = dup("in", 3);
        v[1].vt = VT_UNKNOWN;
        v[1].punkVal = &object;
        v[2].vt = VT_I4;
        v[2].lVal = 7;
        v[2].wReserved1 = 9;
        v[3] = v[1];
        if (i == 1)
            v[2].vt = 0x99;
        if (i == 2)
            v[2].vt = VT_VARIANT;
        if (i == 3) {
            in[0] = v[1];
            in[1].vt = VT_LPSTR;
            in[1].pszVal = deep = dup("deep", 5);
            v[2].vt = VT_VECTOR | VT_VARIANT;
            v[2].capropvar.cElems = 2;
            v[2].capropvar.pElems = dup(in, sizeof in);
        }
        p = dup(v, sizeof v);
        fresh(VT_VECTOR | VT_VARIANT, 4, (ULONG_PTR)p);
        copy(what[i]);
        q = NULL;
        if (!copied) {
            q = to.capropvar.pElems;
            printf(" \"%s\" %u %u", to.capropvar.pElems[0].pszVal, to.capropvar.pElems[2].vt, to.capropvar.pElems[2].wReserved1);
            if (i == 3)
                printf(" \"%s\"", to.capropvar.pElems[2].capropvar.pElems[1].pszVal);
        }
        clear(p, q);
        printf("  the string live %d, the deep one %d\n", live(v[0].pszVal), live(deep));
    }
    printf("-- arrays of them\n");
    {
        PROPVARIANT v[4];
        memset(v, 0, sizeof v);
        v[0].vt = v[2].vt = VT_UNKNOWN;
        v[0].punkVal = v[2].punkVal = &object;
        v[1].vt = 0x99;
        v[3].vt = VT_I4;
        v[3].lVal = 5;
        h = FreePropVariantArray(4, v);
        printf(" four, one unknown: %08lX, types %u %u %u %u\n", (unsigned long)h, v[0].vt, v[1].vt, v[2].vt, v[3].vt);
        v[0].vt = v[1].vt = VT_I4;
        h = FreePropVariantArray(1, v);
        printf("one: %08lX, types %u %u\n", (unsigned long)h, v[0].vt, v[1].vt);
        h = FreePropVariantArray(0, v);
        printf("none: %08lX, types %u %u\n", (unsigned long)h, v[0].vt, v[1].vt);
        h = FreePropVariantArray(0, NULL);
        printf("none, null: %08lX\n", (unsigned long)h);
        h = FreePropVariantArray(2, NULL);
        printf("two, null: %08lX\n", (unsigned long)h);
    }
    printf("references at the end: %lu\n", (unsigned long)refs);
}

int main(void)
{
    record_table[1] = (void *)add;
    record_table[2] = (void *)release;
    record_table[4] = (void *)record_clear;
    record_table[5] = (void *)record_copy;
    record_table[8] = (void *)record_size;
    types();
    pointers();
    vectors();
    return 0;
}
