/* Command-line splitting (argv) and the environment. The runner starts it
   with the arguments in tests.txt and OPOS_TEST=from-the-environment. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

int main(int argc, char **argv)
{
    printf("argc=%d\n", argc);
    for (int i = 1; i < argc; i++)
        printf("argv[%d]=[%s] (%u chars)\n", i, argv[i], (unsigned)strlen(argv[i]));
    const char *v = getenv("OPOS_TEST");
    printf("OPOS_TEST=%s\n", v ? v : "(not set)");
    printf("MISSING=%s\n", getenv("OPOS_SURELY_NOT_SET") ? "set" : "(not set)");
    return argc;
}
