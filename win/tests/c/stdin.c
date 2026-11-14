/* Standard input from a file (the runner gives stdin.in): text-mode
   reading with fgets and getchar, CR-LF joining, a lone CR, a line longer
   than the buffer, and Ctrl+Z ending the data. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

static void show(const char *s)
{
    for (; *s; s++) {
        if (*s == '\r')
            fputs("\\r", stdout);
        else if (*s == '\n')
            fputs("\\n", stdout);
        else if (*s == '\t')
            fputs("\\t", stdout);
        else
            putchar(*s);
    }
}

int main(void)
{
    printf("stdin is a %s\n", GetFileType(GetStdHandle(STD_INPUT_HANDLE)) == FILE_TYPE_DISK ? "disk file" : "something else");
    int c = getchar();
    printf("first character [%c]\n", c);
    ungetc(c, stdin);
    char line[100];
    int lines = 0;
    while (fgets(line, sizeof line, stdin)) {
        lines++;
        printf("%2d (%3u) [", lines, (unsigned)strlen(line));
        show(line);
        printf("]\n");
    }
    printf("lines %d, eof %d, error %d\n", lines, feof(stdin) != 0, ferror(stdin) != 0);
    printf("getchar at the end: %d\n", getchar());
    clearerr(stdin);
    printf("after clearerr: %d\n", getchar());
    return lines;
}
