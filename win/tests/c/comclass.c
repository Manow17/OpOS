/* CoGetClassObject, CoCreateInstance and CoCreateInstanceEx with a server DLL
   (helpers/comserver.dll.c, which prints what is called): contexts, wrong
   arguments, servers that fail, references, several interfaces at once. The
   server is registered under HKEY_CURRENT_USER, and removed at the end. */
// libs: ole32 uuid advapi32
#define COBJMACROS
#include "helpers/comserver.h"

static const char *state(const void *p)
{
    return p == (void *)1 ? "untouched" : p ? "set" : "NULL";
}

static void get(const char *what, REFCLSID clsid, DWORD context, REFIID iid)
{
    void *p = (void *)1;
    HRESULT hr = CoGetClassObject(clsid, context, NULL, iid, &p);
    printf("%s: class object %08lX, %s\n", what, (unsigned long)hr, state(p));
    if (hr >= 0 && p && p != (void *)1)
        IUnknown_Release((IUnknown *)p);
}

static void make(const char *what, REFCLSID clsid, DWORD context, REFIID iid)
{
    void *p = (void *)1;
    HRESULT hr = CoCreateInstance(clsid, NULL, context, iid, &p);
    printf("%s: object %08lX, %s\n", what, (unsigned long)hr, state(p));
    if (hr >= 0 && p && p != (void *)1)
        IUnknown_Release((IUnknown *)p);
}

/* `wanted`: C ICounter, L ILabel, U IUnknown, N nobody's, 0 a null IID, P a
   pointer that is set already. */
static void several(const char *what, REFCLSID clsid, DWORD context, const char *wanted)
{
    MULTI_QI q[4];
    int i, n = (int)strlen(wanted);
    HRESULT hr;
    memset(q, 0, sizeof q);
    for (i = 0; i < n; i++) {
        q[i].pIID = wanted[i] == 'L' ? &IID_ILabel : wanted[i] == 'U' ? &IID_IUnknown : wanted[i] == 'N' ? &IID_INobody : wanted[i] == '0' ? NULL : &IID_ICounter;
        if (wanted[i] == 'P')
            q[i].pItf = (IUnknown *)1;
    }
    hr = CoCreateInstanceEx(clsid, NULL, context, NULL, n, q);
    printf("%s, %s: %08lX", what, wanted, (unsigned long)hr);
    for (i = 0; i < n; i++)
        printf(" [%08lX %s]", (unsigned long)q[i].hr, state(q[i].pItf));
    printf("\n");
    for (i = 0; i < n; i++)
        if (q[i].pItf && q[i].pItf != (IUnknown *)1)
            IUnknown_Release(q[i].pItf);
}

static void arguments(void)
{
    void *p = (void *)1;
    HRESULT hr = CoGetClassObject(&CLSID_Plain, CLSCTX_INPROC_SERVER, NULL, &IID_IClassFactory, NULL);
    printf("CoGetClassObject without a place: %08lX\n", (unsigned long)hr);
    hr = CoCreateInstance(&CLSID_Plain, NULL, CLSCTX_INPROC_SERVER, &IID_ICounter, NULL);
    printf("CoCreateInstance without a place: %08lX\n", (unsigned long)hr);
    hr = CoGetClassObject(&CLSID_Plain, CLSCTX_INPROC_SERVER, NULL, NULL, &p);
    printf("CoGetClassObject without an IID: %08lX, %s\n", (unsigned long)hr, state(p));
    p = (void *)1;
    hr = CoCreateInstance(&CLSID_Plain, NULL, CLSCTX_INPROC_SERVER, NULL, &p);
    printf("CoCreateInstance without an IID: %08lX, %s\n", (unsigned long)hr, state(p));
    hr = CoCreateInstanceEx(&CLSID_Plain, NULL, CLSCTX_INPROC_SERVER, NULL, 1, NULL);
    printf("CoCreateInstanceEx without a list: %08lX\n", (unsigned long)hr);
    several("nothing wanted", &CLSID_Plain, CLSCTX_INPROC_SERVER, "");
}

static void contexts(void)
{
    /* Every bit by itself and with CLSCTX_INPROC_SERVER, for a class whose
       DLL is not loaded yet, for the same class loaded, and for no class. */
    int i, round;
    for (round = 0; round < 2; round++) {
        for (i = 1; i < 32; i++) {
            char what[40];
            DWORD bit = 1ul << i;
            sprintf(what, "%s %08lX", round ? "loaded" : "new", (unsigned long)bit);
            make(what, &CLSID_Plain, bit, &IID_ICounter);
            if (round || (bit & 0x034C1000)) { /* the others would load it */
                strcat(what, " + 1");
                make(what, &CLSID_Plain, bit | CLSCTX_INPROC_SERVER, &IID_ICounter);
            }
            if (round)
                make("  no class", &CLSID_Unknown1, bit, &IID_ICounter);
        }
        make("nowhere", &CLSID_Plain, 0, &IID_ICounter);
        make("in-process", &CLSID_Plain, CLSCTX_INPROC_SERVER, &IID_ICounter);
        get("everywhere", &CLSID_Plain, CLSCTX_ALL, &IID_IClassFactory);
    }
}

static void references(void)
{
    ICounter *counter = NULL;
    ILabel *label = NULL;
    IUnknown *own = NULL, *other = NULL;
    IClassFactory *factory = NULL;
    HRESULT hr;
    LONG value = 0;
    ULONG n;
    char text[16];
    make("an object", &CLSID_Plain, CLSCTX_INPROC_SERVER, &IID_ICounter);
    get("its class", &CLSID_Plain, CLSCTX_INPROC_SERVER, &IID_IClassFactory);
    get("its class", &CLSID_Plain, CLSCTX_INPROC_SERVER, &IID_IUnknown);
    get("its class", &CLSID_Plain, CLSCTX_INPROC_SERVER, &IID_ICounter);
    make("nobody's interface", &CLSID_Plain, CLSCTX_INPROC_SERVER, &IID_INobody);
    hr = CoCreateInstance(&CLSID_Plain, NULL, CLSCTX_ALL, &IID_ICounter, (void **)&counter);
    printf("an object to use: %08lX\n", (unsigned long)hr);
    hr = ICounter_QueryInterface(counter, &IID_ILabel, (void **)&label);
    printf("its label: %08lX\n", (unsigned long)hr);
    ICounter_Next(counter, &value);
    ICounter_Next(counter, &value);
    ILabel_Text(label, text, sizeof text);
    printf("%s counted to %ld\n", text, (long)value);
    ICounter_QueryInterface(counter, &IID_IUnknown, (void **)&own);
    ILabel_QueryInterface(label, &IID_IUnknown, (void **)&other);
    printf("one IUnknown: %d\n", own == other);
    IUnknown_Release(own);
    IUnknown_Release(other);
    n = ICounter_Release(counter);
    printf("references left: %lu\n", (unsigned long)n);
    n = ILabel_Release(label);
    printf("references left: %lu\n", (unsigned long)n);
    hr = CoGetClassObject(&CLSID_Plain, CLSCTX_INPROC_SERVER, NULL, &IID_IClassFactory, (void **)&factory);
    printf("a class object to use: %08lX\n", (unsigned long)hr);
    hr = IClassFactory_CreateInstance(factory, NULL, &IID_ICounter, (void **)&counter);
    printf("its object: %08lX\n", (unsigned long)hr);
    ICounter_Next(counter, &value);
    printf("it counts to %ld\n", (long)value);
    ICounter_Release(counter);
    n = IClassFactory_Release(factory);
    printf("references left: %lu\n", (unsigned long)n);
}

static void lists(void)
{
    static const char *const wanted[] = { "C", "CL", "CLU", "LNU", "NCL", "NN", "N", "CP", "P", "C0", "0C" };
    int i;
    for (i = 0; i < 11; i++)
        several("several", &CLSID_Plain, CLSCTX_INPROC_SERVER, wanted[i]);
    several("no class", &CLSID_Unknown1, CLSCTX_INPROC_SERVER, "CL");
    several("not here", &CLSID_Plain, CLSCTX_LOCAL_SERVER, "CL");
    several("no context", &CLSID_Plain, 0x20, "CL");
    several("no factory", &CLSID_Loner, CLSCTX_INPROC_SERVER, "CL");
    /* The first time, every interface is tried. */
    several("a new class", &CLSID_Spare, CLSCTX_INPROC_SERVER, "NNL");
    several("the class again", &CLSID_Spare, CLSCTX_INPROC_SERVER, "NNL");
    several("a new class", &CLSID_Unmade, CLSCTX_INPROC_SERVER, "CLU");
    several("the class again", &CLSID_Unmade, CLSCTX_INPROC_SERVER, "CLU");
}

static void failures(void)
{
    get("refused", &CLSID_Refused, CLSCTX_INPROC_SERVER, &IID_IClassFactory);
    make("refused", &CLSID_Refused, CLSCTX_INPROC_SERVER, &IID_ICounter);
    make("refused again", &CLSID_Refused, CLSCTX_INPROC_SERVER, &IID_ICounter);
    get("broken", &CLSID_Broken, CLSCTX_INPROC_SERVER, &IID_IClassFactory);
    make("broken", &CLSID_Broken, CLSCTX_INPROC_SERVER, &IID_ICounter);
    /* Windows asks a class it knows twice for this: so once, then unload. */
    get("nothing", &CLSID_Nothing, CLSCTX_INPROC_SERVER, &IID_IClassFactory);
    CoFreeUnusedLibrariesEx(0, 0);
    make("nothing", &CLSID_Nothing, CLSCTX_INPROC_SERVER, &IID_ICounter);
    get("unmade", &CLSID_Unmade, CLSCTX_INPROC_SERVER, &IID_IClassFactory);
    make("unmade", &CLSID_Unmade, CLSCTX_INPROC_SERVER, &IID_ICounter);
    /* (On Windows a program dies if this is the first thing it does.) */
    get("ungiven", &CLSID_Ungiven, CLSCTX_INPROC_SERVER, &IID_IClassFactory);
    make("ungiven", &CLSID_Ungiven, CLSCTX_INPROC_SERVER, &IID_ICounter);
    get("loner", &CLSID_Loner, CLSCTX_INPROC_SERVER, &IID_IClassFactory);
    get("loner", &CLSID_Loner, CLSCTX_INPROC_SERVER, &IID_ICounter);
    make("loner", &CLSID_Loner, CLSCTX_INPROC_SERVER, &IID_ICounter);
    server_register(&CLSID_Unknown2, "comserver.dll", "Both");
    make("a class the server does not know", &CLSID_Unknown2, CLSCTX_INPROC_SERVER, &IID_ICounter);
}

/* CoCreateInstanceFromApp is for classes of the system only (not every import
   library has it). */
static void from_app(void)
{
    typedef HRESULT (STDAPICALLTYPE *FromApp)(REFCLSID, IUnknown *, DWORD, PVOID, DWORD, MULTI_QI *);
    FromApp f = (FromApp)(void *)GetProcAddress(GetModuleHandleA("ole32.dll"), "CoCreateInstanceFromApp");
    MULTI_QI q[2];
    HRESULT hr;
    memset(q, 0, sizeof q);
    q[0].pIID = &IID_ICounter;
    q[1].pIID = &IID_ILabel;
    hr = f(&CLSID_Plain, NULL, CLSCTX_INPROC_SERVER, NULL, 2, q);
    printf("from an app: %08lX [%08lX %s] [%08lX %s]\n", (unsigned long)hr, (unsigned long)q[0].hr, state(q[0].pItf), (unsigned long)q[1].hr, state(q[1].pItf));
    hr = f(&CLSID_Plain, NULL, CLSCTX_INPROC_SERVER, NULL, 0, q);
    printf("from an app, nothing wanted: %08lX\n", (unsigned long)hr);
    hr = f(&CLSID_Plain, NULL, CLSCTX_INPROC_SERVER, NULL, 1, NULL);
    printf("from an app, no list: %08lX\n", (unsigned long)hr);
}

int main(void)
{
    static const GUID *const classes[] = { &CLSID_Plain, &CLSID_Refused, &CLSID_Broken, &CLSID_Nothing, &CLSID_Unmade, &CLSID_Ungiven, &CLSID_Loner, &CLSID_Spare };
    int i;
    setvbuf(stdout, NULL, _IONBF, 0);
    server_remove_all();
    for (i = 0; i < 8; i++)
        server_register(classes[i], "comserver.dll", "Both");

    printf("-- before CoInitialize\n");
    arguments();
    make("a class", &CLSID_Plain, CLSCTX_INPROC_SERVER, &IID_ICounter);
    make("no class", &CLSID_Unknown1, CLSCTX_INPROC_SERVER, &IID_ICounter);
    make("no context", &CLSID_Plain, 0x20, &IID_ICounter);
    get("a class", &CLSID_Plain, CLSCTX_INPROC_SERVER, &IID_IClassFactory);
    several("several", &CLSID_Plain, CLSCTX_INPROC_SERVER, "CL");

    CoInitialize(NULL);
    printf("-- arguments\n");
    arguments();
    printf("-- failures\n");
    failures();
    printf("-- contexts\n");
    CoFreeUnusedLibrariesEx(0, 0);
    contexts();
    server_hold("comserver.dll", 2);
    printf("-- references\n");
    references();
    printf("-- several interfaces\n");
    server_hold("comserver.dll", 1);
    CoFreeUnusedLibrariesEx(0, 0); /* so that all classes are new */
    make("an object", &CLSID_Plain, CLSCTX_INPROC_SERVER, &IID_ICounter);
    lists();
    server_hold("comserver.dll", 2);
    several("references", &CLSID_Plain, CLSCTX_INPROC_SERVER, "CLU");
    several("references", &CLSID_Plain, CLSCTX_INPROC_SERVER, "LNC");
    from_app();
    server_hold("comserver.dll", 0);
    CoUninitialize();
    server_remove_all();
    return 0;
}
