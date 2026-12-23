/* MulDiv: a * b / c rounded to the nearest, and what it makes of halves,
   of signs, of 0 and of what does not fit. */
#include <windows.h>
#include <stdio.h>

static unsigned seed = 1;

/* Numbers of all sizes, both signs. */
static int any(void)
{
    seed = seed * 1103515245u + 12345u;
    unsigned high = seed;
    seed = seed * 1103515245u + 12345u;
    return (int)((high & 0xFFFF0000u) | seed >> 16) >> (high >> 8 & 31);
}

int main(void)
{
    static const int edges[] = {0, 1, -1, 2, -2, 3, 5, -5, 72, 96, 0x7FFFFFFF, -0x7FFFFFFF, (int)0x80000000};
    enum { EDGES = sizeof edges / sizeof *edges };
    unsigned hash = 2166136261u;
    int i, j, k;
    printf("%d %d %d %d\n", MulDiv(5, 1, 2), MulDiv(-5, 1, 2), MulDiv(5, 1, -2), MulDiv(-5, -1, -2));
    printf("%d %d %d\n", MulDiv(9, 96, 72), MulDiv(1000, 1000, 3), MulDiv(7, 7, 0));
    for (i = 0; i < EDGES; i++)
        for (j = 0; j < EDGES; j++) {
            printf("%d * %d:", edges[i], edges[j]);
            for (k = 0; k < EDGES; k++)
                printf(" %d", MulDiv(edges[i], edges[j], edges[k]));
            printf("\n");
        }
    for (i = 0; i < 100000; i++) {
        int a = any(), b = any(), c = any();
        hash = (hash ^ (unsigned)MulDiv(a, b, c)) * 16777619u;
    }
    printf("100000 more: %08x\n", hash);
    return 0;
}
