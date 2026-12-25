/* Who is at the ends of a pipe, and the session of a process. */
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <stdio.h>

typedef BOOL (WINAPI *Ask)(HANDLE pipe, ULONG *id);
typedef BOOL (WINAPI *Name)(HANDLE pipe, char *name, ULONG size);

static Ask ask[4];
static Name name_of;
static DWORD session;

static void show(const char *what, HANDLE pipe)
{
    static const char *const ends[4] = { "client", "server", "client's session", "server's session" };
    char name[100];
    DWORD e;
    BOOL ok;
    int i;
    printf("%s:", what);
    for (i = 0; i < 4; i++) {
        ULONG id = 0;
        SetLastError(0);
        ok = ask[i](pipe, &id);
        e = GetLastError();
        if (ok)
            printf(" %s is ours %d,", ends[i], id == (i < 2 ? GetCurrentProcessId() : session));
        else
            printf(" %s: error %lu,", ends[i], e);
    }
    SetLastError(0);
    ok = name_of(pipe, name, sizeof name);
    e = GetLastError();
    printf(" computer %d, error %lu\n", ok, e);
}

static void session_of(const char *what, DWORD id)
{
    DWORD number = 0, e;
    BOOL ok;
    SetLastError(0);
    ok = ProcessIdToSessionId(id, &number);
    e = GetLastError();
    printf("%s: %d, error %lu\n", what, ok, e);
}

int main(void)
{
    HMODULE kernel = GetModuleHandleA("kernel32.dll");
    HANDLE server, client, from, to, event = CreateEventA(NULL, FALSE, FALSE, NULL);
    char name[64];
    ask[0] = (Ask)(void *)GetProcAddress(kernel, "GetNamedPipeClientProcessId");
    ask[1] = (Ask)(void *)GetProcAddress(kernel, "GetNamedPipeServerProcessId");
    ask[2] = (Ask)(void *)GetProcAddress(kernel, "GetNamedPipeClientSessionId");
    ask[3] = (Ask)(void *)GetProcAddress(kernel, "GetNamedPipeServerSessionId");
    name_of = (Name)(void *)GetProcAddress(kernel, "GetNamedPipeClientComputerNameA");
    ProcessIdToSessionId(GetCurrentProcessId(), &session);
    session_of("our session", GetCurrentProcessId());
    session_of("of no process", 0xFFFFFFF0);
    snprintf(name, sizeof name, "\\\\.\\pipe\\k32peer_%lu", GetCurrentProcessId());
    server = CreateNamedPipeA(name, PIPE_ACCESS_DUPLEX, 0, 1, 100, 100, 0, NULL);
    show("without a client", server);
    client = CreateFileA(name, GENERIC_READ | GENERIC_WRITE, 0, NULL, OPEN_EXISTING, 0, NULL);
    show("the server's end", server);
    show("the client's end", client);
    CloseHandle(client);
    show("the client gone", server);
    DisconnectNamedPipe(server);
    show("disconnected", server);
    CreatePipe(&from, &to, NULL, 0);
    show("without a name", from);
    show("its other end", to);
    show("an event", event);
    show("no handle", (HANDLE)(ULONG_PTR)0x12340);
    return 0;
}
