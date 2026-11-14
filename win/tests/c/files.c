/* stdio files in the current directory: write, read back, seek, rename,
   remove. */
#include <stdio.h>
#include <string.h>

int main(void)
{
    FILE *f = fopen("opos_files_test.txt", "w");
    if (!f) {
        printf("fopen for writing failed\n");
        return 1;
    }
    for (int i = 0; i < 100; i++)
        fprintf(f, "line %d: %s\n", i, i % 2 ? "odd" : "even");
    fputs("last line without newline", f);
    printf("fclose %d\n", fclose(f));

    f = fopen("opos_files_test.txt", "r");
    if (!f) {
        printf("fopen for reading failed\n");
        return 1;
    }
    char line[128];
    int lines = 0;
    while (fgets(line, sizeof line, f))
        lines++;
    printf("lines %d eof %d last [%s]\n", lines, feof(f) != 0, line);
    fseek(f, 0, SEEK_END);
    long size = ftell(f);
    rewind(f);
    fseek(f, 7, SEEK_SET);
    int c = fgetc(f);
    printf("size %ld char at 7 [%c] pos %ld\n", size, c, ftell(f));
    fclose(f);

    f = fopen("opos_files_test.bin", "wb+");
    unsigned char data[1000];
    for (int i = 0; i < 1000; i++)
        data[i] = (unsigned char)(i * 7);
    printf("fwrite %u\n", (unsigned)fwrite(data, 1, sizeof data, f));
    fseek(f, 500, SEEK_SET);
    unsigned char back[600];
    size_t got = fread(back, 1, sizeof back, f);
    printf("fread %u match %d\n", (unsigned)got, memcmp(back, data + 500, got) == 0);
    fclose(f);

    printf("rename %d\n", rename("opos_files_test.bin", "opos_files_test2.bin"));
    FILE *old = fopen("opos_files_test.bin", "rb");
    printf("open old name %s\n", old ? "worked" : "failed");
    printf("remove %d %d\n", remove("opos_files_test.txt"), remove("opos_files_test2.bin"));
    printf("remove again %d\n", remove("opos_files_test.txt"));
    return 0;
}
