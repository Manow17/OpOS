/* CommandLineToArgvW: a program's name, quotes and backslashes in every
   place, several quotes in a row, and one line of many arguments. */
// libs: shell32
#include <windows.h>
#include <shellapi.h>
#include <stdio.h>

static void show(const wchar_t *line)
{
    int n = -1, i;
    wchar_t **v = CommandLineToArgvW(line, &n);
    printf("<%ls> %d:", line, n);
    for (i = 0; i < n; i++)
        printf(" [%ls]", v[i]);
    printf("%s\n", v[n] == NULL ? "" : " no null at the end");
    LocalFree(v);
}

/* All strings of up to `left` characters of a small alphabet after "p ". */
static unsigned hash = 2166136261u;
static void all(wchar_t *line, int at, int left)
{
    static const wchar_t alphabet[] = L"a \"\\";
    int n, i, k;
    wchar_t **v;
    line[at] = 0;
    v = CommandLineToArgvW(line, &n);
    for (i = 0; i < n; i++) {
        for (k = 0; v[i][k]; k++)
            hash = (hash ^ v[i][k]) * 16777619u;
        hash = (hash ^ 0x100u) * 16777619u;
    }
    LocalFree(v);
    if (left > 0)
        for (i = 0; alphabet[i]; i++) {
            line[at] = alphabet[i];
            all(line, at + 1, left - 1);
        }
}

int main(void)
{
    static const wchar_t *const lines[] = {
        L"p", L"p a b", L"p  a\tb ", L"\"p q\" a", L"\"p q\"a b", L"p\"q r\" s", L" p", L"\"\" a", L"\"p", L"p \"a b\"",
        L"p \"a b\"c d", L"p a\"b c\"d", L"p \"\"", L"p \"\"\"", L"p \"\"\"\"", L"p \"a\"\"b c\" d", L"p \"a\"\"\"b c\" d",
        L"p \\\"a b", L"p \\\\\"a b\"", L"p \\\\\\\"a b", L"p a\\\\b \\\\s\\t", L"p \"C:\\a b\\\\\" c", L"p \"C:\\a b\\\" c",
        L"C:\\a\\p.exe x", L"\"C:\\a b\\p.exe\" x",
    };
    static wchar_t line[4000];
    wchar_t **v;
    int i, n = 0;
    for (i = 0; i < (int)(sizeof lines / sizeof *lines); i++)
        show(lines[i]);

    lstrcpyW(line, L"p ");
    all(line, 2, 6);
    printf("all lines of six characters: %08x\n", hash);

    v = CommandLineToArgvW(L"", &n);
    printf("empty line: %d, the program's own path: %d\n", n, v && v[0][1] == ':' && GetFileAttributesW(v[0]) != INVALID_FILE_ATTRIBUTES);
    LocalFree(v);

    lstrcpyW(line, L"p");
    for (i = 0; i < 1500; i++)
        lstrcatW(line, L" x");
    v = CommandLineToArgvW(line, &n);
    printf("many: %d, last [%ls]\n", n, v[n - 1]);
    LocalFree(v);
    return 0;
}
