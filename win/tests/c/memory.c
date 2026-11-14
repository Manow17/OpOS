/* malloc, calloc, realloc, free: many allocations of varied sizes with
   their contents checked. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define N 2000

int main(void)
{
    static unsigned char *p[N];
    static size_t len[N];
    unsigned s = 1;
    unsigned long long sum = 0;
    int bad = 0;
    for (int round = 0; round < 20; round++) {
        for (int i = 0; i < N; i++) {
            s = s * 1103515245u + 12345u;
            size_t n = (s >> 8) % (round % 5 == 4 ? 100000 : 300);
            if (p[i]) {
                for (size_t k = 0; k < len[i]; k++)
                    bad += p[i][k] != (unsigned char)(i + k);
                if (s & 0x10000) {
                    unsigned char *q = realloc(p[i], n + 1);
                    if (!q) {
                        printf("realloc failed\n");
                        return 1;
                    }
                    size_t keep = len[i] < n + 1 ? len[i] : n + 1;
                    for (size_t k = 0; k < keep; k++)
                        bad += q[k] != (unsigned char)(i + k);
                    p[i] = q;
                    len[i] = n + 1;
                    for (size_t k = 0; k < len[i]; k++)
                        q[k] = (unsigned char)(i + k);
                    continue;
                }
                free(p[i]);
                p[i] = NULL;
                continue;
            }
            int zeroed = (s & 0x20000) != 0;
            p[i] = zeroed ? calloc(n + 1, 1) : malloc(n + 1);
            if (!p[i]) {
                printf("allocation failed\n");
                return 1;
            }
            if (zeroed)
                for (size_t k = 0; k <= n; k++)
                    bad += p[i][k] != 0;
            len[i] = n + 1;
            for (size_t k = 0; k < len[i]; k++)
                p[i][k] = (unsigned char)(i + k);
            sum += len[i];
        }
    }
    for (int i = 0; i < N; i++)
        free(p[i]);
    printf("allocated %llu bytes in total, %d bad bytes\n", sum, bad);
    return bad != 0;
}
