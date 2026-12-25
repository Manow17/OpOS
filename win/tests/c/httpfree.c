/* A program frees winhttp.dll and wininet.dll as soon as it is told that its
 * request is no more, while the DLL's own thread is still in that callback:
 * it must have a DLL to come back to. */
// libs: ws2_32
#include "helpers/httpsite.h"
#include <winhttp.h>

#define QUIET 0x84000000 /* INTERNET_FLAG_RELOAD, _NO_CACHE_WRITE */

static HANDLE at_the_end, back;
static BOOL (WINAPI *shut)(HINTERNET);
static HINTERNET all[3];

/* The numbers of what is told are others in each DLL. */
static void hear(DWORD_PTR context, DWORD status, DWORD ready, DWORD closing)
{
    int i;
    if (status == ready && all[0]) {
        for (i = 0; i < 3; i++)
            shut(all[i]);
        all[0] = NULL;
    }
    if (status == closing && context == 7) {
        SetEvent(at_the_end);
        /* The DLL is freed meanwhile. */
        WaitForSingleObject(back, 5000);
    }
}

static void CALLBACK hear_http(HINTERNET h, DWORD_PTR context, DWORD status, LPVOID info, DWORD len)
{
    (void)h;
    (void)info;
    (void)len;
    hear(context, status, WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE, WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING);
}

static void CALLBACK hear_inet(HINTERNET h, DWORD_PTR context, DWORD status, LPVOID info, DWORD len)
{
    (void)h;
    (void)info;
    (void)len;
    hear(context, status, 100, 70); /* INTERNET_STATUS_REQUEST_COMPLETE, _HANDLE_CLOSING */
}

static void finish(HMODULE dll, const char *name)
{
    printf("%s: the end came %d", name, WaitForSingleObject(at_the_end, 10000) == WAIT_OBJECT_0);
    printf(", freed %d", FreeLibrary(dll));
    SetEvent(back);
    Sleep(300);
    printf(", and all is well\n");
    site_asked();
}

static void http(void)
{
    HMODULE dll = LoadLibraryW(L"winhttp.dll");
    HINTERNET (WINAPI *open)(LPCWSTR, DWORD, LPCWSTR, LPCWSTR, DWORD) = (void *)GetProcAddress(dll, "WinHttpOpen");
    HINTERNET (WINAPI *join)(HINTERNET, LPCWSTR, INTERNET_PORT, DWORD) = (void *)GetProcAddress(dll, "WinHttpConnect");
    HINTERNET (WINAPI *request)(HINTERNET, LPCWSTR, LPCWSTR, LPCWSTR, LPCWSTR, LPCWSTR *, DWORD) = (void *)GetProcAddress(dll, "WinHttpOpenRequest");
    WINHTTP_STATUS_CALLBACK (WINAPI *tell)(HINTERNET, WINHTTP_STATUS_CALLBACK, DWORD, DWORD_PTR) = (void *)GetProcAddress(dll, "WinHttpSetStatusCallback");
    BOOL (WINAPI *send_it)(HINTERNET, LPCWSTR, DWORD, LPVOID, DWORD, DWORD, DWORD_PTR) = (void *)GetProcAddress(dll, "WinHttpSendRequest");
    shut = (void *)GetProcAddress(dll, "WinHttpCloseHandle");
    all[2] = open(L"tester", WINHTTP_ACCESS_TYPE_NO_PROXY, NULL, NULL, WINHTTP_FLAG_ASYNC);
    all[1] = join(all[2], L"127.0.0.1", site_port, 0);
    all[0] = request(all[1], L"GET", L"/hello", NULL, NULL, NULL, 0);
    tell(all[0], hear_http, WINHTTP_CALLBACK_FLAG_ALL_NOTIFICATIONS, 0);
    printf("send %d\n", send_it(all[0], NULL, 0, NULL, 0, 0, 7));
    finish(dll, "winhttp");
}

static void inet(void)
{
    typedef void (CALLBACK *Hear)(HINTERNET, DWORD_PTR, DWORD, LPVOID, DWORD);
    HMODULE dll = LoadLibraryW(L"wininet.dll");
    HINTERNET (WINAPI *open)(LPCSTR, DWORD, LPCSTR, LPCSTR, DWORD) = (void *)GetProcAddress(dll, "InternetOpenA");
    HINTERNET (WINAPI *join)(HINTERNET, LPCSTR, WORD, LPCSTR, LPCSTR, DWORD, DWORD, DWORD_PTR) = (void *)GetProcAddress(dll, "InternetConnectA");
    HINTERNET (WINAPI *request)(HINTERNET, LPCSTR, LPCSTR, LPCSTR, LPCSTR, LPCSTR *, DWORD, DWORD_PTR) = (void *)GetProcAddress(dll, "HttpOpenRequestA");
    Hear (WINAPI *tell)(HINTERNET, Hear) = (void *)GetProcAddress(dll, "InternetSetStatusCallbackA");
    BOOL (WINAPI *send_it)(HINTERNET, LPCSTR, DWORD, LPVOID, DWORD) = (void *)GetProcAddress(dll, "HttpSendRequestA");
    BOOL ok;
    DWORD error;
    shut = (void *)GetProcAddress(dll, "InternetCloseHandle");
    all[2] = open("tester", 1, NULL, NULL, 0x10000000); /* INTERNET_OPEN_TYPE_DIRECT, INTERNET_FLAG_ASYNC */
    all[1] = join(all[2], "127.0.0.1", site_port, NULL, NULL, 3, 0, 0); /* INTERNET_SERVICE_HTTP */
    all[0] = request(all[1], "GET", "/hello", NULL, NULL, NULL, QUIET, 7);
    tell(all[0], hear_inet);
    ok = send_it(all[0], NULL, 0, NULL, 0);
    error = GetLastError();
    printf("send %d, %lu\n", ok, error);
    finish(dll, "wininet");
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    site_open();
    at_the_end = CreateEventW(NULL, FALSE, FALSE, NULL);
    back = CreateEventW(NULL, FALSE, FALSE, NULL);
    http();
    inet();
    return 0;
}
