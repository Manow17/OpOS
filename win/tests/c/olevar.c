/* VARIANT: clearing, copying, references, and every simple type turned into
 * every other. Left out are DECIMAL and dates from texts, which OpOS does
 * not have.
 */
// libs: oleaut32
#include <windows.h>
#include <oleauto.h>
#include <stdio.h>

static const VARTYPE TYPES[] = {VT_EMPTY, VT_NULL, VT_I1, VT_UI1, VT_I2, VT_UI2, VT_I4, VT_UI4, VT_INT, VT_UINT, VT_I8, VT_UI8, VT_R4, VT_R8, VT_CY,
                                VT_BOOL, VT_BSTR, VT_ERROR, VT_DATE, VT_UNKNOWN, 15, 24};

static void show(const VARIANT *v)
{
    switch (v->vt) {
    case VT_EMPTY: printf("empty"); break;
    case VT_NULL: printf("null"); break;
    case VT_I1: printf("%d", (signed char)v->cVal); break;
    case VT_UI1: printf("%u", v->bVal); break;
    case VT_I2: printf("%d", v->iVal); break;
    case VT_UI2: printf("%u", v->uiVal); break;
    case VT_I4:
    case VT_INT: printf("%ld", v->lVal); break;
    case VT_UI4:
    case VT_UINT: printf("%lu", v->ulVal); break;
    case VT_I8: printf("%ld:%lu", (long)(v->llVal >> 32), (unsigned long)v->llVal); break;
    case VT_UI8: printf("%lu:%lu", (unsigned long)(v->ullVal >> 32), (unsigned long)v->ullVal); break;
    case VT_R4: printf("%.6g", v->fltVal); break;
    case VT_R8: printf("%.14g", v->dblVal); break;
    case VT_DATE: printf("day %.10g", v->date); break;
    case VT_CY: printf("%ld:%lu", v->cyVal.Hi, v->cyVal.Lo); break;
    case VT_BOOL: printf("bool %d", v->boolVal); break;
    case VT_BSTR: printf("[%ls]", v->bstrVal); break;
    case VT_ERROR: printf("error %lx", v->scode); break;
    default: printf("type %x", v->vt);
    }
}

static void all(const VARIANT *v)
{
    int i;
    show(v);
    printf(" (%u):", v->vt);
    for (i = 0; i < (int)(sizeof TYPES / sizeof *TYPES); i++) {
        VARIANT to;
        HRESULT h;
        if (v->vt == VT_BSTR && TYPES[i] == VT_DATE) {
            continue;
        }
        VariantInit(&to);
        h = VariantChangeTypeEx(&to, (VARIANT *)v, 0x409, 0, TYPES[i]);
        printf(" %u=", TYPES[i]);
        if (h) {
            printf("!%lx", h & 0xFFFF);
        } else {
            show(&to);
        }
        VariantClear(&to);
    }
    printf("\n");
}

#define VALUE(type, field, value) do { VARIANT v; VariantInit(&v); v.vt = type; v.field = value; all(&v); } while (0)

static void conversions(void)
{
    static const wchar_t *const TEXTS[] = {
        L"", L"12", L" 12 ", L"-12", L"+5", L"12.5", L"13.5", L"1e3", L"0x10", L"&H10", L"&HFFFF", L"&HFFFFFFFF", L"&O17", L"1,234", L"True",
        L"false", L"#TRUE#", L"yes", L"$5", L"(5)", L"5-", L"abc", L"1 2", L"300", L"99999999999", L".5", L"5.", L"1.5e-3", L"\t7", L"1d2", L"5%",
        L"1,,2", L"1.2,5", L"-$5", L"$-5", L"($5)", L"5$", L"(5", L"(-5)", L"1e", L"1e400", L"1e-400", L"9007199254740993", L"18446744073709551615",
        L"1.00005", L"1.00015", L"922337203685477.5807", L"922337203685477.5808"};
    static const double NUMBERS[] = {0.5, 1.5, 2.5, -0.5, 127.5, 255.4, 1e300, 123456789.125, 1e15, 1e-5, 0.1, 1.0 / 3};
    int i;
    VARIANT v;

    VariantInit(&v);
    all(&v);
    v.vt = VT_NULL;
    all(&v);
    VALUE(VT_I1, cVal, -128);
    VALUE(VT_UI1, bVal, 200);
    VALUE(VT_I2, iVal, -1);
    VALUE(VT_UI2, uiVal, 65535);
    VALUE(VT_I4, lVal, -70000);
    VALUE(VT_UI4, ulVal, 4294967295u);
    VALUE(VT_INT, intVal, -5);
    VALUE(VT_UINT, uintVal, 5);
    VALUE(VT_I8, llVal, (LONGLONG)1 << 63);
    VALUE(VT_UI8, ullVal, ~(ULONGLONG)0);
    VALUE(VT_R4, fltVal, 0.1f);
    VALUE(VT_R4, fltVal, 1e10f);
    VALUE(VT_CY, cyVal.int64, 12345);
    VALUE(VT_CY, cyVal.int64, 25000);
    VALUE(VT_BOOL, boolVal, -1);
    VALUE(VT_BOOL, boolVal, 0);
    VALUE(VT_BOOL, boolVal, 2);
    VALUE(VT_ERROR, scode, E_FAIL);
    for (i = 0; i < (int)(sizeof NUMBERS / sizeof *NUMBERS); i++) {
        VALUE(VT_R8, dblVal, NUMBERS[i]);
    }
    for (i = 0; i < (int)(sizeof TEXTS / sizeof *TEXTS); i++) {
        v.vt = VT_BSTR;
        v.bstrVal = SysAllocString(TEXTS[i]);
        all(&v);
        VariantClear(&v);
    }
}

static void references(void)
{
    LONG number = 7;
    SHORT low = -3;
    VARIANT v, w, inner, outer;
    HRESULT h;

    v.vt = VT_I4 | VT_BYREF;
    v.plVal = &number;
    VariantInit(&w);
    h = VariantCopyInd(&w, &v);
    printf("behind a reference: %lx type %x %ld\n", h, w.vt, w.lVal);
    v.vt = VT_I2 | VT_BYREF;
    v.piVal = &low;
    h = VariantCopyInd(&v, &v);
    printf("onto itself: %lx type %x %d\n", h, v.vt, v.iVal);
    inner.vt = VT_BSTR;
    inner.bstrVal = SysAllocString(L"in");
    v.vt = VT_VARIANT | VT_BYREF;
    v.pvarVal = &inner;
    h = VariantCopyInd(&w, &v);
    printf("a variant's text: %lx type %x %ls, a copy %d\n", h, w.vt, w.bstrVal, w.bstrVal != inner.bstrVal);
    VariantClear(&w);
    outer.vt = VT_VARIANT | VT_BYREF;
    outer.pvarVal = &v;
    h = VariantCopyInd(&w, &outer);
    printf("two steps: %lx type %x\n", h, w.vt);
    h = VariantChangeType(&w, &v, 0, VT_I4);
    printf("not a number: %lx type %x\n", h, w.vt);
    VariantClear(&inner);
}

int main(void)
{
    static const VARTYPE ODD[] = {0, 1, 3, 8, 12, 14, 15, 23, 24, 31, 37, 64, 0x1003, 0x2003, 0x4003, 0x8003, 0x6003, 0x4000, 0x2000};
    VARIANT v, w;
    HRESULT h;
    int i;

    for (i = 0; i < (int)(sizeof ODD / sizeof *ODD); i++) {
        HRESULT copied;
        memset(&v, 0, sizeof v);
        VariantInit(&w);
        v.vt = ODD[i];
        copied = VariantCopy(&w, &v);
        h = VariantClear(&v);
        printf("type %x: copy %lx, clear %lx, then %x\n", ODD[i], copied, h, v.vt);
    }
    memset(&v, 0x55, sizeof v);
    VariantInit(&v);
    printf("new: %u %lx\n", v.vt, v.lVal);
    references();
    v.vt = VT_BOOL;
    v.boolVal = -1;
    for (i = 0; i <= 16; i = i ? i * 2 : 1) {
        VariantInit(&w);
        h = VariantChangeTypeEx(&w, &v, 0x409, (USHORT)i, VT_BSTR);
        printf("flag %d: %lx %ls\n", i, h, w.bstrVal);
        VariantClear(&w);
    }
    v.vt = VT_BSTR;
    v.bstrVal = SysAllocString(L"77");
    h = VariantChangeType(&v, &v, 0, VT_I4);
    printf("in place: %lx type %u %ld\n", h, v.vt, v.lVal);
    v.lVal = 300;
    h = VariantChangeType(&v, &v, 0, VT_UI1);
    printf("not in place: %lx type %u %ld\n", h, v.vt, v.lVal);
    h = VariantChangeType(&w, &v, 0, VT_I4 | VT_BYREF);
    printf("to a reference: %lx\n", h);
    v.vt = VT_BSTR;
    v.bstrVal = SysAllocStringLen(L"a\0b", 3);
    VariantInit(&w);
    h = VariantChangeType(&w, &v, 0, VT_ARRAY | VT_UI1);
    printf("to bytes: %lx type %x, %lu of them\n", h, w.vt, w.parray->rgsabound[0].cElements);
    VariantClear(&v);
    h = VariantChangeType(&v, &w, 0, VT_BSTR);
    printf("and back: %lx, length %u\n", h, SysStringLen(v.bstrVal));
    VariantClear(&v);
    VariantClear(&w);
    conversions();
    return 0;
}
