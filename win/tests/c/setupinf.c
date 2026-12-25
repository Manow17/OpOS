/* INF files: sections, keys and values, quotes, comments, joined lines,
 * strings, the errors of wrong ones. */
// libs: setupapi
#include <windows.h>
#include <setupapi.h>
#include <stdio.h>
#include <string.h>

#define VERSION "[Version]\nSignature=\"$Windows NT$\"\n"

static char path[MAX_PATH];

static HINF opened(const char *text, size_t size, DWORD style, UINT *line)
{
    HANDLE file = CreateFileA(path, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, NULL);
    DWORD n;
    WriteFile(file, text, (DWORD)size, &n, NULL);
    CloseHandle(file);
    *line = 77;
    SetLastError(1234);
    return SetupOpenInfFileA(path, NULL, style, line);
}

static void fields(INFCONTEXT *line)
{
    char text[300];
    DWORD i, n, count = SetupGetFieldCount(line);
    printf(" ");
    for (i = 0; i <= count + 1; i++) {
        n = 99;
        SetLastError(1234);
        if (SetupGetStringFieldA(line, i, text, sizeof text, &n)) {
            printf(" [%s]%s", text, n == strlen(text) + 1 ? "" : "!");
        } else {
            printf(" %lx", GetLastError());
        }
    }
    printf("\n");
}

static void show(const char *what, const char *text, DWORD style)
{
    UINT wrong;
    HINF inf = opened(text, strlen(text), style, &wrong);
    DWORD error = GetLastError();
    INFCONTEXT line;
    BOOL more;

    printf("%s: %d %lx at %u\n", what, inf != INVALID_HANDLE_VALUE, error, wrong);
    if (inf == INVALID_HANDLE_VALUE) {
        return;
    }
    for (more = SetupFindFirstLineA(inf, "s", NULL, &line); more; more = SetupFindNextLine(&line, &line)) {
        fields(&line);
    }
    SetupCloseInfFile(inf);
}

static void texts(void)
{
    show("plain", VERSION "[s]\r\na=1\r\nb=2", INF_STYLE_WIN4);
    show("quotes", VERSION "[s]\n\"q , n\", \" x \" , 12\na=x\"y z\"w,\"a\" \"b\"\n\"k=k\"=\"say \"\"hi\"\"\"\na=\"open\nb=2\n", INF_STYLE_WIN4);
    show("blanks", VERSION "  [s]\n a  b  =  c  d , e\t\n\n[ s ]\nlost=1\n", INF_STYLE_WIN4);
    show("comments", VERSION "[s] ; s\na=1;2\n;b=1\n  ; c\nd=\";x\";y\n", INF_STYLE_WIN4);
    show("joined", VERSION "[s]\na=one, \\\n  two\nb=one\\\ntwo\nc=one,\\ ; hi\ntwo\nd=c:\\x,z\\ q\ne=\"in\\\nf=end\\\n", INF_STYLE_WIN4);
    show("no key, no value", VERSION "[s]\nlonely\na b,c d\n=x\ny=\n,,\n=\nz=1,2,\na=b=c\n", INF_STYLE_WIN4);
    show("strings", VERSION "[s]\n%x%=%X%,%y %,50%,%%x%%,a%x%b%x%,\"%x%\",%none%\na=%list%,%nested%\n"
                            "[Strings]\nx=\"X\"\nlist=\"a,b\"\nnested=%x%\n", INF_STYLE_WIN4);
    show("in two parts", VERSION "[s]\na=1\n[t]\nz=1\n[S] and more\nb=2\n", INF_STYLE_WIN4);
    show("to the end mark", VERSION "[s]\na=1\n\x1a" "b=2\n", INF_STYLE_WIN4);
    show("nothing", "", INF_STYLE_WIN4);
    show("no version", "[s]\na=1\n", INF_STYLE_WIN4);
    show("old", "[s]\na=1\n", INF_STYLE_OLDNT);
    show("new as old", VERSION, INF_STYLE_OLDNT);
    show("another signature", "[Version]\nSignature=\"$Other$\"\n", INF_STYLE_WIN4);
    show("chicago", "[version]\nsignature=$chicago$\n[s]\na=1\n", INF_STYLE_WIN4);
    show("text first", "; first\na=1\n" VERSION, INF_STYLE_WIN4);
    show("open section", VERSION "[s\na=1\n", INF_STYLE_WIN4);
}

static void wide(void)
{
    static const WCHAR TEXT_W[] = L"\xfeff[Version]\r\nSignature=\"$Windows NT$\"\r\n[s]\r\na=\x4e2d\r\n";
    UINT wrong;
    HINF inf = opened((const char *)TEXT_W, sizeof TEXT_W - sizeof(WCHAR), INF_STYLE_WIN4, &wrong);
    INFCONTEXT line;
    WCHAR text[10] = L"";
    BOOL ok = SetupFindFirstLineW(inf, L"s", L"A", &line);

    printf("in UTF-16: %d", ok);
    ok = SetupGetStringFieldW(&line, 1, text, 10, NULL);
    printf(" %d %x %x\n", ok, text[0], text[1]);
    SetupCloseInfFile(inf);
}

static void found(void)
{
    static const char TEXT_A[] = VERSION "Class=Net\n[s]\nkey=0x10,-5,12,,abc\nother=1\nKEY=second\n[empty]\n";
    UINT wrong;
    HINF inf = opened(TEXT_A, sizeof TEXT_A - 1, INF_STYLE_WIN4, &wrong), again;
    INFCONTEXT line, next;
    char text[100];
    DWORD n = 0, e;
    int i, number;
    BOOL ok;
    LONG count;

    SetLastError(1234);
    again = SetupOpenInfFileA(path, "Printer", INF_STYLE_WIN4, &wrong);
    e = GetLastError();
    printf("another class: %d %lx\n", again != INVALID_HANDLE_VALUE, e);
    again = SetupOpenInfFileA(path, "NET", INF_STYLE_WIN4, &wrong);
    printf("its class: %d\n", again != INVALID_HANDLE_VALUE);
    SetupCloseInfFile(again);
    count = SetupGetLineCountA(inf, "S");
    printf("lines %ld, ", count);
    count = SetupGetLineCountA(inf, "empty");
    printf("%ld, ", count);
    count = SetupGetLineCountA(inf, "none");
    e = GetLastError();
    printf("%ld %lx\n", count, e);
    ok = SetupFindFirstLineA(inf, "empty", NULL, &line);
    e = GetLastError();
    printf("nothing in it: %d %lx\n", ok, e);
    ok = SetupFindFirstLineA(inf, "s", "nokey", &line);
    e = GetLastError();
    printf("no key: %d %lx\n", ok, e);
    ok = SetupFindFirstLineA(inf, "s", "key", &line);
    printf("the key: %d\n", ok);
    for (i = 0; i <= 6; i++) {
        number = 77;
        SetLastError(1234);
        ok = SetupGetIntField(&line, i, &number);
        e = GetLastError();
        printf("  number %d: %d %d %lx\n", i, ok, number, e);
    }
    ok = SetupGetStringFieldA(&line, 1, text, 3, &n);
    e = GetLastError();
    printf("too short: %d %lx, needs %lu", ok, e, n);
    ok = SetupGetStringFieldA(&line, 1, NULL, 0, &n);
    printf(", asked %d %lu\n", ok, n);
    ok = SetupGetMultiSzFieldA(&line, 2, text, sizeof text, &n);
    printf("several: %d %lu", ok, n);
    for (i = 0; i < (int)n; i++) {
        printf(" %d", text[i]);
    }
    ok = SetupGetLineTextA(&line, NULL, NULL, NULL, text, sizeof text, &n);
    printf("\nall: %d %s %lu\n", ok, text, n);
    ok = SetupGetLineTextA(NULL, inf, "s", "other", text, sizeof text, &n);
    printf("by name: %d %s %lu\n", ok, text, n);
    ok = SetupFindNextMatchLineA(&line, "key", &next);
    printf("the next with the key: %d", ok);
    fields(&next);
    ok = SetupFindNextMatchLineA(&next, "key", &line);
    e = GetLastError();
    printf("one more: %d %lx\n", ok, e);
    ok = SetupGetLineByIndexA(inf, "s", 1, &line);
    printf("the second: %d", ok);
    fields(&line);
    SetupCloseInfFile(inf);
    SetLastError(0);
    ok = SetupFindFirstLineA(inf, "s", NULL, &line);
    e = GetLastError();
    printf("closed: %d %lx\n", ok, e);
}

int main(void)
{
    HINF inf;
    UINT wrong = 77;
    DWORD e;

    GetTempPathA(sizeof path - 20, path);
    strcat(path, "setupinf.inf");
    texts();
    wide();
    found();
    DeleteFileA(path);
    inf = SetupOpenInfFileA(path, NULL, INF_STYLE_WIN4, &wrong);
    e = GetLastError();
    printf("no file: %d %lx at %u\n", inf != INVALID_HANDLE_VALUE, e, wrong);
    inf = SetupOpenInfFileA("opos-has-no-such.inf", NULL, INF_STYLE_WIN4, &wrong);
    e = GetLastError();
    printf("none of Windows's: %d %lx\n", inf != INVALID_HANDLE_VALUE, e);
    return 0;
}
