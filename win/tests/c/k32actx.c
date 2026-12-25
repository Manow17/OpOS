/* Activation contexts: which manifests make one, the stack of active ones,
 * what is asked of one, and what taking the wrong one off does. */
#define _WIN32_WINNT 0x0A00
#define _CRT_SECURE_NO_WARNINGS
#include <windows.h>
#include <stdio.h>
#include <string.h>

#define ROOT "<assembly xmlns='urn:schemas-microsoft-com:asm.v1' manifestVersion='1.0'>"
#define NEEDS(name) ROOT "<dependency><dependentAssembly><assemblyIdentity type='win32' name='" name "' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'/></dependentAssembly></dependency></assembly>"
#define WHOLE ROOT "<assemblyIdentity type='win32' name='k32actx' version='1.2.3.4' processorArchitecture='amd64'/></assembly>"

static const char file[] = "k32actx.manifest";
static DWORD raised;

static LONG CALLBACK handler(EXCEPTION_POINTERS *p)
{
    if (p->ExceptionRecord->ExceptionCode >> 16 != 0xC015 && p->ExceptionRecord->ExceptionCode != 0xC000000D)
        return EXCEPTION_CONTINUE_SEARCH;
    raised = p->ExceptionRecord->ExceptionCode;
    return EXCEPTION_CONTINUE_EXECUTION;
}

static void put(const char *text)
{
    FILE *f = fopen(file, "wb");
    fwrite(text, 1, strlen(text), f);
    fclose(f);
}

static HANDLE make(const char *what, const ACTCTXA *wanted)
{
    DWORD e;
    HANDLE h;
    SetLastError(0);
    h = CreateActCtxA(wanted);
    e = GetLastError();
    if (h == INVALID_HANDLE_VALUE)
        printf("%s: error %lu\n", what, e);
    else
        printf("%s: made\n", what);
    return h;
}

static void making(void)
{
    ACTCTXA a = { sizeof a, 0, 0, 0, 0, 0, 0, 0, 0 };
    make("no source", &a);
    a.lpSource = "k32none.manifest";
    make("missing", &a);
    a.lpSource = ".";
    make("a folder", &a);
    a.lpSource = file;
    put("");
    make("empty", &a);
    put("this is no manifest at all, only a line of text");
    make("text", &a);
    put(ROOT);
    make("cut", &a);
    put(NEEDS("K32.No.Such"));
    make("needs what is missing", &a);
    put(NEEDS("Microsoft.Windows.Common-Controls"));
    ReleaseActCtx(make("needs the common controls", &a));
    put(WHOLE);
    a.cbSize = 5;
    make("a size too small", &a);
    a.cbSize = sizeof a;
    a.dwFlags = 0x1000;
    make("an unknown flag", &a);
    a.dwFlags = ACTCTX_FLAG_RESOURCE_NAME_VALID;
    a.lpSource = "k32none.dll";
    a.lpResourceName = MAKEINTRESOURCEA(1);
    make("a resource of a missing file", &a);
}

static void active(const char *what, HANDLE first)
{
    HANDLE h = (HANDLE)1;
    BOOL ok = GetCurrentActCtx(&h);
    printf("%s: %d, active %s\n", what, ok, h == NULL ? "none" : h == first ? "the first" : "another");
    ReleaseActCtx(h);
}

static void take_off(const char *what, DWORD flags, ULONG_PTR cookie)
{
    raised = 0;
    DeactivateActCtx(flags, cookie);
    printf("%s: raised %lx\n", what, raised);
}

static DWORD WINAPI thread(void *first)
{
    active("a thread made meanwhile", first);
    return 0;
}

static void on_thread(DWORD (WINAPI *f)(void *), void *with)
{
    HANDLE t = CreateThread(NULL, 0, f, with, 0, NULL);
    WaitForSingleObject(t, INFINITE);
    CloseHandle(t);
}

/* What is left if the program goes on after the exception. */
static DWORD WINAPI wrong_order(void *first)
{
    ULONG_PTR one = 0, two = 0, three = 0; /* `three` stays */
    ActivateActCtx(first, &one);
    ActivateActCtx(NULL, &two);
    ActivateActCtx(NULL, &three);
    take_off("in the wrong order", 0, two);
    active("then", first);
    return 0;
}

static DWORD WINAPI early(void *first)
{
    ULONG_PTR one = 0, two = 0;
    ActivateActCtx(first, &one);
    ActivateActCtx(NULL, &two);
    take_off("early", DEACTIVATE_ACTCTX_FLAG_FORCE_EARLY_DEACTIVATION, one);
    active("then", first);
    return 0;
}

static void stack(HANDLE h)
{
    ULONG_PTR one = 0, two = 0;
    DWORD e;
    BOOL ok;
    active("before", h);
    ok = ActivateActCtx(h, &one);
    printf("activated %d, a cookie %d\n", ok, one != 0);
    active("after", h);
    on_thread(thread, h);
    ok = ActivateActCtx(NULL, &two);
    printf("the empty one %d, another cookie %d\n", ok, two != one);
    active("then", h);
    take_off("the last", 0, two);
    active("then", h);
    take_off("the first", 0, one);
    active("at last", h);
    take_off("no cookie", 0, 0);
    ok = ActivateActCtx(h, NULL);
    e = GetLastError();
    printf("nowhere for the cookie %d, error %lu\n", ok, e);
    on_thread(wrong_order, h);
    on_thread(early, h);
}

static void ask(const char *what, DWORD flags, HANDLE h, ULONG class, SIZE_T size)
{
    static ULONG_PTR out[600];
    SIZE_T needed = 0;
    DWORD e;
    BOOL ok;
    SetLastError(0);
    ok = QueryActCtxW(flags, h, NULL, class, out, size, &needed);
    e = GetLastError();
    printf("%s: %d, error %lu", what, ok, e);
    if (class == ActivationContextBasicInformation && (ok || needed))
        printf(", needed %d", (int)needed);
    if (ok && class == ActivationContextBasicInformation) {
        printf(", itself %d", (HANDLE)out[0] == h);
        if (!(flags & QUERY_ACTCTX_FLAG_NO_ADDREF))
            ReleaseActCtx((HANDLE)out[0]);
    }
    if (ok && class == ActivationContextDetailedInformation) {
        const ACTIVATION_CONTEXT_DETAILED_INFORMATION *d = (void *)out;
        const WCHAR *name = d->lpRootManifestPath ? wcsrchr(d->lpRootManifestPath, L'\\') : NULL;
        printf(", %lu assemblies, kinds %lu %lu %lu", d->ulAssemblyCount, d->ulRootManifestPathType, d->ulRootConfigurationPathType, d->ulAppDirPathType);
        if (name)
            printf(", file %ls, lengths right %d %d, folder ends %lc", name + 1, wcslen(d->lpRootManifestPath) == d->ulRootManifestPathChars,
                wcslen(d->lpAppDirPath) == d->ulAppDirPathChars, d->lpAppDirPath[d->ulAppDirPathChars - 1]);
    }
    printf("\n");
}

static void find(const char *what, ULONG section, void *out)
{
    DWORD e;
    BOOL ok = FindActCtxSectionStringW(0, NULL, section, L"k32none.dll", out);
    e = GetLastError();
    printf("%s: %d, error %lu\n", what, ok, e);
}

int main(void)
{
    ACTCTXA a = { sizeof a, 0, file, 0, 0, 0, 0, 0, 0 };
    ACTCTX_SECTION_KEYED_DATA data;
    HANDLE h;
    memset(&data, 0, sizeof data);
    data.cbSize = sizeof data;
    making();
    AddVectoredExceptionHandler(1, handler);
    h = make("whole", &a);
    stack(h);
    ask("basic", 0, h, ActivationContextBasicInformation, 100);
    ask("basic, not held", QUERY_ACTCTX_FLAG_NO_ADDREF, h, ActivationContextBasicInformation, 100);
    ask("basic, too short", 0, h, ActivationContextBasicInformation, 3);
    ask("basic of the active", QUERY_ACTCTX_FLAG_USE_ACTIVE_ACTCTX, NULL, ActivationContextBasicInformation, 100);
    ask("detailed", 0, h, ActivationContextDetailedInformation, 4000);
    ask("run level", 0, h, RunlevelInformationInActivationContext, 100);
    ask("class 0", 0, h, 0, 100);
    ask("class 77", 0, h, 77, 100);
    ask("no such module", QUERY_ACTCTX_FLAG_ACTCTX_IS_HMODULE, (HANDLE)8, ActivationContextBasicInformation, 100);
    ask("an unknown flag", 0x20, h, ActivationContextBasicInformation, 100);
    find("a DLL", ACTIVATION_CONTEXT_SECTION_DLL_REDIRECTION, &data);
    find("a class", ACTIVATION_CONTEXT_SECTION_WINDOW_CLASS_REDIRECTION, &data);
    find("section 99", 99, &data);
    find("nowhere", ACTIVATION_CONTEXT_SECTION_DLL_REDIRECTION, NULL);
    ReleaseActCtx(h);
    DeleteFileA(file);
    return 0;
}
