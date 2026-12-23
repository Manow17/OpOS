/* Apartments: who is in which, how a thread gets in and out, who hears of
   it (IInitializeSpy), and the context objects. */
// libs: ole32 uuid
#include "helpers/comobj.h"
#include <ctxtcall.h>

static HANDLE ready, go_on;

static void where(const char *when)
{
    APTTYPE type = (APTTYPE)-9;
    APTTYPEQUALIFIER how = (APTTYPEQUALIFIER)-9;
    HRESULT hr = CoGetApartmentType(&type, &how);
    printf("  %s: %08lX, type %d, qualifier %d\n", when, (unsigned long)hr, (int)type, (int)how);
}

static DWORD WINAPI look(void *when)
{
    where((const char *)when);
    return 0;
}

/* Enters with the given flags; leaves only if `leaves`. */
struct visit {
    DWORD flags;
    int leaves;
};

static DWORD WINAPI visit(void *arg)
{
    const struct visit *v = (const struct visit *)arg;
    HRESULT hr = CoInitializeEx(NULL, v->flags);
    printf("  a thread enters with %lu: %08lX\n", (unsigned long)v->flags, (unsigned long)hr);
    where("there");
    if (v->leaves)
        CoUninitialize();
    return 0;
}

static struct visit STA = { COINIT_APARTMENTTHREADED, 1 }, MTA = { COINIT_MULTITHREADED, 1 }, STA_STAYS = { COINIT_APARTMENTTHREADED, 0 }, MTA_STAYS = { COINIT_MULTITHREADED, 0 };

static DWORD WINAPI implicit(void *arg)
{
    (void)arg;
    where("a thread beside the MTA");
    TRY(CoInitializeEx(NULL, COINIT_APARTMENTTHREADED));
    where("in an STA");
    CoUninitialize();
    where("out again");
    TRY(CoInitializeEx(NULL, COINIT_MULTITHREADED));
    where("in the MTA");
    CoUninitialize();
    return 0;
}

static DWORD WINAPI hold(void *flags)
{
    CoInitializeEx(NULL, (DWORD)(DWORD_PTR)flags);
    where("the holder");
    SetEvent(ready);
    WaitForSingleObject(go_on, INFINITE);
    where("the holder, later");
    CoUninitialize();
    return 0;
}

static HANDLE start_holder(DWORD flags)
{
    HANDLE t = CreateThread(NULL, 0, hold, (void *)(DWORD_PTR)flags, 0, NULL);
    WaitForSingleObject(ready, INFINITE);
    return t;
}

static void end_holder(HANDLE t)
{
    SetEvent(go_on);
    WaitForSingleObject(t, INFINITE);
    CloseHandle(t);
}

static void entering(void)
{
    APTTYPE type;
    APTTYPEQUALIFIER how;
    DWORD f;
    int i;
    printf("== entering\n");
    where("before");
    TRY(CoGetApartmentType(NULL, NULL));
    TRY(CoGetApartmentType(&type, NULL));
    TRY(CoGetApartmentType(NULL, &how));
    CoUninitialize();
    TRY(CoInitializeEx(&type, COINIT_APARTMENTTHREADED));
    TRY(CoInitialize(&type));
    where("refused");
    for (f = 0; f < 34; f++) {
        HRESULT hr = CoInitializeEx(NULL, f);
        printf("%lu: %08lX%s", (unsigned long)f, (unsigned long)hr, f % 6 == 5 || f == 33 ? "\n" : "  ");
        if (SUCCEEDED(hr))
            CoUninitialize();
    }
    TRY(CoInitializeEx(NULL, 0x80000002));
    TRY(CoInitializeEx(NULL, COINIT_APARTMENTTHREADED));
    where("an STA");
    TRY(CoInitializeEx(NULL, COINIT_MULTITHREADED));
    TRY(CoInitialize(NULL));
    TRY(CoInitializeEx(NULL, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE));
    TRY(CoInitializeEx(NULL, COINIT_DISABLE_OLE1DDE));
    for (i = 0; i < 4; i++) {
        CoUninitialize();
        where("one less");
    }
    TRY(CoInitializeEx(NULL, COINIT_MULTITHREADED));
    where("the MTA");
    TRY(CoInitializeEx(NULL, COINIT_APARTMENTTHREADED));
    TRY(CoInitializeEx(NULL, COINIT_MULTITHREADED | COINIT_SPEED_OVER_MEMORY));
    CoUninitialize();
    where("one less");
    on_thread(implicit, NULL);
    CoUninitialize();
    where("out");
    on_thread(look, "a thread now");
}

static void main_apartment(void)
{
    HANDLE t;
    printf("== the main STA\n");
    CoInitialize(NULL);
    where("the first");
    on_thread(look, "a thread that did not enter");
    on_thread(visit, &STA);
    on_thread(visit, &MTA);
    on_thread(visit, &MTA_STAYS);
    on_thread(look, "after a thread that did not leave");
    CoUninitialize();
    on_thread(visit, &STA_STAYS);
    on_thread(visit, &STA);
    CoInitialize(NULL);
    where("after a main thread that did not leave");
    CoUninitialize();
    t = start_holder(COINIT_APARTMENTTHREADED);
    CoInitialize(NULL);
    where("the second");
    end_holder(t);
    where("the second, alone");
    on_thread(visit, &STA);
    CoUninitialize();
    CoInitialize(NULL);
    where("again");
    CoUninitialize();
    t = start_holder(COINIT_MULTITHREADED);
    where("beside the MTA");
    end_holder(t);
    where("without it");
}

static void held(void)
{
    CO_MTA_USAGE_COOKIE a = 0, b = 0;
    printf("== the MTA held from outside\n");
    TRY(CoIncrementMTAUsage(&a));
    printf("  %s\n", place(a));
    where("held");
    TRY(CoIncrementMTAUsage(&b));
    printf("  %s cookie\n", a == b ? "the same" : "another");
    on_thread(visit, &STA);
    on_thread(visit, &MTA);
    TRY(CoDecrementMTAUsage(a));
    where("held once");
    TRY(CoDecrementMTAUsage(b));
    where("let go");
}

static DWORD WINAPI ole(void *arg)
{
    (void)arg;
    printf("== OleInitialize\n");
    TRY(OleInitialize(JUNK));
    TRY(OleInitialize(NULL));
    TRY(OleInitialize(NULL));
    where("twice");
    OleUninitialize();
    where("once");
    OleUninitialize();
    where("out");
    OleUninitialize();
    TRY(CoInitialize(NULL));
    TRY(OleInitialize(NULL));
    OleUninitialize();
    OleUninitialize();
    where("one OleUninitialize too many");
    CoUninitialize();
    where("out");
    TRY(CoInitializeEx(NULL, COINIT_MULTITHREADED));
    TRY(OleInitialize(NULL));
    OleUninitialize();
    where("still in the MTA");
    CoUninitialize();
    where("out");
    TRY(OleInitialize(NULL));
    return 0;
}

/* ------------------------------------------------------------ spies ---- */

struct spy {
    IInitializeSpy face;
    LONG refs;
    int number;
    ULARGE_INTEGER cookie;
};

/* What a spy's PreInitialize revokes, and what PostInitialize answers. */
static struct spy *to_revoke;
static HRESULT answer = S_OK;

static HRESULT STDMETHODCALLTYPE spy_query(IInitializeSpy *this_, REFIID iid, void **out)
{
    int known = IsEqualGUID(iid, &IID_IUnknown) || IsEqualGUID(iid, &IID_IInitializeSpy);
    if (known)
        ((struct spy *)this_)->refs++;
    *out = known ? this_ : NULL;
    return known ? S_OK : E_NOINTERFACE;
}

static ULONG STDMETHODCALLTYPE spy_add_ref(IInitializeSpy *this_)
{
    return ++((struct spy *)this_)->refs;
}

static ULONG STDMETHODCALLTYPE spy_release(IInitializeSpy *this_)
{
    struct spy *s = (struct spy *)this_;
    if (--s->refs == 0)
        printf("    %d is let go\n", s->number);
    return s->refs;
}

static HRESULT STDMETHODCALLTYPE spy_pre_init(IInitializeSpy *this_, DWORD flags, DWORD entered)
{
    printf("    %d: before CoInitializeEx %lu, entered %lu times\n", ((struct spy *)this_)->number, (unsigned long)flags, (unsigned long)entered);
    if (to_revoke) {
        struct spy *s = to_revoke;
        to_revoke = NULL;
        TRY(CoRevokeInitializeSpy(s->cookie));
    }
    return S_OK;
}

static HRESULT STDMETHODCALLTYPE spy_post_init(IInitializeSpy *this_, HRESULT hr, DWORD flags, DWORD entered)
{
    printf("    %d: after CoInitializeEx %lu: %08lX, entered %lu times\n", ((struct spy *)this_)->number, (unsigned long)flags, (unsigned long)hr, (unsigned long)entered);
    return answer != S_OK ? answer : hr;
}

static HRESULT STDMETHODCALLTYPE spy_pre_uninit(IInitializeSpy *this_, DWORD entered)
{
    printf("    %d: before CoUninitialize, entered %lu times\n", ((struct spy *)this_)->number, (unsigned long)entered);
    return S_OK;
}

static HRESULT STDMETHODCALLTYPE spy_post_uninit(IInitializeSpy *this_, DWORD entered)
{
    printf("    %d: after CoUninitialize, entered %lu times\n", ((struct spy *)this_)->number, (unsigned long)entered);
    return S_OK;
}

static IInitializeSpyVtbl spy_table = { spy_query, spy_add_ref, spy_release, spy_pre_init, spy_post_init, spy_pre_uninit, spy_post_uninit };
static struct spy spies[3] = { { { &spy_table }, 0, 0, { { 0 } } }, { { &spy_table }, 0, 1, { { 0 } } }, { { &spy_table }, 0, 2, { { 0 } } } };

static DWORD WINAPI revoke_there(void *arg)
{
    (void)arg;
    TRY(CoRevokeInitializeSpy(spies[0].cookie));
    return 0;
}

static DWORD WINAPI spied(void *arg)
{
    struct object plain = { { &object_table }, 1, NULL, NULL, NULL, "plain", 0 };
    ULARGE_INTEGER none;
    int i;
    (void)arg;
    printf("== spies\n");
    none.QuadPart = 0;
    TRY(CoRegisterInitializeSpy(NULL, &none));
    TRY(CoRegisterInitializeSpy(&spies[0].face, NULL));
    TRY(CoRegisterInitializeSpy((IInitializeSpy *)&plain.face, &none));
    TRY(CoRevokeInitializeSpy(none));
    for (i = 0; i < 3; i++) {
        HRESULT hr = CoRegisterInitializeSpy(&spies[i].face, &spies[i].cookie);
        printf("spy %d: %08lX, %ld references, cookie %s and %lu\n", i, (unsigned long)hr, (long)spies[i].refs, spies[i].cookie.HighPart == GetCurrentThreadId() ? "of this thread" : "?", (unsigned long)spies[i].cookie.LowPart);
    }
    on_thread(revoke_there, NULL);
    CoUninitialize();
    TRY(CoInitializeEx(JUNK, COINIT_APARTMENTTHREADED));
    TRY(CoInitializeEx(NULL, 1));
    to_revoke = &spies[1];
    TRY(CoInitializeEx(NULL, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE));
    TRY(CoRevokeInitializeSpy(spies[1].cookie));
    TRY(CoInitializeEx(NULL, COINIT_MULTITHREADED));
    answer = E_ABORT;
    TRY(CoInitialize(NULL));
    answer = S_OK;
    CoUninitialize();
    where("the spy said E_ABORT and yet");
    printf("the thread ends\n");
    return 0;
}

/* --------------------------------------------------------- contexts ---- */

static IUnknown *sta_context, *mta_context;

static HRESULT __stdcall inside(ComCallData *d)
{
    where("in the callback");
    printf("  %lu, %lu, %s\n", (unsigned long)d->dwDispid, (unsigned long)d->dwReserved, d->pUserDefined == JUNK ? "the pointer" : "?");
    return 0x80041234;
}

static void call_in(const char *whose, IUnknown *context)
{
    IContextCallback *c = NULL;
    ComCallData d = { 3, 4, JUNK };
    HRESULT hr = IUnknown_QueryInterface(context, &IID_IContextCallback, (void **)&c);
    printf("a call in %s: %08lX\n", whose, (unsigned long)hr);
    if (FAILED(hr))
        return;
    TRY(c->lpVtbl->ContextCallback(c, inside, &d, &IID_IContextCallback, 5, NULL));
    TRY(c->lpVtbl->ContextCallback(c, NULL, &d, &IID_IContextCallback, 5, NULL));
    c->lpVtbl->Release(c);
}

static void threading_info(IUnknown *context)
{
    IComThreadingInfo *info = NULL;
    APTTYPE apartment = (APTTYPE)9;
    THDTYPE thread = (THDTYPE)9;
    GUID its, ours;
    HRESULT hr = IUnknown_QueryInterface(context, &IID_IComThreadingInfo, (void **)&info);
    printf("IComThreadingInfo: %08lX\n", (unsigned long)hr);
    if (FAILED(hr))
        return;
    TRY(info->lpVtbl->GetCurrentApartmentType(info, &apartment));
    TRY(info->lpVtbl->GetCurrentThreadType(info, &thread));
    printf("  apartment %d, thread %d\n", (int)apartment, (int)thread);
    TRY(info->lpVtbl->GetCurrentLogicalThreadId(info, &its));
    TRY(CoGetCurrentLogicalThreadId(&ours));
    printf("  the logical thread is %s\n", IsEqualGUID(&its, &ours) ? "the same" : "another");
    TRY(info->lpVtbl->GetCurrentApartmentType(info, NULL));
    TRY(info->lpVtbl->GetCurrentThreadType(info, NULL));
    TRY(info->lpVtbl->GetCurrentLogicalThreadId(info, NULL));
    info->lpVtbl->Release(info);
}

static void faces(IUnknown *context)
{
    static const struct {
        const char *name;
        GUID iid;
    } known[] = {
        { "IObjContext", { 0x1C6, 0, 0, { 0xC0, 0, 0, 0, 0, 0, 0, 0x46 } } },
        { "IContext", { 0x1C0, 0, 0, { 0xC0, 0, 0, 0, 0, 0, 0, 0x46 } } },
        { "IContextCallback", { 0x1DA, 0, 0, { 0xC0, 0, 0, 0, 0, 0, 0, 0x46 } } },
        { "IComThreadingInfo", { 0x1CE, 0, 0, { 0xC0, 0, 0, 0, 0, 0, 0, 0x46 } } },
        { "IMarshal", { 0x3, 0, 0, { 0xC0, 0, 0, 0, 0, 0, 0, 0x46 } } },
        { "IStream", { 0xC, 0, 0, { 0xC0, 0, 0, 0, 0, 0, 0, 0x46 } } },
    };
    int i;
    for (i = 0; i < (int)(sizeof known / sizeof *known); i++) {
        IUnknown *face = (IUnknown *)JUNK;
        HRESULT hr = IUnknown_QueryInterface(context, &known[i].iid, (void **)&face);
        printf("  %s: %08lX, %s\n", known[i].name, (unsigned long)hr, face == context ? "the same pointer" : face ? "another pointer" : "NULL");
        if (face)
            IUnknown_Release(face);
    }
}

static void defaults(const char *when)
{
    static const APTTYPE types[] = { APTTYPE_CURRENT, APTTYPE_STA, APTTYPE_MTA, APTTYPE_MAINSTA, (APTTYPE)4 };
    int i;
    printf("CoGetDefaultContext %s\n", when);
    for (i = 0; i < 5; i++) {
        IUnknown *c = (IUnknown *)JUNK;
        HRESULT hr = CoGetDefaultContext(types[i], &IID_IUnknown, (void **)&c);
        printf("  %d: %08lX, %s\n", (int)types[i], (unsigned long)hr, c == NULL ? "NULL" : c == sta_context ? "the STA's" : c == mta_context ? "the MTA's" : "another");
        if (SUCCEEDED(hr))
            IUnknown_Release(c);
    }
}

static DWORD WINAPI in_mta(void *enters)
{
    IUnknown *context = NULL;
    ULONG_PTR token = 0;
    HRESULT hr;
    if (enters)
        CoInitializeEx(NULL, COINIT_MULTITHREADED);
    hr = CoGetObjectContext(&IID_IUnknown, (void **)&context);
    printf("a thread %s the MTA: %08lX\n", enters ? "in" : "beside", (unsigned long)hr);
    TRY(CoGetContextToken(&token));
    printf("  %s\n", context == mta_context && token == (ULONG_PTR)context ? "the MTA's context" : "another context");
    if (context)
        IUnknown_Release(context);
    if (enters)
        CoUninitialize();
    return 0;
}

static DWORD WINAPI hold_mta(void *arg)
{
    ULONG_PTR token = 0;
    (void)arg;
    CoInitializeEx(NULL, COINIT_MULTITHREADED);
    TRY(CoGetObjectContext(&IID_IUnknown, (void **)&mta_context));
    TRY(CoGetContextToken(&token));
    printf("  the token is %s\n", token == (ULONG_PTR)mta_context ? "the object" : "something else");
    threading_info(mta_context);
    call_in("the MTA from there", mta_context);
    SetEvent(ready);
    WaitForSingleObject(go_on, INFINITE);
    CoUninitialize();
    return 0;
}

static void contexts(void)
{
    ULONG_PTR token = 5;
    GUID id;
    IUnknown *none = (IUnknown *)JUNK;
    HANDLE t;
    printf("== contexts\n");
    TRY(CoGetContextToken(&token));
    printf("  %s\n", token == 5 ? "untouched" : "set");
    TRY(CoGetContextToken(NULL));
    TRY(CoGetObjectContext(&IID_IUnknown, (void **)&none));
    printf("  %s\n", place(none));
    TRY(CoGetCurrentLogicalThreadId(&id));
    TRY(CoGetCurrentLogicalThreadId(NULL));
    printf("CoGetCurrentProcess: %s\n", CoGetCurrentProcess() ? "a number" : "0");
    defaults("outside COM");
    CoInitialize(NULL);
    TRY(CoGetObjectContext(&IID_IUnknown, (void **)&sta_context));
    TRY(CoGetContextToken(&token));
    printf("  the token is %s\n", token == (ULONG_PTR)sta_context ? "the object" : "something else");
    faces(sta_context);
    threading_info(sta_context);
    call_in("the own STA", sta_context);
    defaults("in an STA");
    t = CreateThread(NULL, 0, hold_mta, NULL, 0, NULL);
    WaitForSingleObject(ready, INFINITE);
    on_thread(in_mta, JUNK);
    on_thread(in_mta, NULL);
    defaults("beside the MTA");
    call_in("the MTA from an STA", mta_context);
    end_holder(t);
    call_in("an MTA that is gone", mta_context);
    IUnknown_Release(mta_context);
    CoUninitialize();
    call_in("an STA that is gone", sta_context);
    IUnknown_Release(sta_context);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    ready = CreateEventA(NULL, FALSE, FALSE, NULL);
    go_on = CreateEventA(NULL, FALSE, FALSE, NULL);
    entering();
    main_apartment();
    held();
    on_thread(ole, NULL);
    where("after a thread that did not leave OLE");
    on_thread(spied, NULL);
    contexts();
    return 0;
}
