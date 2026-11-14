/* The smallest C program: formatted and unformatted output, exit code. */
#include <stdio.h>

int main(void)
{
    printf("Hello from %s!\n", "a C program");
    puts("puts adds a newline");
    putchar('o');
    putchar('k');
    putchar('\n');
    fputs("fputs to stdout\n", stdout);
    fflush(stdout);
    return 0;
}
