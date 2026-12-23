// Task memory: CoTaskMemAlloc, CoTaskMemRealloc, CoTaskMemFree, and the
// IMalloc that CoGetMalloc gives.
// libs: ole32
//
// Not tested: CoRegisterMallocSpy, which OpOS refuses; a null place for
// CoGetMalloc and QueryInterface, where Windows crashes.
#define COBJMACROS
#include <windows.h>
#include <objbase.h>
#include <stdio.h>
#include <string.h>

static const GUID ids[] = {
    {0x00000000, 0, 0, {0xC0, 0, 0, 0, 0, 0, 0, 0x46}},                               // IUnknown
    {0x00000002, 0, 0, {0xC0, 0, 0, 0, 0, 0, 0, 0x46}},                               // IMalloc
    {0x00000003, 0, 0, {0xC0, 0, 0, 0, 0, 0, 0, 0x46}},                               // IMarshal
    {0x0000001D, 0, 0, {0xC0, 0, 0, 0, 0, 0, 0, 0x46}},                               // IMallocSpy
    {0x94EA2B94, 0xE9CC, 0x49E0, {0xC0, 0xFF, 0xEE, 0x64, 0xCA, 0x8F, 0x5B, 0x90}}, // IAgileObject
};

static void about(const char *what, IMalloc *m, void *p)
{
    long size = (long)IMalloc_GetSize(m, p);
    int mine = IMalloc_DidAlloc(m, p);
    printf("%s: size %ld, from here %d\n", what, size, mine);
}

int main(void)
{
    static const SIZE_T sizes[] = {0, 1, 15, 16, 17, 4096, 1 << 20};
    IMalloc *m, *again;
    IUnknown *u;
    HANDLE heap;
    HRESULT h;
    void *p, *q;
    char *t;
    unsigned i;
    unsigned long n;
    for (i = 0; i < 4; i++) {
        m = (IMalloc *)&u;
        h = CoGetMalloc(i, &m);
        printf("CoGetMalloc %u: %08lX null %d\n", i, (unsigned long)h, m == NULL);
    }
    CoGetMalloc(1, &m);
    CoGetMalloc(1, &again);
    printf("the same one: %d\n", m == again);
    for (i = 0; i < 2; i++) {
        n = IMalloc_AddRef(m);
        printf("add %lu\n", n);
    }
    for (i = 0; i < 4; i++) {
        n = IMalloc_Release(m);
        printf("release %lu\n", n);
    }
    for (i = 0; i < sizeof ids / sizeof *ids; i++) {
        u = (IUnknown *)&u;
        h = IMalloc_QueryInterface(m, &ids[i], (void **)&u);
        printf("query %u: %08lX same %d null %d\n", i, (unsigned long)h, u == (IUnknown *)m, u == NULL);
    }
    for (i = 0; i < sizeof sizes / sizeof *sizes; i++) {
        printf("%lu bytes\n", (unsigned long)sizes[i]);
        p = IMalloc_Alloc(m, sizes[i]);
        q = CoTaskMemAlloc(sizes[i]);
        about("  IMalloc's", m, p);
        about("  CoTaskMemAlloc's", m, q);
        printf("  the process heap's: %d %d\n", HeapValidate(GetProcessHeap(), 0, p), (int)(HeapSize(GetProcessHeap(), 0, q) == sizes[i]));
        CoTaskMemFree(p);
        IMalloc_Free(m, q);
    }
    p = CoTaskMemAlloc((SIZE_T)-1);
    printf("all there is: %d\n", p != NULL);
    p = CoTaskMemAlloc((SIZE_T)1 << 46);
    printf("64 TB: %d\n", p != NULL);
    p = IMalloc_Alloc(m, (SIZE_T)-1);
    printf("all there is: %d\n", p != NULL);
    t = CoTaskMemAlloc(6);
    memcpy(t, "hello", 6);
    p = CoTaskMemRealloc(t, (SIZE_T)-1);
    printf("too much: %d, still \"%s\"\n", p != NULL, t);
    p = IMalloc_Realloc(m, t, (SIZE_T)-1);
    printf("too much: %d, still \"%s\"\n", p != NULL, t);
    t = CoTaskMemRealloc(t, 100000);
    printf("grown: \"%s\"\n", t);
    about("grown", m, t);
    t = IMalloc_Realloc(m, t, 3);
    printf("cut: \"%.3s\"\n", t);
    about("cut", m, t);
    t = CoTaskMemRealloc(t, 0);
    printf("to nothing: %d\n", t != NULL);
    p = CoTaskMemRealloc(NULL, 0);
    about("nothing to nothing", m, p);
    p = IMalloc_Realloc(m, p, 0);
    printf("and again: %d\n", p != NULL);
    p = IMalloc_Realloc(m, NULL, 10);
    about("nothing to 10", m, p);
    CoTaskMemFree(p);
    CoTaskMemFree(NULL);
    IMalloc_Free(m, NULL);
    IMalloc_HeapMinimize(m);
    about("null", m, NULL);
    p = HeapAlloc(GetProcessHeap(), 0, 20);
    about("HeapAlloc's", m, p);
    printf("the middle of it: %d %d\n", IMalloc_DidAlloc(m, (char *)p + 4), IMalloc_DidAlloc(m, (char *)p + 16));
    CoTaskMemFree(p);
    heap = HeapCreate(0, 0, 0);
    p = HeapAlloc(heap, 0, 20);
    printf("another heap's: %d\n", IMalloc_DidAlloc(m, p));
    HeapDestroy(heap);
    printf("on the stack: %d\n", IMalloc_DidAlloc(m, &heap));
    printf("a small number: %d\n", IMalloc_DidAlloc(m, (void *)5));
    return 0;
}
