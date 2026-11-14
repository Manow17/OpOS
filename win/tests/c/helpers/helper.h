/* Shared by the helper DLLs and programs of the C tests. They write to
   standard output with WriteFile (no C runtime), so what a DLL prints lands
   in order with what the program prints when the program's own stdout is
   unbuffered. */
#include <windows.h>

static int helper_len(const char *s)
{
    int n = 0;
    while (s[n])
        n++;
    return n;
}

static void say(const char *s)
{
    DWORD n;
    WriteFile(GetStdHandle(STD_OUTPUT_HANDLE), s, (DWORD)helper_len(s), &n, NULL);
}

/* `text` then a decimal number and a newline. */
static void say_num(const char *text, long long v)
{
    char buf[32];
    int i = 31;
    int neg = v < 0;
    unsigned long long u = neg ? 0ull - (unsigned long long)v : (unsigned long long)v;
    buf[i] = 0;
    buf[--i] = '\n';
    do {
        buf[--i] = (char)('0' + u % 10);
        u /= 10;
    } while (u);
    if (neg)
        buf[--i] = '-';
    say(text);
    say(buf + i);
}

static const char *reason_name(DWORD reason)
{
    switch (reason) {
    case DLL_PROCESS_ATTACH: return "process attach";
    case DLL_PROCESS_DETACH: return "process detach";
    case DLL_THREAD_ATTACH: return "thread attach";
    case DLL_THREAD_DETACH: return "thread detach";
    }
    return "?";
}
