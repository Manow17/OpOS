/* BSTR strings: lengths, what stands behind them, new ones in place of old
 * ones, joining, comparing, holding.
 */
// libs: oleaut32
#include <windows.h>
#include <oleauto.h>
#include <stdio.h>

static void lengths(void)
{
    BSTR s = SysAllocString(L"abc");
    printf("length %u, %u bytes, in front %lu, ends with %d\n", SysStringLen(s), SysStringByteLen(s), ((DWORD *)s)[-1], s[3]);
    SysFreeString(s);
    s = SysAllocStringLen(L"a\0bc", 3);
    printf("with a NUL inside: %u, %d %d %d\n", SysStringLen(s), s[1], s[2], s[3]);
    SysFreeString(s);
    s = SysAllocStringLen(NULL, 5);
    printf("without text: %u, ends with %d\n", SysStringLen(s), s[5]);
    SysFreeString(s);
    s = SysAllocStringByteLen("abc", 3);
    printf("odd: %u bytes, length %u: %x %x %x\n", SysStringByteLen(s), SysStringLen(s), ((BYTE *)s)[2], ((BYTE *)s)[3], ((BYTE *)s)[4]);
    SysFreeString(s);
    s = SysAllocStringByteLen(NULL, 0);
    printf("empty: %d %u\n", s != NULL, SysStringLen(s));
    SysFreeString(s);
    printf("null: %d %u %u\n", SysAllocString(NULL) == NULL, SysStringLen(NULL), SysStringByteLen(NULL));
    SysFreeString(NULL);
    printf("too long: %d\n", SysAllocStringLen(NULL, 0x7FFFFFFF) == NULL);
}

static void replaced(void)
{
    BSTR s = SysAllocString(L"abc");
    int ok = SysReAllocString(&s, L"longer text");
    printf("%d %ls\n", ok, s);
    ok = SysReAllocStringLen(&s, L"xyz", 2);
    printf("%d %ls\n", ok, s);
    ok = SysReAllocStringLen(&s, s + 1, 1);
    printf("from itself: %d %ls\n", ok, s);
    ok = SysReAllocStringLen(&s, NULL, 4);
    printf("only longer: %d %u, still %c, ends with %d\n", ok, SysStringLen(s), s[0], s[4]);
    ok = SysReAllocString(&s, NULL);
    printf("by null: %d %d\n", ok, s == NULL);
}

static void joined(const wchar_t *a, const wchar_t *b)
{
    BSTR x = SysAllocString(a), y = SysAllocString(b), both = NULL;
    HRESULT h = VarBstrCat(x, y, &both);
    printf("%lx [%ls] %u\n", h, both, SysStringLen(both));
    SysFreeString(both);
    SysFreeString(x);
    SysFreeString(y);
}

static HRESULT order(const wchar_t *a, const wchar_t *b, ULONG flags)
{
    BSTR x = SysAllocString(a), y = SysAllocString(b);
    HRESULT h = VarBstrCmp(x, y, 0x409, flags);
    SysFreeString(x);
    SysFreeString(y);
    return h;
}

/* Newer than MinGW's headers. */
static void held(void)
{
    HMODULE dll = GetModuleHandleA("oleaut32");
    HRESULT(WINAPI * hold)(BSTR) = (HRESULT(WINAPI *)(BSTR))(void *)GetProcAddress(dll, "SysAddRefString");
    void(WINAPI * release)(BSTR) = (void(WINAPI *)(BSTR))(void *)GetProcAddress(dll, "SysReleaseString");
    BSTR s = SysAllocString(L"pin");
    HRESULT h = hold(s);
    SysFreeString(s);
    printf("held: %lx %ls\n", h, s);
    release(s);
}

int main(void)
{

    lengths();
    replaced();
    joined(L"ab", L"cd");
    joined(NULL, L"x");
    joined(NULL, NULL);
    printf("order: %lx %lx %lx, case %lx %lx\n", order(L"a", L"b", 0), order(L"a", L"a", 0), order(L"b", L"a", 0), order(L"a", L"A", 0),
           order(L"a", L"A", NORM_IGNORECASE));
    printf("order of null: %lx %lx %lx, of empty %lx\n", order(NULL, NULL, 0), order(NULL, L"a", 0), order(L"a", NULL, 0), order(NULL, L"", 0));
    held();
    return 0;
}
