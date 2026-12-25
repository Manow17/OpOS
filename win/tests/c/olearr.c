/* SAFEARRAY: what each type gets, bounds, elements, locks, other sizes,
 * copies, strings as bytes.
 */
// libs: oleaut32
#include <windows.h>
#include <oleauto.h>
#include <stdio.h>

static void describe(const SAFEARRAY *a)
{
    int i;
    if (!a) {
        printf("none\n");
        return;
    }
    printf("features %x, element %lu, locks %lu, data %d", a->fFeatures, a->cbElements, a->cLocks, a->pvData != NULL);
    for (i = 0; i < a->cDims; i++) {
        printf(" [%lu from %ld]", a->rgsabound[i].cElements, a->rgsabound[i].lLbound);
    }
    printf("\n");
}

static void types(void)
{
    int vt;
    for (vt = 0; vt <= 38; vt++) {
        SAFEARRAY *a = SafeArrayCreateVector((VARTYPE)vt, 0, 2);
        VARTYPE own = 0;
        printf("%d: ", vt);
        describe(a);
        if (a) {
            HRESULT h = SafeArrayGetVartype(a, &own);
            printf("    type %lx %u, ", h, own);
            printf("destroyed %lx\n", SafeArrayDestroy(a));
        }
    }
}

static void table(void)
{
    SAFEARRAYBOUND bounds[2] = {{3, 1}, {2, -1}};
    SAFEARRAY *a = SafeArrayCreate(VT_I4, 2, bounds), *b = NULL;
    LONG at[2], value, first, last;
    HRESULT h;
    void *data;
    unsigned i;

    describe(a);
    for (i = 0; i < 4; i++) {
        first = last = -9;
        h = SafeArrayGetLBound(a, i, &first);
        printf("dimension %u: %lx %ld, ", i, h, first);
        h = SafeArrayGetUBound(a, i, &last);
        printf("%lx %ld\n", h, last);
    }
    for (at[0] = 1; at[0] < 4; at[0]++) {
        for (at[1] = -1; at[1] < 1; at[1]++) {
            value = at[0] * 10 + at[1];
            SafeArrayPutElement(a, at, &value);
        }
    }
    h = SafeArrayAccessData(a, &data);
    printf("in memory %lx, locks %lu:", h, a->cLocks);
    for (i = 0; i < 6; i++) {
        printf(" %ld", ((LONG *)data)[i]);
    }
    h = SafeArrayDestroy(a);
    printf("\nlocked: destroy %lx, ", h);
    h = SafeArrayRedim(a, bounds);
    printf("other size %lx, ", h);
    h = SafeArrayUnaccessData(a);
    printf("unlock %lx, ", h);
    h = SafeArrayUnaccessData(a);
    printf("again %lx\n", h);
    at[0] = 0;
    at[1] = 0;
    h = SafeArrayGetElement(a, at, &value);
    printf("outside: %lx ", h);
    at[0] = 4;
    h = SafeArrayPutElement(a, at, &value);
    printf("%lx, ", h);
    at[0] = 2;
    h = SafeArrayGetElement(a, at, &value);
    printf("inside: %lx %ld, ", h, value);
    h = SafeArrayPtrOfIndex(a, at, &data);
    printf("%lx %ld\n", h, *(LONG *)data);
    h = SafeArrayCopy(a, &b);
    printf("copy %lx: ", h);
    describe(b);
    SafeArrayDestroy(a);
    SafeArrayDestroy(b);
}

static void strings(void)
{
    SAFEARRAY *a = SafeArrayCreateVector(VT_BSTR, 0, 2);
    SAFEARRAYBOUND larger = {4, 5}, none = {0, 5};
    BSTR s = SysAllocString(L"one"), copy = NULL, *all;
    VARIANT v, w;
    LONG at = 0;
    HRESULT h = SafeArrayPutElement(a, &at, s);
    int i;

    printf("put %lx, ", h);
    h = SafeArrayGetElement(a, &at, &copy);
    printf("get %lx %ls, a copy %d, ", h, copy, copy != s);
    SysFreeString(copy);
    at = 1;
    h = SafeArrayGetElement(a, &at, &copy);
    printf("nothing there: %lx %d\n", h, copy == NULL);
    v.vt = VT_ARRAY | VT_BSTR;
    v.parray = a;
    VariantInit(&w);
    h = VariantCopy(&w, &v);
    printf("in a variant: copy %lx, type %x, another %d, ", h, w.vt, w.parray != a);
    h = VariantClear(&w);
    printf("clear %lx, ", h);
    SafeArrayLock(a);
    h = VariantClear(&v);
    printf("clear locked %lx, type %x\n", h, v.vt);
    SafeArrayUnlock(a);
    h = SafeArrayRedim(a, &larger);
    printf("larger %lx: ", h);
    describe(a);
    SafeArrayAccessData(a, (void **)&all);
    for (i = 0; i < 4; i++) {
        printf("[%ls]", all[i] ? all[i] : L"-");
    }
    SafeArrayUnaccessData(a);
    h = SafeArrayRedim(a, &none);
    printf("\nempty %lx: ", h);
    describe(a);
    SafeArrayDestroy(a);
    SysFreeString(s);
}

static void by_hand(void)
{
    SAFEARRAY *a = NULL, *b;
    LONG at = 1, value = 3;
    VARTYPE vt = 99;
    HRESULT h = SafeArrayAllocDescriptor(1, &a);

    printf("descriptor %lx: ", h);
    describe(a);
    a->cbElements = 4;
    a->rgsabound[0].cElements = 3;
    h = SafeArrayAllocData(a);
    printf("data %lx: ", h);
    describe(a);
    h = SafeArrayGetVartype(a, &vt);
    printf("type %lx, ", h);
    h = SafeArrayPutElement(a, &at, &value);
    printf("put %lx, ", h);
    h = SafeArrayDestroyData(a);
    printf("without data %lx %d, ", h, a->pvData == NULL);
    h = SafeArrayDestroyDescriptor(a);
    printf("gone %lx\n", h);
    h = SafeArrayAllocDescriptorEx(VT_I4, 1, &a);
    printf("with a type %lx: ", h);
    describe(a);
    SafeArrayDestroyDescriptor(a);
    h = SafeArrayAllocDescriptor(0, &a);
    printf("no dimensions %lx\n", h);

    a = SafeArrayCreateVector(VT_I4, 0, 2);
    b = SafeArrayCreateVector(VT_I4, 5, 2);
    SafeArrayPutElement(a, &at, &value);
    at = 6;
    value = 0;
    h = SafeArrayCopyData(a, b);
    SafeArrayGetElement(b, &at, &value);
    printf("contents %lx %ld, ", h, value);
    SafeArrayDestroy(b);
    b = SafeArrayCreateVector(VT_I4, 0, 3);
    h = SafeArrayCopyData(a, b);
    printf("another size %lx\n", h);
    SafeArrayDestroy(b);
    SafeArrayDestroy(a);
}

static void bytes(void)
{
    SAFEARRAY *a = SafeArrayCreateVector(VT_UI1, 0, 3), *b = NULL;
    BSTR s = NULL;
    void *data;
    HRESULT h;

    SafeArrayAccessData(a, &data);
    memcpy(data, "xyz", 3);
    SafeArrayUnaccessData(a);
    h = BstrFromVector(a, &s);
    printf("bytes as a string: %lx %u\n", h, SysStringByteLen(s));
    h = VectorFromBstr(s, &b);
    printf("and back: %lx, ", h);
    describe(b);
    SafeArrayDestroy(b);
    SafeArrayDestroy(a);
    SysFreeString(s);
    a = SafeArrayCreateVector(VT_I4, 0, 2);
    h = BstrFromVector(a, &s);
    printf("numbers: %lx\n", h);
    SafeArrayDestroy(a);
}

static void nothing(void)
{
    void *data;
    LONG n = 0;
    VARTYPE vt;
    SAFEARRAY *b = NULL;
    printf("null: %lx ", SafeArrayAccessData(NULL, &data));
    printf("%lx ", SafeArrayLock(NULL));
    printf("%lx ", SafeArrayUnlock(NULL));
    printf("%u %u ", SafeArrayGetDim(NULL), SafeArrayGetElemsize(NULL));
    printf("%lx ", SafeArrayGetVartype(NULL, &vt));
    printf("%lx ", SafeArrayGetLBound(NULL, 1, &n));
    printf("%lx ", SafeArrayPutElement(NULL, &n, &n));
    printf("%lx ", SafeArrayDestroy(NULL));
    printf("%lx %d\n", SafeArrayCopy(NULL, &b), b == NULL);
}

int main(void)
{
    SAFEARRAY *a;
    VARIANT v, w;
    LONG at = 1;
    HRESULT h;

    types();
    table();
    strings();
    by_hand();
    bytes();
    nothing();
    a = SafeArrayCreateVector(VT_VARIANT, 0, 2);
    v.vt = VT_BSTR;
    v.bstrVal = SysAllocString(L"q");
    SafeArrayPutElement(a, &at, &v);
    VariantInit(&w);
    h = SafeArrayGetElement(a, &at, &w);
    printf("a variant: %lx %ls, a copy %d\n", h, w.bstrVal, w.bstrVal != v.bstrVal);
    VariantClear(&w);
    VariantClear(&v);
    SafeArrayDestroy(a);
    a = SafeArrayCreateVector(VT_I4, 0, 0x7FFFFFFF);
    printf("too large: %d\n", a == NULL);
    return 0;
}
