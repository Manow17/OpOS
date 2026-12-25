/* uiautomationcore from a program's side: what null is refused with, and the
   reserved values. Whether somebody listens differs from PC to PC and is not
   printed. */
// libs: uiautomationcore ole32 oleaut32 user32
#include <windows.h>
#include <ole2.h>
#include <oleauto.h>
#include <stdio.h>

typedef HRESULT(WINAPI *Give)(IUnknown **);
typedef HRESULT(WINAPI *Raise)(void *, ...);
typedef HRESULT(WINAPI *Host)(HWND, void **);
typedef HRESULT(WINAPI *Changed)(void *, int, VARIANT, VARIANT);

static HMODULE dll;

static FARPROC function(const char *name)
{
    FARPROC f = GetProcAddress(dll, name);
    if (!f) {
        printf("%s is missing\n", name);
        ExitProcess(1);
    }
    return f;
}

static void reserved(void)
{
    static const GUID unknown = {0, 0, 0, {0xC0, 0, 0, 0, 0, 0, 0, 0x46}}, other = {0x12345678, 1, 2, {3}};
    Give mixed = (Give)(void *)function("UiaGetReservedMixedAttributeValue");
    Give none = (Give)(void *)function("UiaGetReservedNotSupportedValue");
    IUnknown *a = NULL, *b = NULL, *c = NULL;
    void *p = NULL;
    HRESULT h = mixed(&a), i = none(&b), j = mixed(&c);
    printf("reserved: %08lx %08lx %08lx, same %d, two %d\n", h, i, j, a == c, a != b);
    h = mixed(NULL);
    i = none(NULL);
    printf("to null: %08lx %08lx\n", h, i);
    h = a->lpVtbl->QueryInterface(a, &unknown, &p);
    printf("IUnknown: %08lx, itself %d\n", h, p == (void *)a);
    h = a->lpVtbl->QueryInterface(a, &other, &p);
    printf("another: %08lx, null %d\n", h, p == NULL);
    h = (HRESULT)a->lpVtbl->AddRef(a);
    i = (HRESULT)a->lpVtbl->Release(a);
    printf("counts: %ld %ld\n", h, i);
}

static void nothing(void)
{
    static const char *const names[] = {"UiaRaiseAutomationEvent", "UiaRaiseStructureChangedEvent", "UiaRaiseNotificationEvent",
                                        "UiaRaiseAsyncContentLoadedEvent", "UiaRaiseTextEditTextChangedEvent", "UiaRaiseChangesEvent",
                                        "UiaDisconnectProvider"};
    VARIANT v;
    HRESULT h;
    int i;
    for (i = 0; i < 7; i++) {
        h = ((Raise)(void *)function(names[i]))(NULL, 0, NULL, NULL, NULL);
        printf("%s(null): %08lx\n", names[i], h);
    }
    VariantInit(&v);
    h = ((Changed)(void *)function("UiaRaiseAutomationPropertyChangedEvent"))(NULL, 30000, v, v);
    printf("UiaRaiseAutomationPropertyChangedEvent(null): %08lx\n", h);
}

static void windows(void)
{
    Host host = (Host)(void *)function("UiaHostProviderFromHwnd");
    LRESULT(WINAPI * give)(HWND, WPARAM, LPARAM, void *) = (LRESULT(WINAPI *)(HWND, WPARAM, LPARAM, void *))(void *)function("UiaReturnRawElementProvider");
    BOOL(WINAPI * has)(HWND) = (BOOL(WINAPI *)(HWND))(void *)function("UiaHasServerSideProvider");
    HWND gone = (HWND)(ULONG_PTR)0x7777770;
    void *p = (void *)1;
    HRESULT h = host(NULL, &p);
    printf("host of null: %08lx, null %d\n", h, p == NULL);
    p = (void *)1;
    h = host(gone, &p);
    printf("host of no window: %08lx, null %d\n", h, p == NULL);
    h = host(GetDesktopWindow(), NULL);
    printf("host to null: %08lx\n", h);
    printf("returned: %ld\n", (long)give(NULL, 0, 0, NULL));
    printf("has: %d %d\n", has(NULL), has(gone));
}

int main(void)
{
    dll = LoadLibraryA("uiautomationcore.dll");
    function("UiaClientsAreListening");
    function("UiaDisconnectAllProviders");
    reserved();
    nothing();
    windows();
    return 0;
}
