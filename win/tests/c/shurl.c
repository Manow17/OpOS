/* URLs, file associations, QISearch and STRRET in shlwapi. */
// libs: shlwapi ole32 user32 uuid
#define COBJMACROS
#include <windows.h>
#include <shlwapi.h>
#include <shtypes.h>
#include <stdio.h>
#include <string.h>

/* A text with what is not ASCII as numbers. */
static void show(const wchar_t *s)
{
    printf(" [");
    for (; *s; s++)
        printf(*s < 0x7F ? "%lc" : "<%04x>", *s);
    printf("]\n");
}

static void escape(const wchar_t *url)
{
    static const DWORD FLAGS[] = {0, URL_ESCAPE_PERCENT, URL_ESCAPE_SEGMENT_ONLY, 0x00040000, 0x00080000};
    wchar_t out[600];
    int i;
    for (i = 0; i < 5; i++) {
        DWORD n = 600;
        HRESULT h;
        lstrcpyW(out, L"kept");
        h = UrlEscapeW(url, out, &n, FLAGS[i]);
        printf("%lx: %08lx %lu", FLAGS[i], h, n);
        show(out);
    }
}

static void unescape(const wchar_t *url)
{
    static const DWORD FLAGS[] = {0, URL_DONT_UNESCAPE_EXTRA_INFO, 0x00040000};
    wchar_t out[600];
    int i;
    for (i = 0; i < 3; i++) {
        DWORD n = 600;
        HRESULT h;
        lstrcpyW(out, L"kept");
        h = UrlUnescapeW((LPWSTR)url, out, &n, FLAGS[i]);
        printf("%lx: %08lx %lu", FLAGS[i], h, n);
        show(out);
    }
}

static void files(void)
{
    static const wchar_t *const URLS[] = {L"file:///c:/a/b", L"file://c:/a", L"file:///c|/a", L"file:c:/a", L"file://srv/shr/a", L"file:////srv/shr", L"file:///a%20b", L"file:///c:/a%2fb?x#y", L"http://a", L"c:\\a", L"file:", L"file:///", L"FILE:///C:/x", L"file:///c:/a%zz%4", L"file://localhost/c:/a", L"file://localhost/a", L"file:///c:/a#b", L"file:a/b", L"file://srv", L"file://srv/", L"file:\\\\\\c:\\a"};
    static const wchar_t *const PATHS[] = {L"c:\\a\\b", L"c:\\a b\\\xE4", L"c:/a", L"\\\\s\\t\\u", L"\\\\s", L"a", L"a\\b", L"\\a", L"", L"c:", L" c:\\a ", L"c:\\a%b#c?d&e+f;g=h@i[j]k{l}m^n`o~p!q$r(s)t'u,v", L"http://a", L"file:///c:/a"};
    wchar_t out[600], *made = NULL;
    HRESULT h;
    DWORD n;
    int i;
    for (i = 0; i < 21; i++) {
        n = 600;
        lstrcpyW(out, L"kept");
        h = PathCreateFromUrlW(URLS[i], out, &n, 0);
        printf("[%ls]: %08lx %lu [%ls]\n", URLS[i], h, n, out);
    }
    for (i = 0; i < 14; i++) {
        n = 600;
        lstrcpyW(out, L"kept");
        h = UrlCreateFromPathW(PATHS[i], out, &n, 0);
        printf("%d: %08lx %lu [%ls]\n", i, h, n, out);
    }
    for (i = 4; i < 8; i++) {
        n = i;
        lstrcpyW(out, L"kept");
        h = PathCreateFromUrlW(L"file:///c:/abc", out, &n, 0);
        printf("into %d: %08lx %lu [%ls]\n", i, h, n, out);
    }
    h = PathCreateFromUrlAlloc(L"file:///c:/a", &made, 0);
    printf("made: %08lx [%ls]\n", h, made);
    CoTaskMemFree(made);
}

static void associations(void)
{
    wchar_t out[300] = L"kept";
    DWORD n = 300, need;
    HRESULT h = AssocQueryStringW(ASSOCF_INIT_IGNOREUNKNOWN, ASSOCSTR_EXECUTABLE, L".zzzq", NULL, out, &n);
    HKEY key = (HKEY)(ULONG_PTR)5;
    printf("unknown: %08lx [%ls]\n", h, out);
    n = 300;
    h = AssocQueryStringW(0, ASSOCSTR_EXECUTABLE, L".txt", NULL, out, &n);
    printf("text: %08lx, the size counts the NUL: %d\n", h, n == (DWORD)lstrlenW(out) + 1);
    need = 0;
    h = AssocQueryStringW(0, ASSOCSTR_EXECUTABLE, L".txt", NULL, NULL, &need);
    printf("size: %08lx %d\n", h, need == n);
    need = 3;
    h = AssocQueryStringW(0, ASSOCSTR_EXECUTABLE, L".txt", NULL, out, &need);
    printf("small: %08lx %d %d\n", h, need == n, lstrlenW(out));
    need = 3;
    h = AssocQueryStringW(ASSOCF_NOTRUNCATE, ASSOCSTR_EXECUTABLE, L".txt", NULL, out, &need);
    printf("not cut: %08lx %d %d\n", h, need == n, lstrlenW(out));
    n = 300;
    lstrcpyW(out, L"kept");
    h = AssocQueryStringW(0, ASSOCSTR_EXECUTABLE, L"", NULL, out, &n);
    printf("nothing: %08lx [%ls]\n", h, out);
    h = AssocQueryStringW(0, 0, L".txt", NULL, out, &n);
    printf("no such string: %08lx [%ls]\n", h, out);
    h = AssocQueryKeyA(ASSOCF_INIT_IGNOREUNKNOWN, ASSOCKEY_APP, ".zzzq", NULL, &key);
    printf("key: %08lx %d\n", h, key == NULL);
}

static int refs;
static HRESULT STDMETHODCALLTYPE query(IUnknown *t, REFIID i, void **p) { (void)t; (void)i; (void)p; return E_NOINTERFACE; }
static ULONG STDMETHODCALLTYPE add(IUnknown *t) { (void)t; return ++refs; }
static ULONG STDMETHODCALLTYPE release(IUnknown *t) { (void)t; return --refs; }

static void search(void)
{
    static const IID *const ASKED[] = {&IID_IStream, &IID_IPersist, &IID_IUnknown, &IID_IDispatch};
    static const QITAB TABLE[] = {{&IID_IStream, 0}, {&IID_IPersist, sizeof(void *)}, {0, 0}};
    IUnknownVtbl table = {query, add, release};
    IUnknownVtbl *object[2];
    int i;
    object[0] = object[1] = &table;
    for (i = 0; i < 4; i++) {
        void *p = object;
        HRESULT h = QISearch(object, TABLE, ASKED[i], &p);
        printf("interface %d: %08lx, at %d, refs %d\n", i, h, p ? (int)((char *)p - (char *)object) : -1, refs);
    }
    printf("no pointer: %08lx\n", QISearch(object, TABLE, &IID_IStream, NULL));
}

static void strings(void)
{
    STRRET s;
    struct { ITEMIDLIST list; char text[20]; } item;
    wchar_t *w = NULL, out[20];
    char *a = NULL, narrow[20];
    HRESULT h;
    memset(&s, 0, sizeof s);
    s.uType = STRRET_CSTR;
    strcpy(s.cStr, "hello");
    h = StrRetToStrW(&s, NULL, &w);
    printf("own text: %08lx [%ls]\n", h, w);
    CoTaskMemFree(w);
    h = StrRetToBufW(&s, NULL, out, 3);
    printf("cut: %08lx [%ls]\n", h, out);
    h = StrRetToBufA(&s, NULL, narrow, 20);
    printf("ANSI: %08lx [%s]\n", h, narrow);
    s.uType = STRRET_WSTR;
    SHStrDupW(L"wide", &s.pOleStr);
    h = StrRetToStrW(&s, NULL, &w);
    printf("pointer: %08lx [%ls] taken: %d\n", h, w, s.pOleStr == NULL);
    CoTaskMemFree(w);
    h = StrRetToBufW(&s, NULL, out, 20);
    printf("null: %08lx [%ls]\n", h, out);
    h = StrRetToStrW(&s, NULL, &w);
    printf("null: %08lx %d\n", h, w == NULL);
    s.uType = STRRET_WSTR;
    SHStrDupW(L"wide", &s.pOleStr);
    h = StrRetToStrA(&s, NULL, &a);
    printf("to ANSI: %08lx [%s]\n", h, a);
    CoTaskMemFree(a);
    memset(&item, 0, sizeof item);
    strcpy((char *)&item + 4, "offset");
    s.uType = STRRET_OFFSET;
    s.uOffset = 4;
    h = StrRetToBufW(&s, (PCUITEMID_CHILD)&item, out, 20);
    printf("in the item: %08lx [%ls]\n", h, out);
    s.uType = 9;
    h = StrRetToBufW(&s, NULL, out, 20);
    printf("no such kind: %08lx [%ls]\n", h, out);
}

int main(void)
{
    static const wchar_t *const URLS[] = {L"", L"a b?c d", L"a#b c?d e", L"http://h", L"http://h y/a b#c d?e f", L"HTTP://H/%20 x", L"http:\\\\h\\a b\\c?d\\e", L"http:a/b c", L"file:/a b", L"file:///c:/a b#c d?e", L"mailto:a b?c d#e", L"zz://h y/a b\\c", L"zz:a/b\\c", L"x:a\\b", L"\\a b", L"\xE9\x20AC", L"a !\"$%&'()*+,-./09:;<=>@AZ[\\]^_`az{|}~"};
    static const wchar_t *const ESCAPED[] = {L"a%20b", L"%41%zz%4", L"%c3%a9", L"%e4", L"a%20b#c%20d?e%20f", L"a+b", L"%", L"%00a", L"%25%32%30", L"%e2%82"};
    wchar_t text[20] = L"a%20b";
    char narrow[40];
    DWORD n;
    HRESULT h;
    int i;
    for (i = 0; i < 17; i++)
        escape(URLS[i]);
    for (i = 0; i < 10; i++)
        unescape(ESCAPED[i]);
    h = UrlUnescapeW(text, NULL, NULL, URL_UNESCAPE_INPLACE);
    printf("in place: %08lx [%ls]\n", h, text);
    for (i = 0; i < 7; i++) {
        n = i;
        lstrcpyW(text, L"kept");
        h = UrlEscapeW(L"a b", text, &n, 0);
        printf("into %d: %08lx %lu [%ls]\n", i, h, n, text);
    }
    n = 40;
    h = UrlEscapeA("a \xE4", narrow, &n, 0);
    printf("ANSI: %08lx %lu [%s]\n", h, n, narrow);
    files();
    associations();
    search();
    strings();
    return 0;
}
