/* A thread enters the MTA while the last other one is just leaving it, in
   the Release of an object that goes with it: what the new one registers is
   its own and must stay. (Windows lets it in when the other has all but
   left, so who waited for whom is not printed, nor whether security was
   still the old MTA's.) */
// libs: ole32 uuid
#include "helpers/comobj.h"

NAMED(CLSID_TABLE, 0x00000323, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46);
NAMED(IID_TABLE, 0x00000146, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46);
NAMED(CLSID_MINE, 0x6F70A003, 0x70F0, 0x4C1D, 0x9A, 0x11, 0x4F, 0x70, 0x4F, 0x53, 0x00, 0x08);

static struct object slow = { { NULL }, 1, NULL, NULL, NULL, "slow", 0 };
static struct object mine = { { &object_table }, 1, NULL, NULL, NULL, "mine", 0 };
static HANDLE leaving, entered, left;
static LONG waits;

static ULONG STDMETHODCALLTYPE slow_release(IUnknown *this_)
{
    if (InterlockedExchange(&waits, 0)) {
        SetEvent(leaving);
        WaitForSingleObject(entered, 500);
    }
    return object_release(this_);
}

static IUnknownVtbl slow_table = { object_query, object_add_ref, slow_release };

static DWORD WINAPI enter(void *arg)
{
    DWORD cookie = 0;
    IUnknown *u = NULL;
    HRESULT came, registered;
    (void)arg;
    WaitForSingleObject(leaving, INFINITE);
    came = CoInitializeEx(NULL, COINIT_MULTITHREADED);
    registered = CoRegisterClassObject(&CLSID_MINE, &mine.face, CLSCTX_INPROC_SERVER, REGCLS_MULTIPLEUSE, &cookie);
    CoInitializeSecurity(NULL, -1, NULL, NULL, RPC_C_AUTHN_LEVEL_NONE, RPC_C_IMP_LEVEL_IMPERSONATE, NULL, EOAC_NONE, NULL);
    SetEvent(entered);
    WaitForSingleObject(left, INFINITE);
    printf("  entered %08lX, registered %08lX\n", (unsigned long)came, (unsigned long)registered);
    TRY(CoGetClassObject(&CLSID_MINE, CLSCTX_INPROC_SERVER, NULL, &ID_OWN, (void **)&u));
    printf("  %s\n", u == &mine.face ? "the object" : place(u));
    TRY(CoInitializeSecurity(NULL, -1, NULL, NULL, RPC_C_AUTHN_LEVEL_NONE, RPC_C_IMP_LEVEL_IMPERSONATE, NULL, EOAC_NONE, NULL));
    TRY(CoRevokeClassObject(cookie));
    CoUninitialize();
    return 0;
}

static void leave(const char *how, int usage)
{
    IGlobalInterfaceTable *table = NULL;
    CO_MTA_USAGE_COOKIE held = NULL;
    HANDLE t;
    DWORD cookie;
    printf("-- by %s\n", how);
    slow.refs = mine.refs = 1;
    if (usage)
        CoIncrementMTAUsage(&held);
    else
        CoInitializeEx(NULL, COINIT_MULTITHREADED);
    CoCreateInstance(&CLSID_TABLE, NULL, CLSCTX_INPROC_SERVER, &IID_TABLE, (void **)&table);
    IGlobalInterfaceTable_RegisterInterfaceInGlobal(table, &slow.face, &ID_OWN, &cookie);
    ResetEvent(entered);
    t = CreateThread(NULL, 0, enter, NULL, 0, NULL);
    waits = 1;
    if (usage)
        CoDecrementMTAUsage(held);
    else
        CoUninitialize();
    printf("  left, references %ld\n", (long)slow.refs);
    SetEvent(left);
    WaitForSingleObject(t, INFINITE);
    CloseHandle(t);
    printf("  the registered object: references %ld\n", (long)mine.refs);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    slow.face.lpVtbl = &slow_table;
    leaving = CreateEventA(NULL, FALSE, FALSE, NULL);
    entered = CreateEventA(NULL, FALSE, FALSE, NULL);
    left = CreateEventA(NULL, FALSE, FALSE, NULL);
    leave("CoUninitialize", 0);
    leave("CoDecrementMTAUsage", 1);
    return 0;
}
