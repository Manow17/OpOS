/* What the tests of apartments and marshaling share: a line for each call
   with its HRESULT, and threads one after another. */
#define _CRT_SECURE_NO_WARNINGS
#define COBJMACROS
#define INITGUID
#include <windows.h>
#include <objbase.h>
#include <ole2.h>
#include <stdio.h>

#ifdef __MINGW32__
/* In its ole32, but not in its headers. */
typedef struct CO_MTA_USAGE_COOKIE__ *CO_MTA_USAGE_COOKIE;
HRESULT WINAPI CoIncrementMTAUsage(CO_MTA_USAGE_COOKIE *);
HRESULT WINAPI CoDecrementMTAUsage(CO_MTA_USAGE_COOKIE);
HRESULT WINAPI CoWaitForMultipleObjects(DWORD, DWORD, ULONG, const HANDLE *, LPDWORD);
HRESULT WINAPI CoAllowUnmarshalerCLSID(REFCLSID);
#define CWMO_DISPATCH_CALLS 1
#define CWMO_DISPATCH_WINDOW_MESSAGES 2
#endif

/* A GUID some SDKs lack, under a name of our own. */
#define NAMED(name, a, b, c, d0, d1, d2, d3, d4, d5, d6, d7) static const GUID name = { a, b, c, { d0, d1, d2, d3, d4, d5, d6, d7 } }
NAMED(ID_AGILE, 0x94EA2B94, 0xE9CC, 0x49E0, 0xC0, 0xFF, 0xEE, 0x64, 0xCA, 0x8F, 0x5B, 0x90);
NAMED(ID_NO_MARSHAL, 0xECC8691B, 0xC1DB, 0x4DC0, 0x85, 0x5E, 0x65, 0xF6, 0xC5, 0x51, 0xAF, 0x49);
NAMED(ID_NULL, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0);
/* An interface nobody else knows. */
NAMED(ID_OWN, 0x6F70A001, 0x70F0, 0x4C1D, 0x9A, 0x11, 0x4F, 0x70, 0x4F, 0x53, 0x00, 0x08);

/* Neither NULL nor an object: what an output is before the call. */
#define JUNK ((void *)5)

#define TRY(call) \
    do { \
        HRESULT hr_ = (HRESULT)(call); \
        printf("%-62s %08lX\n", #call, (unsigned long)hr_); \
    } while (0)

static __inline const char *place(const void *p)
{
    return p == NULL ? "NULL" : p == JUNK ? "untouched" : "set";
}

/* Runs a function on a thread of its own, to its end. */
static __inline void on_thread(LPTHREAD_START_ROUTINE run, void *arg)
{
    HANDLE t = CreateThread(NULL, 0, run, arg, 0, NULL);
    WaitForSingleObject(t, INFINITE);
    CloseHandle(t);
}
