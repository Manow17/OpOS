/* OLE's small parts that programs with windows use: drop targets, storage
   media given back, bind contexts. The window is never shown. */
// libs: ole32 user32 uuid
#define COBJMACROS
#include <windows.h>
#include <ole2.h>
#include <stdio.h>
#include <string.h>

typedef struct { IDropTargetVtbl *table; LONG refs; } Target;

static HRESULT STDMETHODCALLTYPE query(IDropTarget *t, REFIID id, void **out)
{
    if (IsEqualIID(id, &IID_IUnknown) || IsEqualIID(id, &IID_IDropTarget)) {
        *out = t;
        IDropTarget_AddRef(t);
        return S_OK;
    }
    *out = NULL;
    return E_NOINTERFACE;
}
static ULONG STDMETHODCALLTYPE add(IDropTarget *t) { return (ULONG)++((Target *)t)->refs; }
static ULONG STDMETHODCALLTYPE rel(IDropTarget *t) { return (ULONG)--((Target *)t)->refs; }
static HRESULT STDMETHODCALLTYPE enter(IDropTarget *t, IDataObject *d, DWORD k, POINTL p, DWORD *e) { return S_OK; }
static HRESULT STDMETHODCALLTYPE over(IDropTarget *t, DWORD k, POINTL p, DWORD *e) { return S_OK; }
static HRESULT STDMETHODCALLTYPE leave(IDropTarget *t) { return S_OK; }
static HRESULT STDMETHODCALLTYPE drop(IDropTarget *t, IDataObject *d, DWORD k, POINTL p, DWORD *e) { return S_OK; }
static IDropTargetVtbl table = {query, add, rel, enter, over, leave, drop};

static void drops(void)
{
    Target t = {&table, 1}, u = {&table, 1};
    IDropTarget *a = (IDropTarget *)&t, *b = (IDropTarget *)&u;
    HRESULT r;
    HWND h = CreateWindowExA(0, "STATIC", "", WS_POPUP, 0, 0, 10, 10, NULL, NULL, NULL, NULL);
    r = RegisterDragDrop(h, a);
    printf("before OleInitialize: %08lx\n", r);
    CoInitializeEx(NULL, COINIT_APARTMENTTHREADED);
    r = RegisterDragDrop(h, a);
    printf("only CoInitialize: %08lx\n", r);
    OleInitialize(NULL);
    r = RegisterDragDrop(h, NULL);
    printf("no target: %08lx\n", r);
    r = RegisterDragDrop(NULL, a);
    printf("no window: %08lx\n", r);
    r = RegisterDragDrop((HWND)(ULONG_PTR)0x123456, a);
    printf("wrong window: %08lx\n", r);
    r = RevokeDragDrop(h);
    printf("not registered: %08lx\n", r);
    r = RegisterDragDrop(h, a);
    printf("registered: %08lx, references more %d\n", r, t.refs > 1);
    r = RegisterDragDrop(h, b);
    printf("again: %08lx\n", r);
    printf("the other's references: %ld\n", u.refs);
    r = RevokeDragDrop(h);
    printf("revoked: %08lx, references %ld\n", r, t.refs);
    r = RevokeDragDrop(h);
    printf("twice: %08lx\n", r);
    r = RevokeDragDrop((HWND)(ULONG_PTR)0x123456);
    printf("wrong window: %08lx\n", r);
    r = RegisterDragDrop(h, a);
    printf("registered: %08lx\n", r);
    DestroyWindow(h);
    r = RevokeDragDrop(h);
    printf("window gone: %08lx\n", r);
    OleUninitialize();
    CoUninitialize();
}

static void media(void)
{
    STGMEDIUM m;
    Target t = {&table, 5};
    IStream *s;
    char path[MAX_PATH], file[MAX_PATH];
    WCHAR w[MAX_PATH];
    HGLOBAL g;
    ULONG n;

    OleInitialize(NULL);
    memset(&m, 0xAA, sizeof m);
    m.tymed = TYMED_NULL;
    m.pUnkForRelease = NULL;
    ReleaseStgMedium(&m);
    printf("null: tymed %lu\n", m.tymed);

    m.tymed = TYMED_HGLOBAL;
    m.hGlobal = GlobalAlloc(GMEM_MOVEABLE, 10);
    ReleaseStgMedium(&m);
    printf("global: tymed %lu, handle kept %d\n", m.tymed, m.hGlobal != NULL);

    m.tymed = TYMED_HGLOBAL;
    m.hGlobal = g = GlobalAlloc(GMEM_MOVEABLE, 10);
    m.pUnkForRelease = (IUnknown *)&t;
    ReleaseStgMedium(&m);
    printf("somebody's global: tymed %lu, references %ld, its owner still named %d, still there %d\n", m.tymed, t.refs, m.pUnkForRelease != NULL,
           (int)GlobalSize(g) >= 10);
    GlobalFree(g);

    CreateStreamOnHGlobal(NULL, TRUE, &s);
    IStream_AddRef(s);
    m.tymed = TYMED_ISTREAM;
    m.pstm = s;
    m.pUnkForRelease = (IUnknown *)&t;
    ReleaseStgMedium(&m);
    printf("somebody's stream: tymed %lu, references %ld", m.tymed, t.refs);
    n = IStream_Release(s);
    printf(", the stream's left %lu\n", n);

    GetTempPathA(MAX_PATH, path);
    GetTempFileNameA(path, "ole", 0, file);
    MultiByteToWideChar(CP_ACP, 0, file, -1, w, MAX_PATH);
    m.tymed = TYMED_FILE;
    m.lpszFileName = (LPOLESTR)CoTaskMemAlloc(sizeof(WCHAR) * (wcslen(w) + 1));
    wcscpy(m.lpszFileName, w);
    m.pUnkForRelease = NULL;
    ReleaseStgMedium(&m);
    printf("file: tymed %lu, there %d\n", m.tymed, GetFileAttributesA(file) != INVALID_FILE_ATTRIBUTES);
    ReleaseStgMedium(NULL);
    OleUninitialize();
}

static void contexts(void)
{
    IBindCtx *b = NULL;
    IUnknown *u = NULL;
    IEnumString *e = NULL;
    Target t = {&table, 1}, v = {&table, 1};
    BIND_OPTS o = {sizeof o};
    BIND_OPTS2 o2 = {sizeof o2};
    HRESULT r;
    ULONG n;

    r = CreateBindCtx(0, NULL);
    printf("no place: %08lx\n", r);
    r = CreateBindCtx(1, &b);
    printf("reserved: %08lx\n", r);
    r = CreateBindCtx(0, &b);
    printf("made: %08lx\n", r);
    r = IBindCtx_GetBindOptions(b, &o);
    printf("options: %08lx", r);
    printf(" size %lu flags %lx mode %lx deadline %lu\n", o.cbStruct, o.grfFlags, o.grfMode, o.dwTickCountDeadline);
    r = IBindCtx_GetBindOptions(b, (BIND_OPTS *)&o2);
    printf("larger options: %08lx", r);
    printf(" size %lu track %lx context %lx locale %d server %d\n", o2.cbStruct, o2.dwTrackFlags, o2.dwClassContext, o2.locale == GetThreadLocale(),
           o2.pServerInfo != NULL);
    o.grfMode = STGM_READ;
    o.dwTickCountDeadline = 5;
    r = IBindCtx_SetBindOptions(b, &o);
    printf("set: %08lx", r);
    o.grfMode = 99;
    IBindCtx_GetBindOptions(b, &o);
    printf(" mode %lx deadline %lu\n", o.grfMode, o.dwTickCountDeadline);
    r = IBindCtx_GetObjectParam(b, (LPOLESTR)L"one", &u);
    printf("no such parameter: %08lx\n", r);
    r = IBindCtx_RegisterObjectParam(b, (LPOLESTR)L"one", (IUnknown *)&t);
    printf("a parameter: %08lx, references %ld\n", r, t.refs);
    r = IBindCtx_RegisterObjectParam(b, (LPOLESTR)L"ONE", (IUnknown *)&v);
    printf("another in its place: %08lx, references %ld", r, v.refs);
    printf(" %ld\n", t.refs);
    r = IBindCtx_GetObjectParam(b, (LPOLESTR)L"One", &u);
    printf("got: %08lx", r);
    printf(" the second %d, references %ld\n", u == (IUnknown *)&v, v.refs);
    r = IBindCtx_EnumObjectParam(b, &e);
    printf("listed: %08lx\n", r);
    r = IBindCtx_RevokeObjectParam(b, (LPOLESTR)L"one");
    printf("taken away: %08lx, references %ld\n", r, v.refs);
    r = IBindCtx_RevokeObjectParam(b, (LPOLESTR)L"one");
    printf("twice: %08lx\n", r);
    r = IBindCtx_RegisterObjectBound(b, (IUnknown *)&t);
    printf("bound: %08lx", r);
    r = IBindCtx_RegisterObjectBound(b, (IUnknown *)&t);
    printf(" %08lx, references %ld\n", r, t.refs);
    r = IBindCtx_RevokeObjectBound(b, (IUnknown *)&t);
    printf("one less: %08lx, references %ld\n", r, t.refs);
    r = IBindCtx_RevokeObjectBound(b, (IUnknown *)&v);
    printf("not bound: %08lx\n", r);
    r = IBindCtx_RegisterObjectBound(b, NULL);
    printf("nothing bound: %08lx\n", r);
    r = IBindCtx_ReleaseBoundObjects(b);
    printf("all given back: %08lx, references %ld\n", r, t.refs);
    IBindCtx_RegisterObjectBound(b, (IUnknown *)&t);
    IBindCtx_RegisterObjectParam(b, (LPOLESTR)L"p", (IUnknown *)&v);
    n = IBindCtx_Release(b);
    printf("released: %lu, references", n);
    printf(" %ld %ld\n", t.refs, v.refs);
}

int main(void)
{
    drops();
    media();
    contexts();
    return 0;
}
