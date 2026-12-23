/* What COM keeps for calls between apartments, where there are none: the
   process's security, the blankets of objects that are no proxies, call
   contexts, cancelling, message filters. */
// libs: ole32 uuid
#include "helpers/comobj.h"

static struct object thing = { { &object_table }, 1, NULL, NULL, NULL, "thing", 0 };

/* CoInitializeSecurity in a process that has not said anything yet. */
static HRESULT security(void *descriptor, LONG count, SOLE_AUTHENTICATION_SERVICE *services, DWORD authentication, DWORD impersonation, void *list, DWORD capabilities)
{
    HRESULT hr;
    CoInitialize(NULL);
    hr = CoInitializeSecurity(descriptor, count, services, NULL, authentication, impersonation, list, capabilities, NULL);
    CoUninitialize();
    return hr;
}

static void process_security(void)
{
    /* The Administrators group. */
    static struct {
        BYTE revision, count, authority[6];
        DWORD parts[2];
    } group = { 1, 2, { 0, 0, 0, 0, 0, 5 }, { 32, 544 } };
    SECURITY_DESCRIPTOR empty, whole, zero;
    SOLE_AUTHENTICATION_SERVICE service = { RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE, NULL, S_OK };
    DWORD i;
    printf("== CoInitializeSecurity\n");
    TRY(CoInitializeSecurity(NULL, -1, NULL, NULL, 0, 3, NULL, 0, NULL));
    TRY(CoInitializeSecurity(NULL, -1, NULL, NULL, 99, 99, NULL, 0, NULL));
    for (i = 0; i < 9; i++)
        printf("authentication %lu: %08lX\n", (unsigned long)i, (unsigned long)security(NULL, -1, NULL, i, 3, NULL, 0));
    for (i = 0; i < 6; i++)
        printf("impersonation %lu: %08lX\n", (unsigned long)i, (unsigned long)security(NULL, -1, NULL, 0, i, NULL, 0));
    for (i = 0; i < 32; i++)
        printf("%08lX: %08lX%s", 1ul << i, (unsigned long)security(NULL, -1, NULL, 0, 3, NULL, 1u << i), i % 4 == 3 ? "\n" : "  ");
    TRY(security(NULL, 0, NULL, 0, 3, NULL, 0));
    TRY(security(NULL, 1, NULL, 0, 3, NULL, 0));
    TRY(security(NULL, 0, &service, 0, 3, NULL, 0));
    TRY(security(NULL, 1, &service, 0, 3, NULL, 0));
    TRY(security(NULL, -1, &service, 0, 3, NULL, 0));
    ZeroMemory(&zero, sizeof zero);
    ZeroMemory(&empty, sizeof empty);
    empty.Revision = SECURITY_DESCRIPTOR_REVISION;
    empty.Control = SE_DACL_PRESENT;
    whole = empty;
    whole.Owner = whole.Group = &group;
    TRY(security(&zero, -1, NULL, 0, 3, NULL, 0));
    TRY(security(&empty, -1, NULL, 0, 3, NULL, 0));
    TRY(security(&whole, -1, NULL, 0, 3, NULL, 0));
    TRY(security(&whole, -1, NULL, 1, 3, NULL, 0));
    TRY(security(&whole, -1, NULL, 2, 3, NULL, 0));
    TRY(security(NULL, -1, NULL, 99, 99, NULL, EOAC_APPID));
    CoInitialize(NULL);
    TRY(CoInitializeSecurity(NULL, -1, NULL, NULL, 99, 3, NULL, 0, NULL));
    TRY(CoInitializeSecurity(NULL, -1, NULL, NULL, 0, 3, NULL, 0, NULL));
    TRY(CoInitializeSecurity(NULL, -1, NULL, NULL, 0, 3, NULL, 0, NULL));
    TRY(CoInitializeSecurity(NULL, -1, NULL, NULL, 99, 3, NULL, 0, NULL));
    CoUninitialize();
}

static void blankets(const char *when)
{
    IUnknown *o = &thing.face, *copy = (IUnknown *)JUNK;
    DWORD a = 9, b = 9, level = 9, imp = 9, caps = 9;
    OLECHAR *name = (OLECHAR *)JUNK;
    RPC_AUTH_IDENTITY_HANDLE who = JUNK;
    RPC_AUTHZ_HANDLE rights = JUNK;
    void *call = JUNK;
    printf("== no proxy and no call, %s\n", when);
    TRY(CoQueryProxyBlanket(o, &a, &b, &name, &level, &imp, &who, &caps));
    printf("  %lu %lu %s %lu %lu %s %lu\n", (unsigned long)a, (unsigned long)b, place(name), (unsigned long)level, (unsigned long)imp, place(who), (unsigned long)caps);
    TRY(CoQueryProxyBlanket(NULL, &a, NULL, NULL, NULL, NULL, NULL, NULL));
    TRY(CoSetProxyBlanket(o, 10, 0, NULL, 3, 3, NULL, 0));
    TRY(CoSetProxyBlanket(NULL, 10, 0, NULL, 3, 3, NULL, 0));
    TRY(CoCopyProxy(o, &copy));
    printf("  %s\n", place(copy));
    TRY(CoCopyProxy(NULL, &copy));
    printf("  %s\n", place(copy));
    TRY(CoCopyProxy(o, NULL));
    TRY(CoQueryClientBlanket(&a, &b, &name, &level, &imp, &rights, &caps));
    printf("  %lu %lu %s %lu %lu %s %lu\n", (unsigned long)a, (unsigned long)b, place(name), (unsigned long)level, (unsigned long)imp, place(rights), (unsigned long)caps);
    TRY(CoImpersonateClient());
    TRY(CoRevertToSelf());
    TRY(CoGetCallContext(&IID_IServerSecurity, &call));
    printf("  %s\n", place(call));
    printf("references %ld\n", (long)thing.refs);
}

static void switched(void)
{
    IUnknown *old = (IUnknown *)JUNK;
    void *security = JUNK;
    printf("== CoSwitchCallContext\n");
    TRY(CoSwitchCallContext(&thing.face, &old));
    printf("  %s, references %ld\n", place(old), (long)thing.refs);
    TRY(CoGetCallContext(&IID_IUnknown, (void **)&old));
    printf("  %s, references %ld\n", old == &thing.face ? "the object" : place(old), (long)thing.refs);
    if (old == &thing.face)
        IUnknown_Release(old);
    TRY(CoGetCallContext(&IID_IServerSecurity, &security));
    printf("  %s\n", place(security));
    TRY(CoImpersonateClient());
    TRY(CoRevertToSelf());
    TRY(CoSwitchCallContext(NULL, &old));
    printf("  %s, references %ld\n", old == &thing.face ? "the object" : place(old), (long)thing.refs);
}

static void cancelling(void)
{
    void *cancel = JUNK;
    printf("== cancelling\n");
    TRY(CoTestCancel());
    TRY(CoGetCancelObject(0, &IID_ICancelMethodCalls, &cancel));
    printf("  %s\n", place(cancel));
    TRY(CoCancelCall(0, 0));
    TRY(CoDisableCallCancellation(NULL));
    TRY(CoEnableCallCancellation(JUNK));
    TRY(CoEnableCallCancellation(NULL));
    TRY(CoCancelCall(0, 0));
    TRY(CoEnableCallCancellation(NULL));
    TRY(CoDisableCallCancellation(JUNK));
    TRY(CoDisableCallCancellation(NULL));
    TRY(CoDisableCallCancellation(NULL));
    TRY(CoDisableCallCancellation(NULL));
    TRY(CoSetCancelObject(NULL));
    TRY(CoSetCancelObject(&thing.face));
    printf("  references %ld\n", (long)thing.refs);
    thing.also = &IID_ICancelMethodCalls;
    TRY(CoSetCancelObject(&thing.face));
    printf("  references %ld\n", (long)thing.refs);
    TRY(CoGetCancelObject(0, &IID_ICancelMethodCalls, &cancel));
    printf("  %s, references %ld\n", cancel == &thing ? "the object" : place(cancel), (long)thing.refs);
    if (cancel == &thing)
        IUnknown_Release(&thing.face);
    TRY(CoSetCancelObject(NULL));
    printf("  references %ld\n", (long)thing.refs);
    thing.also = NULL;
}

static DWORD WINAPI filter_in_mta(void *arg)
{
    IMessageFilter *old = (IMessageFilter *)JUNK;
    (void)arg;
    CoInitializeEx(NULL, COINIT_MULTITHREADED);
    TRY(CoRegisterMessageFilter((IMessageFilter *)&thing, &old));
    printf("  %s\n", place(old));
    CoUninitialize();
    return 0;
}

static DWORD WINAPI filter_and_exit(void *arg)
{
    (void)arg;
    CoInitialize(NULL);
    TRY(CoRegisterMessageFilter((IMessageFilter *)&thing, NULL));
    printf("  references %ld, the thread ends\n", (long)thing.refs);
    return 0;
}

static void filters(void)
{
    static struct object other = { { &object_table }, 1, NULL, NULL, NULL, "other", 0 };
    IMessageFilter *old = (IMessageFilter *)JUNK;
    printf("== CoRegisterMessageFilter\n");
    on_thread(filter_in_mta, NULL);
    CoInitialize(NULL);
    TRY(CoRegisterMessageFilter(NULL, &old));
    printf("  %s\n", place(old));
    TRY(CoRegisterMessageFilter((IMessageFilter *)&thing, &old));
    printf("  %s, references %ld\n", place(old), (long)thing.refs);
    TRY(CoRegisterMessageFilter((IMessageFilter *)&other, &old));
    printf("  %s, references %ld and %ld\n", (void *)old == &thing ? "the first" : place(old), (long)thing.refs, (long)other.refs);
    IUnknown_Release(&thing.face);
    TRY(CoRegisterMessageFilter((IMessageFilter *)&thing, NULL));
    printf("  references %ld and %ld\n", (long)thing.refs, (long)other.refs);
    CoUninitialize();
    printf("after CoUninitialize: references %ld\n", (long)thing.refs);
    on_thread(filter_and_exit, NULL);
    printf("then: references %ld\n", (long)thing.refs);
}

int main(void)
{
    DWORD thread = 9;
    setvbuf(stdout, NULL, _IONBF, 0);
    process_security();
    blankets("outside COM");
    CoInitialize(NULL);
    blankets("in an STA");
    switched();
    cancelling();
    TRY(CoGetCallerTID(&thread));
    printf("  %lu\n", (unsigned long)thread);
    TRY(CoGetCallerTID(NULL));
    CoUninitialize();
    filters();
    return 0;
}
