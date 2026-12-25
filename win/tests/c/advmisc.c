/* advapi32 beside the registry: the user's name, event tracing without a
   listener, the event log's and the service manager's errors, credentials
   that do not exist, IsTextUnicode, identifiers. */
// libs: advapi32
#undef _WIN32_WINNT
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <evntprov.h>
#include <evntrace.h>
#include <ntsecapi.h>
#include <wincred.h>
#include <stdio.h>
#include <string.h>

/* A null pointer the compiler does not know to be one. */
static void *volatile nothing;

/* A call, whether it gave anything, and the last error if it did not. */
#define TRY(call)                                              \
    do {                                                       \
        SetLastError(777);                                     \
        BOOL ok_ = (call) != 0;                                \
        DWORD error_ = ok_ ? 0 : GetLastError();               \
        printf("%-68s %d, error %lu\n", #call, ok_, error_);   \
    } while (0)
#define RUN(call) printf("%-78s %ld\n", #call, (long)(call))

static void user(void)
{
    WCHAR name[300] = L"#";
    char ansi[300] = "#";
    DWORD size = 300, length;
    TRY(GetUserNameW(name, &size));
    length = (DWORD)wcslen(name) + 1;
    printf("size with the NUL: %d\n", size == length);
    size = length - 1;
    TRY(GetUserNameW(name, &size));
    printf("size needed: %d\n", size == length);
    size = 0;
    TRY(GetUserNameW(NULL, &size));
    printf("size needed: %d\n", size == length);
    TRY(GetUserNameA(ansi, &size));
    printf("size with the NUL: %d\n", size == strlen(ansi) + 1);
    size = 1;
    ansi[0] = '#';
    TRY(GetUserNameA(ansi, &size));
    printf("size needed: %d, %c\n", size == 2 * length, ansi[0]);
}

static void WINAPI enabled(LPCGUID source, ULONG on, UCHAR level, ULONGLONG any, ULONGLONG all, PEVENT_FILTER_DESCRIPTOR filter, PVOID context)
{
    (void)source, (void)on, (void)level, (void)any, (void)all, (void)filter, (void)context;
    printf("enabled\n");
}

static ULONG WINAPI control(WMIDPREQUESTCODE code, PVOID context, ULONG *size, PVOID buffer)
{
    (void)code, (void)context, (void)size, (void)buffer;
    printf("control\n");
    return 0;
}

static void tracing(void)
{
    static const GUID provider = {0x5ad1c3a0, 0x71ab, 0x4c0e, {0x8a, 0x35, 1, 2, 3, 4, 5, 6}};
    const EVENT_DESCRIPTOR event = {1, 0, 0, 4, 0, 0, 1};
    TRACE_GUID_REGISTRATION class = {&provider, NULL};
    TRACEHANDLE classic = 0;
    REGHANDLE h = 0, h2 = 0;
    GUID id = {0}, other = {1, 2, 3, {4}};

    RUN(EventRegister(&provider, enabled, NULL, &h));
    RUN(EventRegister(&provider, NULL, NULL, &h2));
    printf("two handles: %d\n", h != 0 && h2 != 0 && h != h2);
    RUN(EventRegister(nothing, NULL, NULL, &h2));
    RUN(EventRegister(&provider, NULL, NULL, nothing));
    RUN(EventEnabled(h, &event));
    RUN(EventProviderEnabled(h, 4, 1));
    RUN(EventWrite(h, &event, 0, NULL));
    RUN(EventWrite(h, nothing, 0, NULL));
    RUN(EventWrite(0, &event, 0, NULL));
    RUN(EventWriteTransfer(h, &event, NULL, NULL, 0, NULL));
    RUN(EventWriteEx(h, &event, 0, 0, NULL, NULL, 0, NULL));
    RUN(EventWriteString(h, 4, 1, L"text"));
    RUN(EventWriteString(0, 4, 1, L"text"));
    RUN(EventUnregister(h));
    RUN(EventUnregister(0));
    RUN(EventUnregister(h2));

    RUN(EventActivityIdControl(EVENT_ACTIVITY_CTRL_GET_ID, &id));
    printf("none: %d\n", id.Data1 == 0);
    RUN(EventActivityIdControl(EVENT_ACTIVITY_CTRL_SET_ID, &other));
    RUN(EventActivityIdControl(EVENT_ACTIVITY_CTRL_CREATE_ID, &id));
    printf("new: %d\n", id.Data1 != 0);
    RUN(EventActivityIdControl(EVENT_ACTIVITY_CTRL_GET_SET_ID, &id));
    printf("old: %lx\n", id.Data1);
    RUN(EventActivityIdControl(EVENT_ACTIVITY_CTRL_SET_ID, &other));
    RUN(EventActivityIdControl(EVENT_ACTIVITY_CTRL_CREATE_SET_ID, &id));
    printf("old: %lx\n", id.Data1);
    RUN(EventActivityIdControl(9, &id));
    RUN(EventActivityIdControl(EVENT_ACTIVITY_CTRL_GET_ID, nothing));

    RUN(RegisterTraceGuidsW(control, NULL, &provider, 1, &class, NULL, NULL, &classic));
    printf("handles: %d %d\n", classic != 0, class.RegHandle != NULL);
    RUN(RegisterTraceGuidsW(nothing, NULL, &provider, 1, &class, NULL, NULL, &classic));
    TRY(GetTraceEnableFlags(0));
    TRY(GetTraceEnableLevel(0));
    printf("logger: %d\n", GetTraceLoggerHandle(nothing) == (TRACEHANDLE)INVALID_HANDLE_VALUE);
    RUN(UnregisterTraceGuids(classic));
    RUN(UnregisterTraceGuids(0));
    RUN(TraceMessage(0, 0, &provider, 1, NULL));
    RUN(CloseTrace(77));
    RUN(ProcessTrace(&classic, 1, NULL, NULL));
}

static void events(void)
{
    HANDLE h;
    TRY(h = RegisterEventSourceW(NULL, L"OpOS advmisc test"));
    TRY(DeregisterEventSource(h));
    TRY(DeregisterEventSource(NULL));
    TRY(RegisterEventSourceW(NULL, NULL));
    TRY(RegisterEventSourceA(NULL, ""));
    TRY(ReportEventW(NULL, EVENTLOG_ERROR_TYPE, 0, 0, NULL, 0, 0, NULL, NULL));
}

static VOID WINAPI service_main(DWORD count, LPWSTR *arguments)
{
    (void)count, (void)arguments;
}

static VOID WINAPI handler(DWORD code)
{
    (void)code;
}

static void services(void)
{
    static WCHAR name[] = L"OpOSnope";
    SERVICE_TABLE_ENTRYW table[] = {{name, service_main}, {NULL, NULL}};
    SC_HANDLE manager;
    SERVICE_STATUS status;
    DWORD needed;
    TRY(manager = OpenSCManagerW(NULL, NULL, SC_MANAGER_CONNECT));
    TRY(OpenSCManagerW(NULL, L"nope", SC_MANAGER_CONNECT));
    TRY(OpenSCManagerW(NULL, L"ServicesFailed", SC_MANAGER_CONNECT));
    TRY(OpenServiceW(manager, L"OpOSnope", SERVICE_QUERY_STATUS));
    TRY(OpenServiceA(manager, "OpOSnope", SERVICE_QUERY_STATUS));
    TRY(OpenServiceW(manager, L"", SERVICE_QUERY_STATUS));
    TRY(OpenServiceW(manager, L"a/b", SERVICE_QUERY_STATUS));
    TRY(OpenServiceW(manager, nothing, SERVICE_QUERY_STATUS));
    TRY(OpenServiceW(NULL, L"OpOSnope", SERVICE_QUERY_STATUS));
    TRY(CreateServiceW(manager, L"OpOSnope", L"nope", SERVICE_ALL_ACCESS, SERVICE_WIN32_OWN_PROCESS, SERVICE_DEMAND_START, 1, L"C:\\nope.exe", NULL, NULL, NULL, NULL, NULL));
    TRY(EnumServicesStatusW(manager, SERVICE_WIN32, SERVICE_STATE_ALL, NULL, 0, &needed, &needed, NULL));
    TRY(QueryServiceStatus(manager, &status));
    TRY(QueryServiceStatus(NULL, &status));
    TRY(QueryServiceConfigW(NULL, NULL, 0, &needed));
    TRY(StartServiceW(NULL, 0, NULL));
    TRY(ControlService(NULL, SERVICE_CONTROL_STOP, &status));
    TRY(DeleteService(NULL));
    TRY(CloseServiceHandle(manager));
    TRY(CloseServiceHandle(NULL));
    TRY(StartServiceCtrlDispatcherW(table));
    TRY(RegisterServiceCtrlHandlerW(L"OpOSother", handler));
    TRY(SetServiceStatus(NULL, &status));
}

static void credentials(void)
{
    CREDENTIALW *found, empty;
    memset(&empty, 0, sizeof empty);
    TRY(CredReadW(L"OpOS advmisc nope", CRED_TYPE_GENERIC, 0, &found));
    TRY(CredReadA("OpOS advmisc nope", CRED_TYPE_GENERIC, 0, (CREDENTIALA **)&found));
    TRY(CredReadW(L"OpOS advmisc nope", 99, 0, &found));
    TRY(CredReadW(L"", CRED_TYPE_GENERIC, 0, &found));
    TRY(CredDeleteW(L"OpOS advmisc nope", CRED_TYPE_GENERIC, 0));
    TRY(CredWriteW(nothing, 0));
    TRY(CredWriteW(&empty, 0));
}

static void guess(const char *what, const void *text, int length)
{
    static const INT tests = ~IS_TEXT_UNICODE_ASCII16;
    INT found = tests;
    BOOL all = IsTextUnicode(text, length, &found);
    INT statistics = IS_TEXT_UNICODE_STATISTICS;
    BOOL some = IsTextUnicode(text, length, &statistics);
    printf("%s: %d %#x, statistics %d, without tests %d\n", what, all, (unsigned)found, some, IsTextUnicode(text, length, NULL));
}

static void guesses(void)
{
    guess("text", L"The quick brown fox", 38);
    guess("a signature", L"\xfeff" L"hi", 6);
    guess("a signature reversed", L"\xfffe" L"hi", 6);
    guess("reversed", L"\x6800\x6500\x6c00", 6);
    guess("Chinese", L"\x4e2d\x6587\x5b57", 6);
    guess("Cyrillic", L"\x0430\x0431\x0432\x0433", 8);
    guess("a NUL inside", L"a\0b", 6);
    guess("bytes", "hello world!", 12);
    guess("lines", "\r\n\r\n", 4);
    guess("bytes that look like it", "bush hid the facts", 18);
}

int main(void)
{
    LUID a = {0, 0}, b = {0, 0};
    user();
    tracing();
    events();
    services();
    credentials();
    guesses();
    TRY(AllocateLocallyUniqueId(&a));
    TRY(AllocateLocallyUniqueId(&b));
    printf("different: %d\n", a.LowPart != b.LowPart);
    RUN(LsaNtStatusToWinError((NTSTATUS)0xC0000022));
    RUN(LsaNtStatusToWinError((NTSTATUS)0xC0123456));
    return 0;
}
