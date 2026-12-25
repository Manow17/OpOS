/* pdh: a query without counters, and names no computer has. */
// libs: pdh
#include <windows.h>
#include <stdio.h>
#include <pdh.h>

#define SHOW(call) shown(#call, (unsigned long)(call))

static void shown(const char *what, unsigned long result)
{
    char name[40];
    int i;
    for (i = 0; i < 39 && what[i] && what[i] != '('; i++)
        name[i] = what[i];
    name[i] = 0;
    printf("%s: %08lx\n", name, result);
}

int main(void)
{
    static const WCHAR *const paths[] = {L"\\No Such Object\\None", L"\\No Such Object(x)\\None", L"\\No Such Object(x#1)\\None", L"\\No Such Object()\\None",
                                         L"\\No Such Object(x\\None", L"\\No Such Object\\", L"\\No Such Object\\a\\b", L"\\No Such Object(x)y\\None",
                                         L"\\No Such Object", L"No Such Object\\None", L"nonsense", L"\\", L""};
    HANDLE q = NULL, c = NULL;
    PDH_FMT_COUNTERVALUE v;
    DWORD n = 0, i;
    PDH_STATUS s = PdhOpenQueryW(NULL, 7, &q), e;
    printf("open: %08lx, a handle %d\n", (unsigned long)s, q != NULL);
    for (i = 0; i < 13; i++) {
        s = PdhAddCounterW(q, paths[i], 0, &c);
        e = PdhAddEnglishCounterW(q, paths[i], 0, &c);
        printf("%ls: %08lx %08lx\n", paths[i], (unsigned long)s, (unsigned long)e);
    }
    SHOW(PdhAddCounterA(q, "\\No Such Object\\None", 0, &c));
    SHOW(PdhAddCounterW(q, NULL, 0, &c));
    SHOW(PdhAddCounterW(q, paths[0], 0, NULL));
    SHOW(PdhAddCounterW(NULL, paths[0], 0, &c));
    SHOW(PdhAddCounterW(NULL, L"nonsense", 0, &c));
    SHOW(PdhCollectQueryData(q));
    SHOW(PdhCloseQuery(q));
    SHOW(PdhCloseQuery(q));
    SHOW(PdhCollectQueryData(q));
    SHOW(PdhCollectQueryData(NULL));
    SHOW(PdhCollectQueryDataEx(NULL, 1, NULL));
    SHOW(PdhCloseQuery((HANDLE)(ULONG_PTR)0x1234));
    SHOW(PdhRemoveCounter(NULL));
    SHOW(PdhGetFormattedCounterValue(NULL, PDH_FMT_LONG, NULL, &v));
    SHOW(PdhGetFormattedCounterValue(NULL, PDH_FMT_LONG, NULL, NULL));
    SHOW(PdhGetFormattedCounterValue(NULL, 0, NULL, &v));
    SHOW(PdhGetFormattedCounterArrayW(NULL, PDH_FMT_LONG, &n, &n, NULL));
    SHOW(PdhGetFormattedCounterArrayA(NULL, PDH_FMT_LONG, &n, &n, NULL));
    SHOW(PdhOpenQueryW(NULL, 0, NULL));
    SHOW(PdhOpenQueryW(L"C:\\nosuchlog.blg", 0, &q));
    return 0;
}
