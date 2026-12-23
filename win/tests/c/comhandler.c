// libs: ole32 uuid advapi32
//
// In-process handlers: what COM does with a class's InprocHandler32 when its
// InprocServer32 fails, and when only one of them is asked for or there.
#define COBJMACROS
#include "helpers/comserver.h"

static const struct {
    const GUID *clsid;
    const char *name, *file, *model;
} classes[] = {
    { &CLSID_Plain, "Plain", "comserver.dll", "Both" },
    { &CLSID_Refused, "Refused", "comserver.dll", "Both" },
    { &CLSID_Broken, "Broken", "comserver.dll", "Both" },
    { &CLSID_Unmade, "Unmade", "comserver.dll", "Both" },
    { &CLSID_Loner, "Loner", "comserver.dll", "Both" },
    { &CLSID_Spare, "no such DLL", "comnowhere.dll", "Both" },
    { &CLSID_Aggregate, "a DLL without classes", "comnone.dll", "Both" },
    { &CLSID_Free, "no such model", "comserver.dll", "Nonsense" },
    { &CLSID_Unknown2, "a handler of no such model", "comserver.dll", "Both" },
};
#define CLASSES (int)(sizeof classes / sizeof *classes)

static void show(const char *what, HRESULT hr, void *object)
{
    printf("%s: %08lX%s\n", what, (unsigned long)hr, SUCCEEDED(hr) && object ? ", an object" : "");
    if (SUCCEEDED(hr) && object)
        IUnknown_Release((IUnknown *)object);
}

/* A class asked for twice: the second time it is loaded. */
static void class_twice(int i, DWORD context, const GUID *iid)
{
    int n;
    for (n = 0; n < 2; n++) {
        void *object = NULL;
        HRESULT hr = CoCreateInstance(classes[i].clsid, NULL, context, iid, &object);
        show("  object", hr, object);
    }
}

static void class_object_twice(int i, DWORD context, const GUID *iid)
{
    int n;
    for (n = 0; n < 2; n++) {
        void *object = NULL;
        HRESULT hr = CoGetClassObject(classes[i].clsid, context, NULL, iid, &object);
        show("  class object", hr, object);
    }
}

static void both(const char *what, DWORD context)
{
    int i;
    printf("-- %s, context %lX\n", what, (unsigned long)context);
    for (i = 0; i < CLASSES; i++) {
        printf("%s\n", classes[i].name);
        CoInitialize(NULL); /* CoUninitialize unloads: all classes are new */
        class_twice(i, context, &IID_ICounter);
        CoUninitialize();
        CoInitialize(NULL);
        class_object_twice(i, context, &IID_IClassFactory);
        CoUninitialize();
    }
    printf("an interface that nobody has\n");
    CoInitialize(NULL);
    class_twice(0, context, &IID_INobody);
    CoUninitialize();
    CoInitialize(NULL);
    class_object_twice(0, context, &IID_INobody);
    CoUninitialize();
}

/* When a handler's DLL goes that nobody uses any more. */
static void unused(const char *model)
{
    void *object = NULL;
    HRESULT hr;
    printf("-- an unused handler, %s\n", model);
    server_value(&CLSID_Plain, "\\InprocHandler32", "ThreadingModel", REG_SZ, model);
    CoInitialize(NULL);
    hr = CoCreateInstance(&CLSID_Plain, NULL, CLSCTX_INPROC_HANDLER, &IID_ICounter, &object);
    show("object", hr, object);
    CoFreeUnusedLibraries();
    printf("CoFreeUnusedLibraries: %s\n", GetModuleHandleA("comother.dll") ? "loaded" : "gone");
    CoFreeUnusedLibrariesEx(0, 0);
    printf("CoFreeUnusedLibrariesEx, at once: %s\n", GetModuleHandleA("comother.dll") ? "loaded" : "gone");
    CoUninitialize();
}

int main(void)
{
    static const DWORD contexts[] = { CLSCTX_INPROC_SERVER, CLSCTX_INPROC_HANDLER, CLSCTX_INPROC, CLSCTX_ALL };
    char path[MAX_PATH];
    int i, c;
    setvbuf(stdout, NULL, _IONBF, 0);
    server_remove_all();
    for (i = 0; i < CLASSES; i++)
        server_register(classes[i].clsid, classes[i].file, classes[i].model);
    for (c = 0; c < 4; c++)
        both("no handler", contexts[c]);

    server_path(path, "comother.dll");
    for (i = 0; i < CLASSES; i++) {
        server_value(classes[i].clsid, "\\InprocHandler32", NULL, REG_SZ, path);
        server_value(classes[i].clsid, "\\InprocHandler32", "ThreadingModel", REG_SZ, classes[i].clsid == &CLSID_Unknown2 ? "Nonsense" : "Both");
    }
    /* It stays from here on: two DLLs that go in one call go in any order. */
    server_hold("comserver.dll", 1);
    for (c = 0; c < 4; c++)
        both("a handler", contexts[c]);
    unused("Apartment");
    unused("Both");
    server_remove_all();
    return 0;
}
