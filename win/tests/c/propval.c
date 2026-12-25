/* propsys: keys as text, values as numbers, texts and other values, their
   order, and the store in memory. */
// libs: propsys ole32 oleaut32
#define COBJMACROS
#define INITGUID
#include <windows.h>
#include <stdio.h>
#include <string.h>
#include <propsys.h>
#include <propvarutil.h>

static const GUID ID = {0x12345678, 0x9abc, 0xdef0, {1, 2, 3, 4, 5, 6, 7, 8}};

static PROPVARIANT value(int vt, ULONGLONG bits)
{
    PROPVARIANT v;
    memset(&v, 0, sizeof v);
    v.vt = (VARTYPE)vt;
    v.uhVal.QuadPart = bits;
    return v;
}

static PROPVARIANT real(double d)
{
    PROPVARIANT v = value(VT_R8, 0);
    v.dblVal = d;
    return v;
}

static PROPVARIANT string(const WCHAR *s)
{
    return value(VT_LPWSTR, (ULONG_PTR)s);
}

static void keys(void)
{
    static const WCHAR *const after[] = {L" 42", L"42", L", 42", L" , 42", L"   42", L" 42x", L" 0x2A", L" 4294967296",
                                        L" 4294967295", L"/42", L",,42", L" +42", L" -1", L" ", L""};
    WCHAR text[80];
    PROPERTYKEY k = {{0}, 0};
    HRESULT h, i, j;
    int n;
    k.fmtid = ID;
    k.pid = 42;
    h = PSStringFromPropertyKey(&k, text, 80);
    printf("key: %08lx %ls\n", h, text);
    h = PSStringFromPropertyKey(&k, text, 41);
    i = PSStringFromPropertyKey(&k, text, 42);
    j = PSStringFromPropertyKey(&k, NULL, 80);
    printf("room for 41: %08lx, 42: %08lx, null %08lx\n", h, i, j);
    for (n = 0; n < 15; n++) {
        wcscpy(text, L"{12345678-9abc-def0-0102-030405060708}");
        wcscat(text, after[n]);
        memset(&k, 0, sizeof k);
        h = PSPropertyKeyFromString(text, &k);
        printf("\"%ls\": %08lx %lu, the GUID %d\n", after[n], h, k.pid, !memcmp(&k.fmtid, &ID, sizeof ID));
    }
    h = PSPropertyKeyFromString(L"x", &k);
    i = PSPropertyKeyFromString(L"", &k);
    j = PSPropertyKeyFromString(NULL, &k);
    printf("no key: %08lx %08lx %08lx\n", h, i, j);
}

static void names(void)
{
    PROPERTYKEY k;
    void *p = (void *)1;
    HRESULT h = PSGetPropertyKeyFromName(L"No.Such.Name", &k), i;
    printf("a name without COM: %08lx\n", h);
    CoInitialize(NULL);
    h = PSGetPropertyKeyFromName(L"No.Such.Name", &k);
    i = PSGetPropertyDescriptionByName(L"No.Such.Name", &IID_IUnknown, &p);
    printf("with COM: %08lx %08lx, null %d\n", h, i, p == NULL);
    CoUninitialize();
}

static void all(const char *name, PROPVARIANT v)
{
    BOOL b = 9;
    SHORT s = 9;
    ULONG u = 9;
    LONGLONG l = 9;
    WCHAR text[60] = L"zz", few[4] = L"zz";
    GUID g = {7};
    LPWSTR a = NULL;
    BSTR o = NULL;
    HRESULT h = PropVariantToBoolean(&v, &b);
    printf("%s: bool %08lx %d", name, h, b);
    h = PropVariantToInt16(&v, &s);
    printf(", i2 %08lx %d", h, s);
    h = PropVariantToUInt32(&v, &u);
    printf(", u4 %08lx %lu", h, u);
    h = PropVariantToInt64(&v, &l);
    printf(", i8 %08lx %ld:%08lx\n", h, (long)(l >> 32), (unsigned long)l);
    h = PropVariantToString(&v, text, 60);
    printf("    text %08lx \"%ls\"", h, text);
    h = PropVariantToString(&v, few, 4);
    printf(", short %08lx \"%ls\"", h, few);
    h = PropVariantToStringAlloc(&v, &a);
    printf(", new %08lx %d", h, h < 0 ? a == NULL : !wcscmp(a, text));
    CoTaskMemFree(a);
    h = PropVariantToBSTR(&v, &o);
    printf(", BSTR %08lx %d", h, h < 0 ? o == NULL : !wcscmp(o, text));
    SysFreeString(o);
    h = PropVariantToGUID(&v, &g);
    printf(", GUID %08lx %08lx\n", h, g.Data1);
}

static void values(void)
{
    static const WCHAR *const texts[] = {L"42", L"-3", L"hello", L"", L" 7 ", L"0x1F", L"1.5", L"true", L"1e3", L"7x", L"70000", L"99999999999",
                                         L"{12345678-9abc-def0-0102-030405060708}"};
    static LONG numbers[] = {5, 6, 7};
    static LPWSTR strings[] = {(LPWSTR)L"a", (LPWSTR)L"b;c"};
    PROPVARIANT v;
    char name[80];
    int i;
    all("empty", value(VT_EMPTY, 0));
    all("null", value(VT_NULL, 0));
    all("i1", value(VT_I1, 0xFB));
    all("ui1", value(VT_UI1, 200));
    all("i2", value(VT_I2, 0xFFFB));
    all("ui2", value(VT_UI2, 65535));
    all("i4", value(VT_I4, (ULONG)-70000));
    all("ui4", value(VT_UI4, 0xFFFFFFFF));
    all("i8", value(VT_I8, ~(ULONGLONG)0));
    all("ui8", value(VT_UI8, ~(ULONGLONG)0));
    all("true", value(VT_BOOL, 0xFFFF));
    all("false", value(VT_BOOL, 0));
    all("bool 1", value(VT_BOOL, 1));
    all("error", value(VT_ERROR, 5));
    all("currency", value(VT_CY, 12345));
    all("time 0", value(VT_FILETIME, 0));
    all("time", value(VT_FILETIME, 132223104000000000ull));
    v = value(VT_DATE, 0);
    v.date = 36526.5;
    all("date", v);
    all("2.5", real(2.5));
    all("3.5", real(3.5));
    all("-1.5", real(-1.5));
    all("1e30", real(1e30));
    all("0.1", real(0.1));
    for (i = 0; i < 13; i++) {
        sprintf(name, "\"%ls\"", texts[i]);
        all(name, string(texts[i]));
    }
    all("lpstr", value(VT_LPSTR, (ULONG_PTR) "42"));
    all("bstr null", value(VT_BSTR, 0));
    all("clsid", value(VT_CLSID, (ULONG_PTR)&ID));
    all("unknown null", value(VT_UNKNOWN, 0));
    v = value(VT_VECTOR | VT_I4, 0);
    v.cal.pElems = numbers;
    all("vector of none", v);
    v.cal.cElems = 1;
    all("of one", v);
    v.cal.cElems = 3;
    all("of three", v);
    v = value(VT_VECTOR | VT_LPWSTR, 0);
    v.calpwstr.cElems = 2;
    v.calpwstr.pElems = strings;
    all("of strings", v);
}

static void changes(void)
{
    static const int to[] = {VT_I4, VT_UI4, VT_UI8, VT_BOOL, VT_R8, VT_LPWSTR, VT_BSTR, VT_CLSID, VT_EMPTY, VT_NULL, VT_FILETIME, VT_STREAM};
    PROPVARIANT from[4], v;
    HRESULT h;
    int i, j;
    from[0] = value(VT_I2, 42);
    from[1] = string(L"17");
    from[2] = value(VT_EMPTY, 0);
    from[3] = string(L"abc");
    for (i = 0; i < 4; i++)
        for (j = 0; j < 12; j++) {
            memset(&v, 0x11, sizeof v);
            h = PropVariantChangeType(&v, &from[i], (PROPVAR_CHANGE_FLAGS)0, (VARTYPE)to[j]);
            printf("%d to %d: %08lx, type %d", i, to[j], h, v.vt);
            if (!h && (to[j] == VT_LPWSTR || to[j] == VT_BSTR))
                printf(" \"%ls\"", v.pwszVal);
            else if (!h && to[j] == VT_R8)
                printf(" %g", v.dblVal);
            else if (!h && to[j] == VT_BOOL)
                printf(" %d", v.boolVal);
            else if (!h && (to[j] == VT_I4 || to[j] == VT_UI4 || to[j] == VT_UI8))
                printf(" %lu", v.ulVal);
            printf("\n");
            PropVariantClear(&v);
        }
}

static void made(void)
{
    static const WCHAR *two[] = {L"a", L"b"};
    FILETIME t = {1, 2};
    PROPVARIANT v, copy;
    VARIANT x;
    HRESULT h = InitPropVariantFromCLSID(&ID, &v);
    printf("clsid: %08lx %d, a copy %d\n", h, v.vt, v.puuid != &ID && !memcmp(v.puuid, &ID, sizeof ID));
    PropVariantClear(&v);
    h = InitPropVariantFromFileTime(&t, &v);
    printf("time: %08lx %d %lu %lu\n", h, v.vt, v.filetime.dwLowDateTime, v.filetime.dwHighDateTime);
    h = InitPropVariantFromStringVector(two, 2, &v);
    printf("strings: %08lx %x %lu \"%ls\", a copy %d\n", h, v.vt, v.calpwstr.cElems, v.calpwstr.pElems[1], v.calpwstr.pElems[1] != two[1]);
    PropVariantClear(&v);
    h = InitPropVariantFromStringVector(two, 0, &v);
    printf("no strings: %08lx %x %lu, null %d\n", h, v.vt, v.calpwstr.cElems, v.calpwstr.pElems == NULL);
    PropVariantClear(&v);
    h = InitVariantFromBuffer("abc", 3, &x);
    printf("buffer: %08lx %x, %lu bytes\n", h, x.vt, x.parray->rgsabound[0].cElements);
    VariantClear(&x);
    x.vt = VT_BSTR;
    x.bstrVal = SysAllocString(L"hey");
    h = VariantToPropVariant(&x, &copy);
    printf("variant: %08lx %d \"%ls\", a copy %d\n", h, copy.vt, copy.bstrVal, copy.bstrVal != x.bstrVal);
    PropVariantClear(&copy);
    VariantClear(&x);
}

static void order(void)
{
    typedef int(WINAPI * Compare)(const VARIANT *, const VARIANT *);
    Compare compare = (Compare)(void *)GetProcAddress(GetModuleHandleA("propsys.dll"), "VariantCompare");
    VARIANT v[11];
    int i, j;
    for (i = 0; i < 11; i++)
        VariantInit(&v[i]);
    v[1].vt = VT_NULL;
    v[2].vt = VT_I4;
    v[2].lVal = 5;
    v[3].vt = VT_I4;
    v[3].lVal = 6;
    v[4].vt = VT_UI1;
    v[4].bVal = 5;
    v[5].vt = VT_R8;
    v[5].dblVal = 5.5;
    v[6].vt = VT_DATE;
    v[6].date = 5;
    v[7].vt = VT_BSTR;
    v[8].vt = VT_BSTR;
    v[8].bstrVal = SysAllocString(L"5");
    v[9].vt = VT_BSTR;
    v[9].bstrVal = SysAllocString(L"abc");
    v[10].vt = VT_BSTR;
    v[10].bstrVal = SysAllocString(L"ABC");
    for (i = 0; i < 11; i++) {
        printf("order %2d:", i);
        for (j = 0; j < 11; j++)
            printf(" %2d", compare(&v[i], &v[j]));
        printf("\n");
    }
    for (i = 0; i < 11; i++)
        VariantClear(&v[i]);
}

static void store(void)
{
    static const GUID other = {9, 9, 9, {9}};
    IPropertyStore *s = NULL;
    PROPERTYKEY a = {{1}, 2}, b = {{1}, 3}, k;
    PROPVARIANT v, seen;
    DWORD n = 77;
    void *p = (void *)1;
    HRESULT h = PSCreateMemoryPropertyStore(&other, &p), i, j;
    printf("another interface: %08lx, null %d\n", h, p == NULL);
    h = PSCreateMemoryPropertyStore(&IID_IPropertyStore, (void **)&s);
    i = IPropertyStore_GetCount(s, &n);
    printf("store: %08lx %08lx, %lu in it\n", h, i, n);
    memset(&seen, 0x11, sizeof seen);
    h = IPropertyStore_GetValue(s, &a, &seen);
    printf("not there: %08lx, type %d\n", h, seen.vt);
    v = string(L"hey");
    h = IPropertyStore_SetValue(s, &a, &v);
    i = IPropertyStore_GetValue(s, &a, &seen);
    printf("there: %08lx %08lx \"%ls\", a copy %d\n", h, i, seen.pwszVal, seen.pwszVal != v.pwszVal);
    PropVariantClear(&seen);
    v = value(VT_UI4, 7);
    h = IPropertyStore_SetValue(s, &b, &v);
    v = value(VT_EMPTY, 0);
    i = IPropertyStore_SetValue(s, &a, &v);
    j = IPropertyStore_GetCount(s, &n);
    printf("one more and one empty: %08lx %08lx %08lx, %lu\n", h, i, j, n);
    h = IPropertyStore_GetAt(s, 0, &k);
    i = IPropertyStore_GetAt(s, 2, &a);
    printf("the first: %08lx, number %lu; the third: %08lx\n", h, k.pid, i);
    h = IPropertyStore_GetAt(s, 0, NULL);
    i = IPropertyStore_GetCount(s, NULL);
    j = IPropertyStore_GetValue(s, &b, NULL);
    printf("to null: %08lx %08lx %08lx\n", h, i, j);
    h = IPropertyStore_Commit(s);
    printf("commit: %08lx, released %lu\n", h, IPropertyStore_Release(s));
}

int main(void)
{
    PROPERTYKEY k = {{0x12345678}, 9};
    PROPVARIANT v = value(VT_I4, 5);
    LPWSTR shown = NULL;
    HRESULT h, i;
    keys();
    names();
    values();
    changes();
    made();
    order();
    store();
    h = PSCoerceToCanonicalValue(&k, &v);
    i = PSFormatForDisplayAlloc(&k, &v, PDFF_DEFAULT, &shown);
    printf("a property nobody knows, without COM: %08lx %08lx\n", h, i);
    CoInitialize(NULL);
    h = PSCoerceToCanonicalValue(&k, &v);
    i = PSFormatForDisplayAlloc(&k, &v, PDFF_DEFAULT, &shown);
    printf("with COM: %08lx %08lx \"%ls\"\n", h, i, shown);
    CoTaskMemFree(shown);
    CoUninitialize();
    return 0;
}
