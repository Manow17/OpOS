/* Edge cases the Phase 4 review left unconfirmed: removing an environment
   variable that does not exist, writing to a stream opened for reading,
   ftell in append mode before the first write, and whether a stream
   opened after fclose(stdout) takes stdout's place (reported on stderr,
   last). */
#include <windows.h>
#include <errno.h>
#include <stdio.h>
#include <string.h>

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    char name[MAX_PATH];
    GetModuleFileNameA(NULL, name, MAX_PATH);
    strcpy(strrchr(name, '.'), ".tmp");

    printf("== removing a variable that is not there\n");
    SetLastError(0xDEAD);
    BOOL ok = SetEnvironmentVariableW(L"OPOS_NO_SUCH_VARIABLE", NULL);
    DWORD e = GetLastError();
    printf("  SetEnvironmentVariableW: %d, error %lu\n", ok, e);
    SetLastError(0xDEAD);
    ok = SetEnvironmentVariableA("OPOS_NO_SUCH_VARIABLE", NULL);
    e = GetLastError();
    printf("  SetEnvironmentVariableA: %d, error %lu\n", ok, e);
    SetEnvironmentVariableA("OPOS_EDGE", "x");
    SetLastError(0xDEAD);
    ok = SetEnvironmentVariableA("OPOS_EDGE", NULL);
    e = GetLastError();
    printf("  one that is there: %d, error %lu, then %lu\n", ok, e, GetEnvironmentVariableA("OPOS_EDGE", NULL, 0));

    printf("== writing to a stream opened for reading\n");
    FILE *f = fopen(name, "w");
    fputs("hello\n", f);
    fclose(f);
    f = fopen(name, "r");
    errno = 0;
    int r = fputc('x', f);
    int er = errno;
    printf("  fputc: %d, errno %d, ferror %d\n", r, er, ferror(f) != 0);
    clearerr(f);
    errno = 0;
    size_t w = fwrite("abc", 1, 3, f);
    er = errno;
    printf("  fwrite: %u, errno %d, ferror %d\n", (unsigned)w, er, ferror(f) != 0);
    clearerr(f);
    errno = 0;
    r = fprintf(f, "%d", 5);
    er = errno;
    printf("  fprintf: %d, errno %d, ferror %d\n", r, er, ferror(f) != 0);
    fclose(f);

    printf("== ftell in append mode\n");
    f = fopen(name, "a");
    printf("  before writing: %ld\n", ftell(f));
    fputs("more", f);
    printf("  after 4 bytes: %ld\n", ftell(f));
    fclose(f);
    f = fopen(name, "a+");
    printf("  a+, before anything: %ld\n", ftell(f));
    fclose(f);
    remove(name);

    printf("== after fclose(stdout) (on stderr)\n");
    fflush(stdout);
    FILE *old = stdout;
    fclose(stdout);
    f = fopen(name, "w");
    fprintf(stderr, "  the new stream is stdout's: %d\n", f == old);
    errno = 0;
    r = printf("to stdout\n");
    er = errno;
    fprintf(stderr, "  printf to the closed stdout: %d, errno %d\n", r, er);
    fclose(f);
    f = fopen(name, "r");
    char line[64] = "";
    fgets(line, sizeof line, f);
    fclose(f);
    fprintf(stderr, "  the file holds: [%s]\n", strtok(line, "\n") ? line : "");
    remove(name);
    return 0;
}
