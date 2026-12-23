/* When COM unloads a server DLL: CoFreeUnusedLibraries(Ex) with delays, for
   classes of every ThreadingModel, objects and locks that keep it, several
   apartments, DLLs that cannot be asked, CoUninitialize; CoLoadLibrary and
   CoFreeLibrary. The DLLs (helpers/comserver.dll.c) say when they come, are
   asked, and go. No call here unloads two DLLs that both can be asked: their
   order would be that of Windows's hash table. */
// libs: ole32 uuid advapi32
#define COBJMACROS
#include "helpers/comserver.h"

static ICounter *make(REFCLSID clsid)
{
    ICounter *p = NULL;
    HRESULT hr = CoCreateInstance(clsid, NULL, CLSCTX_INPROC_SERVER, &IID_ICounter, (void **)&p);
    if (hr != S_OK)
        printf("an object: %08lX\n", (unsigned long)hr);
    return p;
}

static void use(REFCLSID clsid)
{
    ICounter *p = make(clsid);
    if (p)
        ICounter_Release(p);
}

static void loaded(const char *when)
{
    printf("%s: comserver %s, comother %s\n", when, GetModuleHandleA("comserver.dll") ? "loaded" : "not loaded", GetModuleHandleA("comother.dll") ? "loaded" : "not loaded");
}

static void unused(void)
{
    CoFreeUnusedLibraries();
    loaded("CoFreeUnusedLibraries");
}

static void unused_ex(DWORD delay)
{
    char what[50];
    sprintf(what, "CoFreeUnusedLibrariesEx %ld", (long)delay);
    CoFreeUnusedLibrariesEx(delay, 0);
    loaded(what);
}

/* ------------------------------------------------------ one apartment ---- */

static void one(const char *model, DWORD apartment)
{
    ICounter *p;
    IClassFactory *factory = NULL;
    printf("-- %s, %s\n", model ? model : "no model", apartment ? "STA" : "MTA");
    server_register(&CLSID_Plain, "comserver.dll", model);
    server_register(&CLSID_Spare, "comserver.dll", model);
    CoInitializeEx(NULL, apartment);
    p = make(&CLSID_Plain);
    use(&CLSID_Spare);
    unused();
    unused_ex(0);
    ICounter_Release(p);
    unused();
    unused();
    unused_ex(INFINITE);
    unused_ex(0);
    unused_ex(0);
    CoGetClassObject(&CLSID_Plain, CLSCTX_INPROC_SERVER, NULL, &IID_IClassFactory, (void **)&factory);
    IClassFactory_LockServer(factory, TRUE);
    IClassFactory_Release(factory);
    unused_ex(0);
    IClassFactory_LockServer(factory, FALSE); /* it is static, and loaded */
    unused_ex(0);
    use(&CLSID_Plain);
    printf("CoUninitialize\n");
    CoUninitialize();
    loaded("after it");
    CoInitializeEx(NULL, apartment);
    p = make(&CLSID_Plain);
    printf("CoUninitialize with an object left\n");
    CoUninitialize();
    loaded("after it");
}

static void delays(void)
{
    ICounter *p;
    printf("-- delays\n");
    server_register(&CLSID_Plain, "comserver.dll", "Both");
    CoInitialize(NULL);
    use(&CLSID_Plain);
    unused_ex(800);
    unused_ex(800);
    Sleep(900);
    unused_ex(800);
    printf("- used again meanwhile\n");
    use(&CLSID_Plain);
    unused_ex(800);
    use(&CLSID_Plain);
    Sleep(900);
    unused_ex(100000);
    Sleep(900);
    unused_ex(800);
    Sleep(900);
    unused(); /* the time set first counts */
    printf("- busy meanwhile\n");
    use(&CLSID_Plain);
    unused_ex(800);
    p = make(&CLSID_Plain);
    unused_ex(800);
    ICounter_Release(p);
    Sleep(900);
    unused_ex(800);
    Sleep(900);
    unused_ex(800);
    printf("- waiting when all ends\n");
    use(&CLSID_Plain);
    unused();
    CoUninitialize();
    loaded("CoUninitialize");
}

static void models_mixed(void)
{
    printf("-- one DLL, two models\n");
    server_register(&CLSID_Plain, "comserver.dll", "Both");
    server_register(&CLSID_Spare, "comserver.dll", "Apartment");
    CoInitialize(NULL);
    use(&CLSID_Plain);
    use(&CLSID_Spare);
    unused();
    unused_ex(0);
    use(&CLSID_Spare);
    use(&CLSID_Plain);
    unused();
    CoUninitialize();
}

static void other(void)
{
    printf("-- a DLL that cannot be asked\n");
    server_register(&CLSID_Plain, "comserver.dll", "Apartment");
    server_register(&CLSID_Spare, "comother.dll", "Apartment");
    CoInitialize(NULL);
    use(&CLSID_Plain);
    use(&CLSID_Spare);
    unused_ex(0);
    unused_ex(0);
    use(&CLSID_Spare);
    use(&CLSID_Plain);
    printf("CoUninitialize\n");
    CoUninitialize();
    loaded("after it");
}

static void two_names(void)
{
    printf("-- one DLL under two names\n");
    server_register(&CLSID_Plain, "comserver.dll", "Both");
    server_value(&CLSID_Spare, "\\InprocServer32", NULL, REG_SZ, "comserver.dll");
    server_value(&CLSID_Spare, "\\InprocServer32", "ThreadingModel", REG_SZ, "Both");
    CoInitialize(NULL);
    use(&CLSID_Plain);
    use(&CLSID_Spare);
    unused_ex(0);
    CoUninitialize();
}

/* The same, with each name used by one of two apartments: when the thread's
   ends, only its name is asked about. */
static DWORD WINAPI use_spare(void *p)
{
    (void)p;
    CoInitialize(NULL);
    use(&CLSID_Spare);
    printf("CoUninitialize on the thread\n");
    CoUninitialize();
    return 0;
}

static void two_names_apart(void)
{
    HANDLE t;
    printf("-- one DLL under two names, in two apartments\n");
    CoInitialize(NULL);
    use(&CLSID_Plain);
    t = CreateThread(NULL, 0, use_spare, NULL, 0, NULL);
    WaitForSingleObject(t, INFINITE);
    CloseHandle(t);
    unused();
    unused_ex(0);
    CoUninitialize();
}

/* -------------------------------------------------- several apartments ---- */

/* A thread that does what it is told: S STA, M MTA, u CoUninitialize, c an
   object made and released, k one kept, f CoFreeUnusedLibraries, 0 the same
   without a delay, x end. */
struct worker {
    HANDLE thread, go, done;
    char order;
    char name;
};

static void obey(char name, char order)
{
    printf("%c %s\n", name, order == 'S' ? "enters an STA" : order == 'M' ? "enters the MTA" : order == 'u' ? "leaves" : order == 'c' ? "makes an object" : order == 'k' ? "makes an object and keeps it"
                           : order == 'f' ? "frees unused libraries" : order == '0' ? "frees them now" : "ends");
    switch (order) {
    case 'S': CoInitializeEx(NULL, COINIT_APARTMENTTHREADED); break;
    case 'M': CoInitializeEx(NULL, COINIT_MULTITHREADED); break;
    case 'u': CoUninitialize(); break;
    case 'c': use(&CLSID_Plain); break;
    case 'k': make(&CLSID_Plain); break;
    case 'f': CoFreeUnusedLibraries(); break;
    case '0': CoFreeUnusedLibrariesEx(0, 0); break;
    }
}

static DWORD WINAPI work(void *p)
{
    struct worker *w = p;
    char order;
    do {
        WaitForSingleObject(w->go, INFINITE);
        order = w->order; /* after `done` it is the next one */
        obey(w->name, order);
        if (order != 'x')
            SetEvent(w->done);
    } while (order != 'x');
    return 0;
}

/* `plan`: a worker (A or B) and an order each time. */
static void play(const char *model, const char *plan)
{
    struct worker w[2];
    int i;
    printf("-- %s: %s\n", model, plan);
    server_register(&CLSID_Plain, "comserver.dll", model);
    for (i = 0; i < 2; i++) {
        w[i].name = (char)('A' + i);
        w[i].go = CreateEventA(NULL, FALSE, FALSE, NULL);
        w[i].done = CreateEventA(NULL, FALSE, FALSE, NULL);
        w[i].thread = CreateThread(NULL, 0, work, &w[i], 0, NULL);
    }
    for (; *plan; plan += plan[2] ? 3 : 2) {
        struct worker *x = &w[plan[0] - 'A'];
        x->order = plan[1];
        SetEvent(x->go);
        WaitForSingleObject(x->order == 'x' ? x->thread : x->done, INFINITE);
    }
    loaded("at the end");
    for (i = 0; i < 2; i++) {
        CloseHandle(w[i].thread);
        CloseHandle(w[i].go);
        CloseHandle(w[i].done);
    }
}

/* --------------------------------------------------- CoLoadLibrary ---- */

static void libraries(void)
{
    char path[MAX_PATH];
    OLECHAR wide[MAX_PATH], missing[] = { 'c', 'o', 'm', 'n', 'o', 's', 'u', 'c', 'h', '.', 'd', 'l', 'l', 0 };
    HINSTANCE m;
    DWORD e;
    int i;
    printf("-- CoLoadLibrary\n");
    server_path(path, "comserver.dll");
    for (i = 0; path[i]; i++)
        wide[i] = (unsigned char)path[i];
    wide[i] = 0;
    CoInitialize(NULL);
    m = CoLoadLibrary(wide, FALSE);
    printf("CoLoadLibrary: %s\n", m ? "a module" : "NULL");
    CoFreeLibrary(m);
    loaded("CoFreeLibrary");
    m = CoLoadLibrary(wide, TRUE);
    printf("CoLoadLibrary, to be freed: %s\n", m ? "a module" : "NULL");
    unused_ex(0);
    CoFreeAllLibraries();
    loaded("CoFreeAllLibraries");
    CoUninitialize();
    loaded("CoUninitialize");
    CoFreeAllLibraries();
    CoFreeLibrary(m);
    loaded("CoFreeLibrary");
    m = CoLoadLibrary(missing, TRUE);
    e = GetLastError();
    printf("CoLoadLibrary, no such file: %s, error %lu\n", m ? "a module" : "NULL", (unsigned long)e);
    CoFreeUnusedLibraries();
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    server_remove_all();
    one("Both", COINIT_APARTMENTTHREADED);
    one("Both", COINIT_MULTITHREADED);
    one("Free", COINIT_MULTITHREADED);
    one("Apartment", COINIT_APARTMENTTHREADED);
    one(NULL, COINIT_APARTMENTTHREADED);
    delays();
    models_mixed();
    other();
    two_names();
    two_names_apart();
    server_remove_all();
    play("Both", "AS BS Ac B0 Bf Au Bu Ax Bx");
    play("Both", "AS BS Ac Bc A0 Bu Au Ax Bx");
    play("Both", "AS BS Ac Bc A0 B0 Bu Au Ax Bx");
    play("Both", "AS BS Ac Au B0 Bu Ax Bx");
    play("Both", "AS BS Ak Au B0 Bu Ax Bx");
    play("Both", "AS BS Ak Bc Au Bu Ax Bx");
    play("Both", "AM BM Ac Bc Au B0 Bu Ax Bx");
    play("Both", "AM BM Ac Bc Au Bu Ax Bx");
    play("Both", "AM BS Ac Bc Au Bf Bu Ax Bx");
    play("Both", "AM BS Bc Bu Af A0 Au Ax Bx");
    play("Both", "AM Bc B0 Bc Bf Bx Au Ax");
    play("Apartment", "AS BS Ac Bc Af Bf Au Bu Ax Bx");
    play("Apartment", "AS BS Ac Af Bc Au Bu Ax Bx");
    play("Apartment", "AS BS Ac Ax B0 Bu Bx");
    play("Both", "AS Ac AS Au Au Bx Ax");
    play("Both", "AS Ac AS Ax Bx");
    server_remove_all();
    libraries();
    server_remove_all();
    return 0;
}
