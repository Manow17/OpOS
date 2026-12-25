/* Error objects, arguments of a call by position, colours, and what happens
 * without type libraries.
 */
// libs: oleaut32 ole32 user32
#define COBJMACROS
#include <windows.h>
#include <oleauto.h>
#include <olectl.h>
#include <stdio.h>

static const GUID UNKNOWN = {0x00000000, 0, 0, {0xC0, 0, 0, 0, 0, 0, 0, 0x46}};
static const GUID DISPATCH = {0x00020400, 0, 0, {0xC0, 0, 0, 0, 0, 0, 0, 0x46}};
static const GUID READER = {0x1CF2B120, 0x547D, 0x101B, {0x8E, 0x65, 0x08, 0x00, 0x2B, 0x2B, 0xD1, 0x19}};

static DWORD WINAPI other_thread(void *unused)
{
    IErrorInfo *e = NULL;
    HRESULT h = GetErrorInfo(0, &e);
    (void)unused;
    printf("another thread: %lx %d\n", h, e == NULL);
    return 0;
}

static void text(const char *what, HRESULT h, BSTR s)
{
    printf("%s %lx [%ls]\n", what, h, s ? s : L"null");
    SysFreeString(s);
}

static void say(IErrorInfo *e)
{
    BSTR s = NULL;
    DWORD context = 9;
    GUID g;
    HRESULT h = IErrorInfo_GetSource(e, &s);
    text("source", h, s);
    s = NULL;
    h = IErrorInfo_GetDescription(e, &s);
    text("description", h, s);
    s = NULL;
    h = IErrorInfo_GetHelpFile(e, &s);
    text("help file", h, s);
    h = IErrorInfo_GetHelpContext(e, &context);
    printf("context %lx %lu, ", h, context);
    h = IErrorInfo_GetGUID(e, &g);
    printf("interface %lx %lx\n", h, g.Data1);
}

static void objects(void)
{
    ICreateErrorInfo *make = NULL;
    IErrorInfo *e = NULL, *same = NULL;
    IUnknown *u = NULL;
    HANDLE thread;
    HRESULT h = GetErrorInfo(0, &e);

    printf("none: %lx %d, ", h, e == NULL);
    h = GetErrorInfo(1, &e);
    printf("reserved %lx, ", h);
    h = CreateErrorInfo(&make);
    printf("new %lx, ", h);
    h = ICreateErrorInfo_QueryInterface(make, &READER, (void **)&e);
    printf("reader %lx, ", h);
    h = ICreateErrorInfo_QueryInterface(make, &UNKNOWN, (void **)&u);
    printf("unknown %lx, ", h);
    IUnknown_Release(u);
    h = ICreateErrorInfo_QueryInterface(make, &DISPATCH, (void **)&u);
    printf("dispatch %lx %d\n", h, u == NULL);
    say(e);
    ICreateErrorInfo_SetSource(make, (LPOLESTR)L"src");
    ICreateErrorInfo_SetDescription(make, (LPOLESTR)L"what");
    ICreateErrorInfo_SetHelpFile(make, (LPOLESTR)L"h.chm");
    ICreateErrorInfo_SetHelpContext(make, 7);
    ICreateErrorInfo_SetGUID(make, &DISPATCH);
    say(e);
    h = SetErrorInfo(1, e);
    printf("reserved %lx, ", h);
    h = SetErrorInfo(0, e);
    printf("set %lx\n", h);
    thread = CreateThread(NULL, 0, other_thread, NULL, 0, NULL);
    WaitForSingleObject(thread, INFINITE);
    CloseHandle(thread);
    h = GetErrorInfo(0, &same);
    printf("taken %lx, the same %d, ", h, same == e);
    IErrorInfo_Release(same);
    h = GetErrorInfo(0, &same);
    printf("again %lx, ", h);
    SetErrorInfo(0, e);
    SetErrorInfo(0, NULL);
    h = GetErrorInfo(0, &same);
    printf("cleared %lx\n", h);
    IErrorInfo_Release(e);
    printf("left over: %lu\n", ICreateErrorInfo_Release(make));
}

static void arguments(void)
{
    VARIANT given[2], v;
    DISPPARAMS params = {given, NULL, 2, 0};
    UINT wrong = 9;
    HRESULT h;

    given[0].vt = VT_I4;
    given[0].lVal = 5;
    given[1].vt = VT_BSTR;
    given[1].bstrVal = SysAllocString(L"7");
    VariantInit(&v);
    h = DispGetParam(&params, 0, VT_I4, &v, &wrong);
    printf("first %lx %ld, ", h, v.lVal);
    h = DispGetParam(&params, 1, VT_BSTR, &v, &wrong);
    printf("second %lx %ls, ", h, v.bstrVal);
    VariantClear(&v);
    h = DispGetParam(&params, 2, VT_I4, &v, &wrong);
    printf("third %lx %u, ", h, wrong);
    SysFreeString(given[1].bstrVal);
    given[1].bstrVal = SysAllocString(L"zz");
    h = DispGetParam(&params, 0, VT_I4, &v, &wrong);
    printf("no number %lx %u\n", h, wrong);
    SysFreeString(given[1].bstrVal);
}

/* A thread has one, whichever DLL is asked. */
static void of_ole32(void)
{
    typedef HRESULT(WINAPI * Create)(ICreateErrorInfo **);
    typedef HRESULT(WINAPI * Set)(ULONG, IErrorInfo *);
    typedef HRESULT(WINAPI * Get)(ULONG, IErrorInfo **);
    HMODULE m = LoadLibraryA("ole32.dll");
    Create create = (Create)(void *)GetProcAddress(m, "CreateErrorInfo");
    Set set = (Set)(void *)GetProcAddress(m, "SetErrorInfo");
    Get get = (Get)(void *)GetProcAddress(m, "GetErrorInfo");
    ICreateErrorInfo *made = NULL;
    IErrorInfo *e = NULL, *seen = NULL;
    HRESULT h = create(&made);
    ICreateErrorInfo_QueryInterface(made, &READER, (void **)&e);
    printf("ole32: made %lx", h);
    h = set(0, e);
    printf(", set %lx", h);
    h = GetErrorInfo(0, &seen);
    printf(", got from oleaut32 %lx, the same %d", h, seen == e);
    IErrorInfo_Release(seen);
    h = get(0, &seen);
    printf(", again %lx %d\n", h, seen == NULL);
    IErrorInfo_Release(e);
    ICreateErrorInfo_Release(made);
}

int main(void)
{
    static const OLE_COLOR COLOURS[] = {0, 0x123456, 0x80000005, 0x80000050, 0x01000007, 0x02123456, 0x05000000, 0x10000003};
    ITypeLib *library = NULL;
    HRESULT h;
    int i;

    objects();
    of_ole32();
    arguments();
    for (i = 0; i < 8; i++) {
        COLORREF rgb = 0xDEAD;
        h = OleTranslateColor(COLOURS[i], 0, &rgb);
        printf("%lx: %lx ", COLOURS[i], h);
        if (COLOURS[i] == 0x80000005) {
            printf("the window's %d\n", rgb == GetSysColor(COLOR_WINDOW));
        } else {
            printf("%lx\n", rgb);
        }
    }
    h = LoadTypeLib(L"nothere.tlb", &library);
    printf("no library: %lx %d, ", h, library == NULL);
    h = LoadTypeLib(NULL, &library);
    printf("no name %lx, ", h);
    h = LoadRegTypeLib(&READER, 1, 0, 0, &library);
    printf("not registered %lx, ", h);
    h = RegisterTypeLib(NULL, (LPOLESTR)L"x", NULL);
    printf("nothing to register %lx\n", h);
    return 0;
}
