/* Where COM finds a class's server: what the registry may say (kinds of
   values, paths, ThreadingModel in every apartment, handlers, TreatAs), DLLs
   that are missing or no servers, and classes whose DLL is loaded already.
   Keys under HKEY_CURRENT_USER, removed at the end. */
// libs: ole32 uuid advapi32 user32
#define COBJMACROS
#include "helpers/comserver.h"

static void make(const char *what, REFCLSID clsid, DWORD context)
{
    ICounter *p = NULL;
    HRESULT hr = CoCreateInstance(clsid, NULL, context, &IID_ICounter, (void **)&p);
    char text[16] = "nothing";
    if (hr >= 0 && p) {
        ILabel *label = NULL;
        ICounter_QueryInterface(p, &IID_ILabel, (void **)&label);
        ILabel_Text(label, text, sizeof text);
        ILabel_Release(label);
        ICounter_Release(p);
    }
    printf("%s: %08lX, %s\n", what, (unsigned long)hr, text);
}

/* Makes an object of the class, and unloads its DLL. */
static void once(const char *what)
{
    make(what, &CLSID_Plain, CLSCTX_INPROC_SERVER);
    CoFreeUnusedLibrariesEx(0, 0);
}

static void file_is(const char *what, DWORD type, const char *text)
{
    server_remove(&CLSID_Plain);
    server_value(&CLSID_Plain, "\\InprocServer32", NULL, type, text);
    server_value(&CLSID_Plain, "\\InprocServer32", "ThreadingModel", REG_SZ, "Both");
    once(what);
}

static void files(void)
{
    char path[MAX_PATH], text[2 * MAX_PATH], folder[MAX_PATH];
    HANDLE f;
    DWORD n;
    server_path(path, "comserver.dll");
    file_is("full path", REG_SZ, path);
    sprintf(text, "\"%s\"", path);
    file_is("in quotes", REG_SZ, text);
    sprintf(text, "\"%s", path);
    file_is("one quote", REG_SZ, text);
    sprintf(text, "\"%s\" /x", path);
    file_is("with an option", REG_SZ, text);
    sprintf(text, " %s ", path);
    file_is("spaces around", REG_SZ, text);
    server_path(path, "comserver");
    file_is("without .dll", REG_SZ, path);
    file_is("name only", REG_SZ, "comserver.dll");
    file_is("name without .dll", REG_SZ, "comserver");

    server_path(folder, "");
    folder[strlen(folder) - 1] = 0;
    SetEnvironmentVariableA("COMFIND", folder);
    file_is("REG_EXPAND_SZ", REG_EXPAND_SZ, "%COMFIND%\\comserver.dll");
    file_is("REG_EXPAND_SZ in quotes", REG_EXPAND_SZ, "\"%COMFIND%\\comserver.dll\"");
    file_is("REG_EXPAND_SZ, no variable", REG_EXPAND_SZ, "%COMFINDNOT%\\comserver.dll");
    file_is("REG_SZ with a variable", REG_SZ, "%COMFIND%\\comserver.dll");

    server_path(path, "comserver.dll");
    file_is("empty", REG_SZ, "");
    file_is("REG_MULTI_SZ", REG_MULTI_SZ, path);
    file_is("REG_BINARY", REG_BINARY, path);
    file_is("REG_DWORD", REG_DWORD, "abc");

    file_is("no such name", REG_SZ, "comnosuch.dll");
    server_path(path, "comnosuch.dll");
    file_is("no such file", REG_SZ, path);
    server_path(path, "comnosuch\\comserver.dll");
    file_is("no such folder", REG_SZ, path);
    server_path(path, "comtext.dll");
    f = CreateFileA(path, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    WriteFile(f, "This is no image.", 17, &n, NULL);
    CloseHandle(f);
    file_is("a text file", REG_SZ, path);
    DeleteFileA(path);
    server_path(path, "comnone.dll");
    file_is("no DllGetClassObject", REG_SZ, path);

    server_remove(&CLSID_Plain);
    once("no key");
    server_value(&CLSID_Plain, "", NULL, REG_SZ, "A class");
    once("a key only");
    server_value(&CLSID_Plain, "\\InprocServer32", "ThreadingModel", REG_SZ, "Both");
    once("a model only");
    server_path(path, "comserver.dll");
    server_remove(&CLSID_Plain);
    server_value(&CLSID_Plain, "\\InprocHandler32", NULL, REG_SZ, path);
    make("a handler as server", &CLSID_Plain, CLSCTX_INPROC_SERVER);
    make("a handler", &CLSID_Plain, CLSCTX_INPROC_HANDLER);
    make("a handler as either", &CLSID_Plain, CLSCTX_INPROC);
    CoFreeUnusedLibrariesEx(0, 0);
    server_register(&CLSID_Plain, "comserver.dll", "Both");
    server_value(&CLSID_Plain, "\\InprocServer32", "ThreadingModel", REG_EXPAND_SZ, "Both");
    once("the model as REG_EXPAND_SZ");
    server_value(&CLSID_Plain, "\\InprocServer32", "ThreadingModel", REG_DWORD, "abc");
    once("the model as REG_DWORD");
}

/* ------------------------------------------------------------- models ---- */

static const char *place;
static GUID copy = SERVER_CLSID(PLAIN); /* a class for each time */
#define COPIES 100

static void all_models(void)
{
    static const char *const names[] = { NULL, "", "Apartment", "Both", "Free", "Neutral", "Single", "apartment", "BOTH", " Free ", "Apartments", "Main", "Both,Free" };
    int i;
    for (i = 0; i < 13; i++) {
        char what[60];
        copy.Data2++;
        server_register(&copy, "comserver.dll", names[i]);
        sprintf(what, "%s, %s%s%s", place, names[i] ? "\"" : "", names[i] ? names[i] : "no model", names[i] ? "\"" : "");
        /* The object would be in another apartment: nobody gets a pointer to
           it, as nobody can carry an ICounter over. */
        make(what, &copy, CLSCTX_INPROC_SERVER);
        server_remove(&copy);
    }
}

static DWORD WINAPI thread(void *how)
{
    if (how)
        CoInitializeEx(NULL, how == (void *)1 ? COINIT_APARTMENTTHREADED : COINIT_MULTITHREADED);
    all_models();
    if (how)
        CoUninitialize();
    return 0;
}

/* Runs `all_models` on a thread: 0 no CoInitialize, 1 STA, 2 MTA. This
   thread serves its messages, as an STA has to. */
static void on_thread(const char *where, int how)
{
    HANDLE t;
    MSG m;
    place = where;
    t = CreateThread(NULL, 0, thread, (void *)(INT_PTR)how, 0, NULL);
    while (MsgWaitForMultipleObjects(1, &t, FALSE, INFINITE, QS_ALLINPUT) == WAIT_OBJECT_0 + 1)
        while (PeekMessageA(&m, NULL, 0, 0, PM_REMOVE))
            DispatchMessageA(&m);
    CloseHandle(t);
}

/* ------------------------------------------------ classes in use, TreatAs */

static void loaded(void)
{
    server_register(&CLSID_Plain, "comserver.dll", "Both");
    make("registered", &CLSID_Plain, CLSCTX_INPROC_SERVER);
    server_register(&CLSID_Plain, "comnosuch.dll", "Both");
    make("another DLL", &CLSID_Plain, CLSCTX_INPROC_SERVER);
    server_register(&CLSID_Plain, "comserver.dll", "Free");
    make("another model", &CLSID_Plain, CLSCTX_INPROC_SERVER);
    server_register(&CLSID_Plain, "comserver.dll", "Nonsense");
    make("a wrong model", &CLSID_Plain, CLSCTX_INPROC_SERVER);
    server_remove(&CLSID_Plain);
    make("removed", &CLSID_Plain, CLSCTX_INPROC_SERVER);
    make("another class of the DLL", &CLSID_Spare, CLSCTX_INPROC_SERVER);
    CoFreeUnusedLibrariesEx(0, 0);
    make("removed and unloaded", &CLSID_Plain, CLSCTX_INPROC_SERVER);
}

static void stands_in(const char *what)
{
    CLSID other;
    HRESULT hr = CoGetTreatAsClass(&CLSID_Plain, &other);
    printf("%s: %08lX, %s\n", what, (unsigned long)hr, IsEqualGUID(&other, &CLSID_Plain) ? "itself" : IsEqualGUID(&other, &CLSID_Spare) ? "Spare" : IsEqualGUID(&other, &CLSID_Aggregate) ? "Aggregate" : "another");
    make("  an object", &CLSID_Plain, CLSCTX_INPROC_SERVER);
    CoFreeUnusedLibrariesEx(0, 0);
}

#define PLAIN_TEXT "{5C0F1E70-0B5D-4E0A-9A3C-4F704F530800}"
#define AGGREGATE_TEXT "{5C0F1E70-0B5D-4E0A-9A3C-4F704F530801}"
#define SPARE_TEXT "{5c0f1e70-0b5d-4e0a-9a3c-4f704f530809}"

static void treat_as(void)
{
    HRESULT hr;
    stands_in("no key");
    server_value(&CLSID_Plain, "\\TreatAs", NULL, REG_SZ, SPARE_TEXT);
    stands_in("a class that is not there");
    server_register(&CLSID_Spare, "comserver.dll", "Both");
    stands_in("a class");
    server_register(&CLSID_Plain, "comserver.dll", "Both");
    stands_in("a class, though it has a server");
    server_value(&CLSID_Spare, "\\TreatAs", NULL, REG_SZ, AGGREGATE_TEXT);
    server_register(&CLSID_Aggregate, "comserver.dll", "Both");
    stands_in("a class with another");
    server_value(&CLSID_Spare, "\\TreatAs", NULL, REG_SZ, PLAIN_TEXT);
    stands_in("a circle");
    server_value(&CLSID_Plain, "\\TreatAs", NULL, REG_SZ, PLAIN_TEXT);
    stands_in("itself");
    server_value(&CLSID_Plain, "\\TreatAs", NULL, REG_SZ, "nonsense");
    stands_in("no GUID");
    hr = CoGetTreatAsClass(&CLSID_Plain, NULL);
    printf("CoGetTreatAsClass without a place: %08lX\n", (unsigned long)hr);
    /* It writes the machine's classes, and these are the user's. */
    server_remove_all();
    hr = CoTreatAsClass(&CLSID_Plain, &CLSID_Spare);
    printf("CoTreatAsClass, no class: %08lX\n", (unsigned long)hr);
    server_register(&CLSID_Plain, "comserver.dll", "Both");
    hr = CoTreatAsClass(&CLSID_Plain, &CLSID_Spare);
    printf("CoTreatAsClass: %08lX\n", (unsigned long)hr);
    hr = CoTreatAsClass(&CLSID_Plain, &CLSID_Plain);
    printf("CoTreatAsClass, itself: %08lX\n", (unsigned long)hr);
    stands_in("after that");
}

int main(void)
{
    int i;
    setvbuf(stdout, NULL, _IONBF, 0);
    server_remove_all();
    for (i = 0; i < COPIES; i++) {
        copy.Data2++;
        server_remove(&copy);
    }
    copy.Data2 -= COPIES;
    CoInitialize(NULL);
    files();
    /* From here on the server is silent, and stays: where it is loaded
       and called for nothing differs. */
    server_hold("comserver.dll", 0);
    server_remove_all();
    loaded();
    server_remove_all();
    treat_as();
    server_remove_all();
    place = "main STA";
    all_models();
    on_thread("another STA", 1);
    on_thread("MTA", 2);
    CoUninitialize();
    CoInitializeEx(NULL, COINIT_MULTITHREADED);
    /* (Windows itself makes a main STA when a class needs one.) */
    on_thread("the only STA", 1);
    on_thread("no CoInitialize", 0);
    place = "MTA of the main thread";
    all_models();
    CoUninitialize();
    return 0;
}
