/* A SOCKET is a file handle: a child process (this program again) gets a
   connected socket by inheritance and uses it with send and recv, then
   with ReadFile and WriteFile; another child gets a listener through
   DuplicateHandle and accepts on it; the parent reads a socket with
   ReadFile, overlapped ReadFile through a completion port and an event,
   and WriteFile; CancelIoEx of a pending read. Only the parent prints. */
// libs: ws2_32
#include "helpers/sock.h"
#include <stdlib.h>

static int child_inherited(SOCKET s)
{
    char buf[64];
    int n = recv(s, buf, sizeof buf, 0);
    if (n != 5 || memcmp(buf, "hello", 5) != 0)
        return 20;
    if (send(s, "from the child", 14, 0) != 14)
        return 21;
    /* The socket is overlapped: ReadFile and WriteFile need an OVERLAPPED. */
    DWORD got = 0, put = 0;
    OVERLAPPED ov;
    memset(&ov, 0, sizeof ov);
    ov.hEvent = CreateEventA(NULL, TRUE, FALSE, NULL);
    if (!ReadFile((HANDLE)s, buf, sizeof buf, &got, &ov) && GetLastError() != ERROR_IO_PENDING)
        return 22;
    if (!GetOverlappedResult((HANDLE)s, &ov, &got, TRUE) || got != 9 || memcmp(buf, "read file", 9) != 0)
        return 23;
    ResetEvent(ov.hEvent);
    if (!WriteFile((HANDLE)s, "written by the child", 20, &put, &ov) && GetLastError() != ERROR_IO_PENDING)
        return 24;
    if (!GetOverlappedResult((HANDLE)s, &ov, &put, TRUE) || put != 20)
        return 25;
    return 7;
}

static int child_listener(SOCKET l)
{
    SOCKET d = accept(l, NULL, NULL);
    if (d == INVALID_SOCKET)
        return 30 + (WSAGetLastError() == WSAENOTSOCK);
    send(d, "accepted by the child", 21, 0);
    closesocket(d);
    closesocket(l);
    return 8;
}

static DWORD spawn(const char *args, BOOL inherit)
{
    char exe[MAX_PATH], cmd[MAX_PATH + 64];
    GetModuleFileNameA(NULL, exe, sizeof exe);
    snprintf(cmd, sizeof cmd, "\"%s\" %s", exe, args);
    STARTUPINFOA si;
    PROCESS_INFORMATION pi;
    memset(&si, 0, sizeof si);
    si.cb = sizeof si;
    if (!CreateProcessA(exe, cmd, NULL, NULL, inherit, 0, NULL, NULL, &si, &pi)) {
        printf("CreateProcess failed: %lu\n", GetLastError());
        return 0;
    }
    CloseHandle(pi.hThread);
    return (DWORD)(ULONG_PTR)pi.hProcess;
}

static DWORD finish(DWORD h)
{
    HANDLE p = (HANDLE)(ULONG_PTR)h;
    DWORD code = 0;
    if (WaitForSingleObject(p, 20000) != WAIT_OBJECT_0)
        printf("the child did not end\n");
    GetExitCodeProcess(p, &code);
    CloseHandle(p);
    return code;
}

int main(int argc, char **argv)
{
    start();
    if (argc > 2 && strcmp(argv[1], "inherited") == 0)
        return child_inherited((SOCKET)_strtoui64(argv[2], NULL, 10));
    if (argc > 2 && strcmp(argv[1], "listener") == 0) {
        unsigned long long h = 0;
        FILE *f = fopen("sockproc-handle.txt", "r");
        if (!f || fscanf(f, "%llu", &h) != 1)
            return 40;
        fclose(f);
        return child_listener((SOCKET)h);
    }

    SOCKET l = listener(5), c, d;
    char buf[64], args[64];
    d = connect_pair(l, &c);
    /* No wait here is ever long: a child that failed shows in its exit
       code rather than hanging the test. */
    int ms = 10000;
    setsockopt(c, SOL_SOCKET, SO_RCVTIMEO, (char *)&ms, sizeof ms);

    /* Inheritance. */
    DWORD flags = 0;
    GetHandleInformation((HANDLE)d, &flags);
    printf("inheritable: %lu\n", flags & HANDLE_FLAG_INHERIT);
    snprintf(args, sizeof args, "inherited %llu", (unsigned long long)d);
    DWORD p = spawn(args, TRUE);
    send(c, "hello", 5, 0);
    memset(buf, 0, sizeof buf);
    SHOW("recv from the child", recv(c, buf, 14, MSG_WAITALL));
    printf("  [%s]\n", buf);
    send(c, "read file", 9, 0);
    memset(buf, 0, sizeof buf);
    SHOW("recv what the child wrote", recv(c, buf, 20, MSG_WAITALL));
    printf("  [%s]\n", buf);
    printf("the child ended with %lu\n", finish(p));
    /* The parent's handle still works after the child's is gone. */
    SHOW("send from the parent's handle", send(d, "still here", 10, 0));
    memset(buf, 0, sizeof buf);
    SHOW("recv", recv(c, buf, 10, MSG_WAITALL));
    printf("  [%s]\n", buf);

    /* Not inherited when the flag is cleared. */
    SetHandleInformation((HANDLE)d, HANDLE_FLAG_INHERIT, 0);
    GetHandleInformation((HANDLE)d, &flags);
    printf("inheritable after clearing: %lu\n", flags & HANDLE_FLAG_INHERIT);

    /* ReadFile and WriteFile without an OVERLAPPED on an overlapped
       socket. */
    DWORD n = 0;
    BOOL ok = ReadFile((HANDLE)d, buf, sizeof buf, &n, NULL);
    DWORD e = GetLastError();
    printf("ReadFile without an OVERLAPPED: %d, error %lu\n", ok, ok ? 0 : e);
    ok = WriteFile((HANDLE)d, "by WriteFile", 12, &n, NULL);
    e = GetLastError();
    printf("WriteFile without an OVERLAPPED: %d, error %lu\n", ok, ok ? 0 : e);

    /* Overlapped ReadFile with an event. */
    OVERLAPPED ov;
    memset(&ov, 0, sizeof ov);
    ov.hEvent = CreateEventA(NULL, TRUE, FALSE, NULL);
    memset(buf, 0, sizeof buf);
    ok = ReadFile((HANDLE)d, buf, sizeof buf, &n, &ov);
    e = GetLastError();
    printf("overlapped ReadFile with nothing to read: %d, error %lu\n", ok, ok ? 0 : e);
    printf("  the event before: %lu\n", WaitForSingleObject(ov.hEvent, 0));
    send(c, "overlapped", 10, 0);
    ok = GetOverlappedResult((HANDLE)d, &ov, &n, TRUE);
    printf("  GetOverlappedResult: %d, %lu [%s], Internal %#lx\n", ok, n, buf, (unsigned long)ov.Internal);
    /* Data already there completes at once. */
    send(c, "at once", 7, 0);
    Sleep(100);
    ResetEvent(ov.hEvent);
    memset(buf, 0, sizeof buf);
    ok = ReadFile((HANDLE)d, buf, sizeof buf, &n, &ov);
    e = GetLastError();
    printf("overlapped ReadFile with data there: %d, error %lu, %lu [%s], event %lu\n", ok, ok ? 0 : e, n, buf, WaitForSingleObject(ov.hEvent, 0));
    if (!ok && e == ERROR_IO_PENDING)
        GetOverlappedResult((HANDLE)d, &ov, &n, TRUE);

    /* CancelIoEx of a pending read. */
    ResetEvent(ov.hEvent);
    ok = ReadFile((HANDLE)d, buf, sizeof buf, &n, &ov);
    e = GetLastError();
    printf("another overlapped ReadFile: %d, error %lu\n", ok, ok ? 0 : e);
    ok = CancelIoEx((HANDLE)d, &ov);
    printf("CancelIoEx: %d\n", ok);
    ok = GetOverlappedResult((HANDLE)d, &ov, &n, TRUE);
    e = GetLastError();
    printf("  GetOverlappedResult: %d, error %lu, %lu\n", ok, ok ? 0 : e, n);
    SHOW("the connection still works: send", send(c, "after cancel", 12, 0));
    memset(buf, 0, sizeof buf);
    SHOW("recv", recv(d, buf, sizeof buf, 0));
    printf("  [%s]\n", buf);

    /* A completion port. */
    HANDLE port = CreateIoCompletionPort((HANDLE)d, NULL, 77, 0);
    printf("CreateIoCompletionPort: %d\n", port != NULL);
    OVERLAPPED ov2;
    memset(&ov2, 0, sizeof ov2);
    memset(buf, 0, sizeof buf);
    ok = ReadFile((HANDLE)d, buf, sizeof buf, &n, &ov2);
    e = GetLastError();
    printf("ReadFile on the port: %d, error %lu\n", ok, ok ? 0 : e);
    send(c, "through the port", 16, 0);
    ULONG_PTR key = 0;
    OVERLAPPED *po = NULL;
    ok = GetQueuedCompletionStatus(port, &n, &key, &po, 5000);
    printf("  GetQueuedCompletionStatus: %d, %lu bytes, key %lu, our OVERLAPPED %d, [%s]\n", ok, n, (unsigned long)key, po == &ov2, buf);
    ok = WriteFile((HANDLE)d, "written", 7, &n, &ov2);
    e = GetLastError();
    printf("overlapped WriteFile on the port: %d, error %lu\n", ok, ok ? 0 : e);
    ok = GetQueuedCompletionStatus(port, &n, &key, &po, 5000);
    printf("  GetQueuedCompletionStatus: %d, %lu bytes, key %lu\n", ok, n, (unsigned long)key);
    memset(buf, 0, sizeof buf);
    recv(c, buf, 7, MSG_WAITALL);
    printf("  the peer read [%s]\n", buf);
    /* The peer closes: a pending read completes with 0 bytes. */
    memset(buf, 0, sizeof buf);
    ok = ReadFile((HANDLE)d, buf, sizeof buf, &n, &ov2);
    e = GetLastError();
    printf("ReadFile waiting for the end: %d, error %lu\n", ok, ok ? 0 : e);
    shutdown(c, SD_SEND);
    ok = GetQueuedCompletionStatus(port, &n, &key, &po, 5000);
    printf("  GetQueuedCompletionStatus: %d, %lu bytes\n", ok, n);
    closesocket(d);
    closesocket(c);
    CloseHandle(port);

    /* DuplicateHandle into a child that was started without inheritance. */
    SOCKET l2 = listener(1);
    struct sockaddr_in a = loop_addr(port_of(l2));
    char exe[MAX_PATH], cmd[MAX_PATH + 64];
    GetModuleFileNameA(NULL, exe, sizeof exe);
    STARTUPINFOA si;
    PROCESS_INFORMATION pi;
    memset(&si, 0, sizeof si);
    si.cb = sizeof si;
    /* The child is started suspended; the value of the handle duplicated
       into it goes into a file it reads once it runs. */
    snprintf(cmd, sizeof cmd, "\"%s\" listener file", exe);
    CreateProcessA(exe, cmd, NULL, NULL, FALSE, CREATE_SUSPENDED, NULL, NULL, &si, &pi);
    HANDLE child_side = NULL;
    ok = DuplicateHandle(GetCurrentProcess(), (HANDLE)l2, pi.hProcess, &child_side, 0, FALSE, DUPLICATE_SAME_ACCESS);
    printf("DuplicateHandle into a child: %d\n", ok);
    FILE *f = fopen("sockproc-handle.txt", "w");
    fprintf(f, "%llu\n", (unsigned long long)(ULONG_PTR)child_side);
    fclose(f);
    ResumeThread(pi.hThread);
    CloseHandle(pi.hThread);
    closesocket(l2);
    c = socket(AF_INET, SOCK_STREAM, 0);
    SHOW("connect to the child's listener", connect(c, (struct sockaddr *)&a, sizeof a));
    memset(buf, 0, sizeof buf);
    SHOW("recv", recv(c, buf, 21, MSG_WAITALL));
    printf("  [%s]\n", buf);
    printf("the child ended with %lu\n", finish((DWORD)(ULONG_PTR)pi.hProcess));
    DeleteFileA("sockproc-handle.txt");
    closesocket(c);
    closesocket(l);
    WSACleanup();
    return 0;
}
