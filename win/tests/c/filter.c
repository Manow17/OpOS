/* Standard input from a pipe (the runner writes filter.pipe into it):
   ReadFile on the pipe, then the C runtime's text-mode stream for the
   rest, until the end of the data; the pipe's end as Windows reports it. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

int main(void)
{
    HANDLE in = GetStdHandle(STD_INPUT_HANDLE);
    printf("stdin is a %s\n", GetFileType(in) == FILE_TYPE_PIPE ? "pipe" : "something else");
    char head[101];
    DWORD have = 0;
    while (have < 100) {
        DWORD n = 0;
        if (!ReadFile(in, head + have, 100 - have, &n, NULL)) {
            printf("ReadFile failed: %lu\n", GetLastError());
            return 1;
        }
        have += n;
    }
    head[100] = 0;
    printf("first 100 bytes through ReadFile: [%.15s ... %s]\n", head, head + 85);
    char line[64];
    long lines = 0, chars = 0, sum = 0;
    char last[64] = "";
    while (fgets(line, sizeof line, stdin)) {
        lines++;
        size_t len = strlen(line);
        chars += (long)len;
        for (size_t i = 0; i < len; i++)
            sum = (sum * 31 + (unsigned char)line[i]) % 1000003;
        strcpy(last, line);
    }
    printf("then through stdio: %ld lines, %ld characters, checksum %ld\n", lines, chars, sum);
    printf("last line [%s] eof %d\n", last, feof(stdin) != 0);
    DWORD n = 77;
    SetLastError(0);
    BOOL ok = ReadFile(in, head, 10, &n, NULL);
    printf("ReadFile at the end: %d, %lu bytes, error %lu\n", ok, n, GetLastError());
    DWORD avail = 77;
    SetLastError(0);
    ok = PeekNamedPipe(in, NULL, 0, NULL, &avail, NULL);
    printf("PeekNamedPipe at the end: %d, error %lu\n", ok, GetLastError());
    return 0;
}
