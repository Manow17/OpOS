/* <string.h>, <ctype.h>, qsort and bsearch. */
#include <ctype.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static int cmp(const void *a, const void *b)
{
    int x = *(const int *)a, y = *(const int *)b;
    return (x > y) - (x < y);
}

static int cmps(const void *a, const void *b)
{
    return strcmp(*(const char *const *)a, *(const char *const *)b);
}

int main(void)
{
    char a[64] = "Hello";
    strcat(a, ", world");
    printf("%s %u\n", a, (unsigned)strlen(a));
    printf("strchr %s strrchr %s strstr %s\n", strchr(a, 'o'), strrchr(a, 'o'), strstr(a, "wor"));
    printf("strcmp %d %d %d\n", strcmp("abc", "abd") < 0, strcmp("b", "a") > 0, strcmp("same", "same"));
    printf("strncmp %d memcmp %d\n", strncmp("abcdef", "abcxyz", 3), memcmp("ab\0c", "ab\0d", 4) < 0);
    char b[64];
    strcpy(b, a);
    strncpy(b, "XY", 2);
    printf("%s\n", b);
    memset(b, '-', 5);
    memmove(b + 2, b, 6);
    b[10] = 0;
    printf("%s\n", b);
    char t[] = "split these,words;now";
    for (char *p = strtok(t, " ,;"); p; p = strtok(NULL, " ,;"))
        printf("token [%s]\n", p);
    printf("spn %u cspn %u\n", (unsigned)strspn("aabbc", "ab"), (unsigned)strcspn("hello", "l"));
    int classes[8] = {0};
    for (int c = 0; c < 128; c++) {
        classes[0] += !!isalpha(c);
        classes[1] += !!isdigit(c);
        classes[2] += !!isspace(c);
        classes[3] += !!ispunct(c);
        classes[4] += !!isupper(c);
        classes[5] += !!islower(c);
        classes[6] += !!isxdigit(c);
        classes[7] += !!iscntrl(c);
    }
    for (int i = 0; i < 8; i++)
        printf("%d ", classes[i]);
    printf("\n%c%c%c%c\n", toupper('a'), tolower('Q'), toupper('5'), tolower('z'));
    int v[20];
    unsigned s = 12345;
    for (int i = 0; i < 20; i++) {
        s = s * 1103515245u + 12345u;
        v[i] = (int)((s >> 16) % 1000) - 500;
    }
    qsort(v, 20, sizeof v[0], cmp);
    for (int i = 0; i < 20; i++)
        printf("%d ", v[i]);
    int key = v[13];
    int *found = bsearch(&key, v, 20, sizeof v[0], cmp);
    printf("\nbsearch %d\n", found ? (int)(found - v) : -1);
    const char *names[] = {"pear", "apple", "fig", "banana", "cherry"};
    qsort(names, 5, sizeof names[0], cmps);
    for (int i = 0; i < 5; i++)
        printf("%s ", names[i]);
    printf("\n");
    return 0;
}
