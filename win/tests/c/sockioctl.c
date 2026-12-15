/* WSAIoctl (the extension functions' pointers, SIO_KEEPALIVE_VALS, FIONBIO,
   FIONREAD, SIOCATMARK, SIO_ADDRESS_LIST_SORT, SIO_BASE_HANDLE and the
   errors), WSASocket's flags, WSADuplicateSocket (into this process and
   into a child) and WSAEnumProtocols (the base provider's IPv4 and IPv6
   entries). Compared with
   Windows. */
// libs: ws2_32
#include "helpers/sock.h"
#include <mswsock.h>
#include <mstcpip.h>
#include <stdlib.h>

/* The module an address is in (its file name, lower case). */
static const char *module_of(void *p)
{
    static char name[MAX_PATH];
    HMODULE m = NULL;
    if (!p || !GetModuleHandleExA(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, (const char *)p, &m))
        return "(none)";
    GetModuleFileNameA(m, name, sizeof name);
    char *base = strrchr(name, '\\');
    base = base ? base + 1 : name;
    for (char *q = base; *q; q++)
        if (*q >= 'A' && *q <= 'Z')
            *q += 32;
    return base;
}

static void pointer(SOCKET s, const char *what, GUID g)
{
    void *fn = NULL;
    DWORD n = 12345;
    WSASetLastError(0);
    int r = WSAIoctl(s, SIO_GET_EXTENSION_FUNCTION_POINTER, &g, sizeof g, &fn, sizeof fn, &n, NULL, NULL);
    int e = WSAGetLastError();
    if (r != 0)
        printf("%s: -1, error %d\n", what, e);
    else
        printf("%s: 0, %lu bytes, in %s\n", what, n, module_of(fn));
}

/* WSAIoctl with an input and output of the sizes given. */
static void ioctl(const char *what, SOCKET s, DWORD code, void *in, DWORD in_len, void *out, DWORD out_len)
{
    DWORD n = 12345;
    WSASetLastError(0);
    int r = WSAIoctl(s, code, in, in_len, out, out_len, &n, NULL, NULL);
    int e = WSAGetLastError();
    if (r != 0)
        printf("%s: -1, error %d\n", what, e);
    else
        printf("%s: 0, %lu bytes\n", what, n);
}

static void protocol(const WSAPROTOCOL_INFOW *p)
{
    printf("  %ls: family %d, type %d, protocol %d, sockaddr %d-%d, flags1 0x%lx 0x%lx 0x%lx 0x%lx, provider flags 0x%lx\n", p->szProtocol, p->iAddressFamily, p->iSocketType, p->iProtocol, p->iMinSockAddr, p->iMaxSockAddr, p->dwServiceFlags1, p->dwServiceFlags2, p->dwServiceFlags3,
           p->dwServiceFlags4, p->dwProviderFlags);
    printf("    provider {%08lx-%04x-%04x-%02x%02x-%02x%02x%02x%02x%02x%02x}, chain %d, version %d, max offset %d, byte order %d, security %d, message size %lu, reserved %lu\n", p->ProviderId.Data1, p->ProviderId.Data2, p->ProviderId.Data3, p->ProviderId.Data4[0], p->ProviderId.Data4[1],
           p->ProviderId.Data4[2], p->ProviderId.Data4[3], p->ProviderId.Data4[4], p->ProviderId.Data4[5], p->ProviderId.Data4[6], p->ProviderId.Data4[7], p->ProtocolChain.ChainLen, p->iVersion, p->iProtocolMaxOffset, p->iNetworkByteOrder, p->iSecurityScheme, p->dwMessageSize,
           p->dwProviderReserved != 0);
}

/* The child: makes a socket from the WSAPROTOCOL_INFOW in hex on its
   command line and sends a greeting on it. */
static int child(const char *hex)
{
    WSAPROTOCOL_INFOW info;
    unsigned char *b = (unsigned char *)&info;
    for (size_t k = 0; k < sizeof info; k++) {
        unsigned v;
        sscanf(hex + 2 * k, "%2x", &v);
        b[k] = (unsigned char)v;
    }
    SOCKET s = WSASocketW(FROM_PROTOCOL_INFO, FROM_PROTOCOL_INFO, FROM_PROTOCOL_INFO, &info, 0, WSA_FLAG_OVERLAPPED);
    if (s == INVALID_SOCKET) {
        printf("child: WSASocket error %d\n", WSAGetLastError());
        return 1;
    }
    int n = send(s, "from the child", 14, 0);
    printf("child: send %d\n", n);
    closesocket(s);
    return 0;
}

int main(int argc, char **argv)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    WSADATA wd;
    WSAStartup(MAKEWORD(2, 2), &wd);
    if (argc > 1 && strcmp(argv[1], "stdin") == 0) {
        static char hex[4096];
        if (!fgets(hex, sizeof hex, stdin))
            return 2;
        return child(hex);
    }

    SOCKET l = listener(4);
    SOCKET c, d = connect_pair(l, &c);
    char buf[256];

    printf("-- extension functions\n");
    GUID acceptex = WSAID_ACCEPTEX, connectex = WSAID_CONNECTEX, disconnectex = WSAID_DISCONNECTEX, sockaddrs = WSAID_GETACCEPTEXSOCKADDRS, transmitfile = WSAID_TRANSMITFILE, recvmsg = WSAID_WSARECVMSG, sendmsg = WSAID_WSASENDMSG;
    pointer(c, "AcceptEx", acceptex);
    pointer(c, "ConnectEx", connectex);
    pointer(c, "DisconnectEx", disconnectex);
    pointer(c, "GetAcceptExSockaddrs", sockaddrs);
    pointer(c, "TransmitFile", transmitfile);
    pointer(c, "WSARecvMsg", recvmsg);
    pointer(c, "WSASendMsg", sendmsg);
    SOCKET u = socket(AF_INET, SOCK_DGRAM, 0);
    pointer(u, "AcceptEx on a datagram socket", acceptex);
    pointer(u, "WSARecvMsg on a datagram socket", recvmsg);
    GUID unknown = {0x12345678, 0x1234, 0x1234, {1, 2, 3, 4, 5, 6, 7, 8}};
    pointer(c, "an unknown GUID", unknown);
    void *fn = NULL;
    ioctl("output too small", c, SIO_GET_EXTENSION_FUNCTION_POINTER, &acceptex, sizeof acceptex, &fn, 4);
    ioctl("input too small", c, SIO_GET_EXTENSION_FUNCTION_POINTER, &acceptex, 8, &fn, sizeof fn);
    ioctl("no output", c, SIO_GET_EXTENSION_FUNCTION_POINTER, &acceptex, sizeof acceptex, NULL, 0);
    HANDLE ev = WSACreateEvent();
    ioctl("on a handle that is not a socket", (SOCKET)ev, SIO_GET_EXTENSION_FUNCTION_POINTER, &acceptex, sizeof acceptex, &fn, sizeof fn);
    LPFN_ACCEPTEX p = NULL;
    DWORD got = 0;
    WSAIoctl(c, SIO_GET_EXTENSION_FUNCTION_POINTER, &acceptex, sizeof acceptex, &p, sizeof p, &got, NULL, NULL);
    HMODULE mswsock = LoadLibraryA("mswsock.dll");
    printf("mswsock's AcceptEx export is the extension's: %d\n", p == (LPFN_ACCEPTEX)GetProcAddress(mswsock, "AcceptEx"));
    printf("mswsock exports ConnectEx: %d, WSARecvEx: %d\n", GetProcAddress(mswsock, "ConnectEx") != NULL, GetProcAddress(mswsock, "WSARecvEx") != NULL);

    printf("-- options\n");
    struct tcp_keepalive ka = {1, 10000, 1000};
    ioctl("SIO_KEEPALIVE_VALS on", c, SIO_KEEPALIVE_VALS, &ka, sizeof ka, NULL, 0);
    int v = 0, len = sizeof v;
    getsockopt(c, SOL_SOCKET, SO_KEEPALIVE, (char *)&v, &len);
    printf("SO_KEEPALIVE: %d\n", v);
    ka.onoff = 0;
    ioctl("SIO_KEEPALIVE_VALS off", c, SIO_KEEPALIVE_VALS, &ka, sizeof ka, NULL, 0);
    getsockopt(c, SOL_SOCKET, SO_KEEPALIVE, (char *)&v, &len);
    printf("SO_KEEPALIVE: %d\n", v);
    ioctl("SIO_KEEPALIVE_VALS, input too small", c, SIO_KEEPALIVE_VALS, &ka, 8, NULL, 0);
    ioctl("SIO_KEEPALIVE_VALS on a datagram socket", u, SIO_KEEPALIVE_VALS, &ka, sizeof ka, NULL, 0);
    {
        WSAOVERLAPPED ov;
        memset(&ov, 0, sizeof ov);
        ov.hEvent = ev;
        DWORD n = 0;
        ka.onoff = 1;
        SHOW("SIO_KEEPALIVE_VALS with an OVERLAPPED", WSAIoctl(c, SIO_KEEPALIVE_VALS, &ka, sizeof ka, NULL, 0, &n, &ov, NULL));
        printf("  Internal 0x%lx, event %s\n", (unsigned long)ov.Internal, WaitForSingleObject(ev, 0) == WAIT_OBJECT_0 ? "signaled" : "not signaled");
    }
    u_long arg = 1;
    ioctl("FIONBIO 1", c, FIONBIO, &arg, sizeof arg, NULL, 0);
    SHOW("recv with nothing there", recv(c, buf, sizeof buf, 0));
    arg = 0;
    ioctl("FIONBIO 0", c, FIONBIO, &arg, sizeof arg, NULL, 0);
    ioctl("FIONBIO, input too small", c, FIONBIO, &arg, 2, NULL, 0);
    ioctl("FIONBIO, no input", c, FIONBIO, NULL, 0, NULL, 0);
    send(d, "seven!!", 7, 0);
    Sleep(100);
    arg = 99;
    ioctl("FIONREAD", c, FIONREAD, NULL, 0, &arg, sizeof arg);
    printf("  %lu\n", arg);
    ioctl("FIONREAD, output too small", c, FIONREAD, NULL, 0, &arg, 2);
    ioctl("FIONREAD with input", c, FIONREAD, &arg, sizeof arg, &arg, sizeof arg);
    recv(c, buf, sizeof buf, 0);
    ioctl("SIOCATMARK", c, SIOCATMARK, NULL, 0, &arg, sizeof arg);
    printf("  %lu\n", arg);
    SOCKET base = 0;
    ioctl("SIO_BASE_HANDLE", c, SIO_BASE_HANDLE, NULL, 0, &base, sizeof base);
    printf("  the socket itself: %d\n", base == c);
    ioctl("an unknown code", c, 0x98765432, NULL, 0, NULL, 0);

    printf("-- SIO_ADDRESS_LIST_SORT\n");
    {
        char in[256], out[256];
        SOCKET_ADDRESS_LIST *list = (SOCKET_ADDRESS_LIST *)in;
        struct sockaddr_in a[2];
        a[0] = loop_addr(80);
        a[1] = loop_addr(81);
        list->iAddressCount = 2;
        list->Address[0].lpSockaddr = (struct sockaddr *)&a[0];
        list->Address[0].iSockaddrLength = sizeof a[0];
        list->Address[1].lpSockaddr = (struct sockaddr *)&a[1];
        list->Address[1].iSockaddrLength = sizeof a[1];
        DWORD size = (DWORD)(offsetof(SOCKET_ADDRESS_LIST, Address) + 2 * sizeof(SOCKET_ADDRESS));
        memset(out, 0, sizeof out);
        ioctl("on an IPv4 socket", c, SIO_ADDRESS_LIST_SORT, in, size, out, sizeof out);
        ioctl("in place, on an IPv4 socket", c, SIO_ADDRESS_LIST_SORT, in, size, in, size);
        list->iAddressCount = 0;
        ioctl("an empty list", c, SIO_ADDRESS_LIST_SORT, in, sizeof(INT), in, sizeof(INT));
        ioctl("no input", c, SIO_ADDRESS_LIST_SORT, NULL, 0, out, sizeof out);

        /* On an IPv6 socket: ::ffff:127.0.0.1 and ::1 (loopback only, so
           the order does not depend on the machine's addresses). */
        SOCKET v6 = socket(AF_INET6, SOCK_STREAM, IPPROTO_TCP);
        struct sockaddr_in6 b[3];
        memset(b, 0, sizeof b);
        for (int k = 0; k < 3; k++) {
            b[k].sin6_family = AF_INET6;
            b[k].sin6_port = htons((u_short)(90 + k));
        }
        b[0].sin6_addr.s6_addr[10] = b[0].sin6_addr.s6_addr[11] = 0xFF;
        b[0].sin6_addr.s6_addr[12] = 127;
        b[0].sin6_addr.s6_addr[15] = 1;
        b[1].sin6_addr.s6_addr[15] = 1;
        b[2].sin6_addr.s6_addr[10] = b[2].sin6_addr.s6_addr[11] = 0xFF;
        b[2].sin6_addr.s6_addr[12] = 127;
        b[2].sin6_addr.s6_addr[15] = 2;
        list->iAddressCount = 3;
        for (int k = 0; k < 3; k++) {
            list->Address[k].lpSockaddr = (struct sockaddr *)&b[k];
            list->Address[k].iSockaddrLength = sizeof b[k];
        }
        size = (DWORD)(offsetof(SOCKET_ADDRESS_LIST, Address) + 3 * sizeof(SOCKET_ADDRESS));
        memset(out, 0, sizeof out);
        ioctl("on an IPv6 socket", v6, SIO_ADDRESS_LIST_SORT, in, size, out, sizeof out);
        SOCKET_ADDRESS_LIST *sorted = (SOCKET_ADDRESS_LIST *)out;
        printf("  %d addresses:", sorted->iAddressCount);
        for (int k = 0; k < sorted->iAddressCount && k < 3; k++) {
            struct sockaddr_in6 *x = (struct sockaddr_in6 *)sorted->Address[k].lpSockaddr;
            int ours = x == &b[0] || x == &b[1] || x == &b[2];
            printf(" port %d (ours %d, length %d)", ours ? ntohs(x->sin6_port) : -1, ours, sorted->Address[k].iSockaddrLength);
        }
        printf("\n");
        ioctl("in place, on an IPv6 socket", v6, SIO_ADDRESS_LIST_SORT, in, size, in, size);
        printf("  first: port %d\n", ntohs(((struct sockaddr_in6 *)list->Address[0].lpSockaddr)->sin6_port));
        ioctl("an output too small", v6, SIO_ADDRESS_LIST_SORT, in, size, out, size - 1);
        ioctl("an input too small", v6, SIO_ADDRESS_LIST_SORT, in, size - 1, out, sizeof out);
        list->Address[1].lpSockaddr = (struct sockaddr *)&a[0];
        list->Address[1].iSockaddrLength = sizeof a[0];
        ioctl("an IPv4 address in the list", v6, SIO_ADDRESS_LIST_SORT, in, size, out, sizeof out);
        list->iAddressCount = 0;
        ioctl("an empty list, IPv6", v6, SIO_ADDRESS_LIST_SORT, in, sizeof(INT), out, sizeof out);
        closesocket(v6);
    }

    printf("-- WSASocket\n");
    {
        SOCKET s = WSASocketW(AF_INET, SOCK_STREAM, IPPROTO_TCP, NULL, 0, WSA_FLAG_OVERLAPPED | WSA_FLAG_NO_HANDLE_INHERIT);
        DWORD f = 99;
        printf("WSA_FLAG_NO_HANDLE_INHERIT: made %d, inheritable %d\n", s != INVALID_SOCKET, GetHandleInformation((HANDLE)s, &f) ? (int)(f & HANDLE_FLAG_INHERIT) : -1);
        closesocket(s);
        s = WSASocketW(AF_INET, SOCK_STREAM, IPPROTO_TCP, NULL, 0, WSA_FLAG_OVERLAPPED);
        printf("WSA_FLAG_OVERLAPPED: inheritable %d\n", GetHandleInformation((HANDLE)s, &f) ? (int)(f & HANDLE_FLAG_INHERIT) : -1);
        closesocket(s);
        SHOW("WSASocket with a group", (s = WSASocketW(AF_INET, SOCK_STREAM, 0, NULL, 1, 0)) == INVALID_SOCKET ? -1 : 0);
        closesocket(s);
        SHOW("WSASocket(AF_INET, 0, 0)", (s = WSASocketW(AF_INET, 0, 0, NULL, 0, 0)) == INVALID_SOCKET ? -1 : 0);
        closesocket(s);
        SHOW("WSASocketA(AF_INET, SOCK_DGRAM)", (s = WSASocketA(AF_INET, SOCK_DGRAM, 0, NULL, 0, 0)) == INVALID_SOCKET ? -1 : 0);
        closesocket(s);
    }

    printf("-- WSAEnumProtocols\n");
    {
        DWORD size = 0;
        SHOW("no buffer", WSAEnumProtocolsW(NULL, NULL, &size));
        printf("  size given: %d\n", size > 0);
        static char storage[65536];
        WSAPROTOCOL_INFOW *p = (WSAPROTOCOL_INFOW *)storage;
        int want[] = {IPPROTO_TCP, IPPROTO_UDP, 0};
        size = sizeof storage;
        int n = WSAEnumProtocolsW(want, p, &size);
        /* Windows also lists layered providers (RSVP's) here: only the
           base provider's entries are compared, IPv4's then IPv6's. */
        int ipv4 = 0, ipv6 = 0;
        for (int k = 0; k < n; k++)
            if (wcsncmp(p[k].szProtocol, L"MSAFD", 5) == 0) {
                ipv4 += p[k].iAddressFamily == AF_INET;
                ipv6 += p[k].iAddressFamily == AF_INET6;
            }
        printf("TCP and UDP: %d entries, IPv4 base entries %d, IPv6 base entries %d\n", n > 0, ipv4, ipv6);
        for (int k = 0; k < n; k++)
            if (p[k].iAddressFamily == AF_INET && wcsncmp(p[k].szProtocol, L"MSAFD", 5) == 0)
                protocol(&p[k]);
        for (int k = 0; k < n; k++)
            if (p[k].iAddressFamily == AF_INET6 && wcsncmp(p[k].szProtocol, L"MSAFD", 5) == 0)
                protocol(&p[k]);
        /* A socket's own SO_PROTOCOL_INFO names the same provider. */
        for (int f = 0; f < 2; f++) {
            SOCKET x = socket(f ? AF_INET6 : AF_INET, f ? SOCK_DGRAM : SOCK_STREAM, 0);
            WSAPROTOCOL_INFOW own;
            int ol = sizeof own;
            memset(&own, 0, sizeof own);
            SHOW("SO_PROTOCOL_INFOW", getsockopt(x, SOL_SOCKET, SO_PROTOCOL_INFOW, (char *)&own, &ol));
            protocol(&own);
            closesocket(x);
        }
        size = 10;
        SHOW("a buffer too small", WSAEnumProtocolsW(want, p, &size));
        SHOW("no size", WSAEnumProtocolsW(want, p, NULL));
        int none[] = {12345, 0};
        size = sizeof storage;
        SHOW("an unknown protocol", WSAEnumProtocolsW(none, p, &size));
        WSAPROTOCOL_INFOA *pa = (WSAPROTOCOL_INFOA *)storage;
        int tcp[] = {IPPROTO_TCP, 0};
        size = sizeof storage;
        n = WSAEnumProtocolsA(tcp, pa, &size);
        for (int k = 0; k < n; k++)
            if (pa[k].iAddressFamily == AF_INET && strncmp(pa[k].szProtocol, "MSAFD", 5) == 0)
                printf("  A: %s, type %d\n", pa[k].szProtocol, pa[k].iSocketType);
    }

    printf("-- WSADuplicateSocket\n");
    {
        WSAPROTOCOL_INFOW info;
        memset(&info, 0, sizeof info);
        SHOW("into this process", WSADuplicateSocketW(c, GetCurrentProcessId(), &info));
        protocol(&info);
        SOCKET dup = WSASocketW(FROM_PROTOCOL_INFO, FROM_PROTOCOL_INFO, FROM_PROTOCOL_INFO, &info, 0, WSA_FLAG_OVERLAPPED);
        printf("WSASocket from it: %s, the same handle %d\n", dup == INVALID_SOCKET ? "failed" : "ok", dup == c);
        SHOW("send on the copy", send(dup, "copy", 4, 0));
        memset(buf, 0, sizeof buf);
        SHOW("recv", recv(d, buf, sizeof buf, 0));
        printf("  [%s]\n", buf);
        SHOW("closesocket of the copy", closesocket(dup));
        SHOW("send on the original", send(c, "orig", 4, 0));
        SHOW("recv", recv(d, buf, sizeof buf, 0));
        SHOW("a process that does not exist", WSADuplicateSocketW(c, 0xFFFFFFF0, &info));
        SHOW("no WSAPROTOCOL_INFO", WSADuplicateSocketW(c, GetCurrentProcessId(), NULL));
        SHOW("a handle that is not a socket", WSADuplicateSocketW((SOCKET)ev, GetCurrentProcessId(), &info));

        char exe[MAX_PATH], cmd[2 * sizeof(WSAPROTOCOL_INFOW) + MAX_PATH + 32];
        GetModuleFileNameA(NULL, exe, sizeof exe);
        STARTUPINFOA si;
        PROCESS_INFORMATION pi;
        memset(&si, 0, sizeof si);
        si.cb = sizeof si;
        /* The child gets the info on its standard input (its process
           id is known only once it has started). */
        HANDLE rd, wr;
        SECURITY_ATTRIBUTES sa = {sizeof sa, NULL, TRUE};
        CreatePipe(&rd, &wr, &sa, 0);
        SetHandleInformation(wr, HANDLE_FLAG_INHERIT, 0);
        si.dwFlags = STARTF_USESTDHANDLES;
        si.hStdInput = rd;
        si.hStdOutput = GetStdHandle(STD_OUTPUT_HANDLE);
        si.hStdError = GetStdHandle(STD_ERROR_HANDLE);
        snprintf(cmd, sizeof cmd, "\"%s\" stdin", exe);
        if (!CreateProcessA(exe, cmd, NULL, NULL, TRUE, 0, NULL, NULL, &si, &pi)) {
            printf("CreateProcess failed: %lu\n", GetLastError());
        } else {
            CloseHandle(rd);
            SHOW("into the child", WSADuplicateSocketW(c, pi.dwProcessId, &info));
            char hex[2 * sizeof info + 2];
            for (size_t k = 0; k < sizeof info; k++)
                snprintf(hex + 2 * k, 3, "%02x", ((unsigned char *)&info)[k]);
            hex[2 * sizeof info] = '\n';
            DWORD w;
            WriteFile(wr, hex, (DWORD)(2 * sizeof info + 1), &w, NULL);
            CloseHandle(wr);
            WaitForSingleObject(pi.hProcess, 10000);
            DWORD code = 99;
            GetExitCodeProcess(pi.hProcess, &code);
            printf("child exit code %lu\n", code);
            CloseHandle(pi.hThread);
            CloseHandle(pi.hProcess);
            memset(buf, 0, sizeof buf);
            SHOW("recv what the child sent", recv(d, buf, sizeof buf, 0));
            printf("  [%s]\n", buf);
        }
    }

    closesocket(u);
    closesocket(c);
    closesocket(d);
    closesocket(l);
    WSACloseEvent(ev);
    WSACleanup();
    return 0;
}
