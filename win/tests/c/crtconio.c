/* <conio.h>: _getch, _getche, _kbhit, _ungetch and the wide functions on
   keys written into the console's input, and _putch and _cputs read back
   from its screen. The program starts itself with CREATE_NO_WINDOW, a
   console of its own without a window, so the runner's is not touched, and
   then without any console. Keys without a character are given by their
   scan codes, so the keyboard's layout does not matter. */
#include <windows.h>
#include <conio.h>
#include <errno.h>
#include <stdio.h>
#include <string.h>

static HANDLE in, out;

static void key(BOOL down, WORD scan, WCHAR c, DWORD state)
{
    INPUT_RECORD r;
    DWORD n;
    memset(&r, 0, sizeof r);
    r.EventType = KEY_EVENT;
    r.Event.KeyEvent.bKeyDown = down;
    r.Event.KeyEvent.wRepeatCount = 1;
    r.Event.KeyEvent.wVirtualScanCode = scan;
    r.Event.KeyEvent.uChar.UnicodeChar = c;
    r.Event.KeyEvent.dwControlKeyState = state;
    WriteConsoleInputW(in, &r, 1, &n);
}

static void press(WORD scan, WCHAR c, DWORD state)
{
    key(TRUE, scan, c, state);
    key(FALSE, scan, c, state);
}

/* The screen's line `y` without the blanks at its end. */
static void line(SHORT y)
{
    char text[31];
    DWORD n;
    COORD at;
    int i;
    at.X = 0;
    at.Y = y;
    memset(text, 0, sizeof text);
    ReadConsoleOutputCharacterA(out, text, 30, at, &n);
    for (i = 29; i >= 0 && text[i] == ' '; i--)
        text[i] = 0;
    printf(" [%s]", text);
}

static void keys(void)
{
    static const WCHAR plain[] = {'a', 'Z', '1', 13, 8, 27, 9, 3, 26};
    DWORD before, after;
    int i, first, second;
    printf("nothing: %d", _kbhit() != 0);
    key(FALSE, 0x1E, 'a', 0);
    printf(", let go: %d", _kbhit() != 0);
    press(0x2A, 0, SHIFT_PRESSED);
    printf(", shift: %d", _kbhit() != 0);
    press(0x1E, 'a', 0);
    printf(", a key: %d", _kbhit() != 0);
    first = _getch();
    printf(", it is %c, then %d\n", first, _kbhit() != 0);
    printf("characters:");
    for (i = 0; i < (int)(sizeof plain / sizeof plain[0]); i++) {
        press(0x1E, plain[i], plain[i] == 3 ? LEFT_CTRL_PRESSED : 0);
        printf(" %d", _getch());
    }
    SetConsoleMode(in, ENABLE_PROCESSED_INPUT | ENABLE_LINE_INPUT | ENABLE_ECHO_INPUT);
    GetConsoleMode(in, &before);
    press(0x1E, 'm', 0);
    first = _getch();
    GetConsoleMode(in, &after);
    printf("\nmode kept: %d\n", first == 'm' && before == after);
    press(0x48, 0, ENHANCED_KEY);
    first = _getch();
    i = _kbhit() != 0;
    second = _getch();
    printf("up: %d, more: %d, %d\n", first, i, second);
}

/* Every scan code with each modifier: the keys that give two values. */
static void scan_codes(void)
{
    static const DWORD states[] = {0, SHIFT_PRESSED, LEFT_CTRL_PRESSED, LEFT_ALT_PRESSED, RIGHT_ALT_PRESSED | SHIFT_PRESSED | RIGHT_CTRL_PRESSED};
    int enhanced, i, first;
    WORD scan;
    for (enhanced = 0; enhanced < 2; enhanced++)
        for (i = 0; i < 5; i++) {
            printf("%s, modifier %d:", enhanced ? "enhanced" : "plain", i);
            for (scan = 1; scan <= 0x58; scan++) {
                /* Enter and / of the number pad always have a character. */
                if (enhanced && i < 3 && (scan == 0x1C || (scan == 0x35 && i < 2)))
                    continue;
                key(TRUE, scan, 0, states[i] | (enhanced ? ENHANCED_KEY : 0));
                if (!_kbhit()) {
                    FlushConsoleInputBuffer(in);
                    continue;
                }
                first = _getch();
                printf(" %02x=%d,%02x", scan, first, _getch());
            }
            printf("\n");
        }
}

static void echo(void)
{
    COORD top = {0, 0};
    DWORD n;
    int first, second, third;
    FillConsoleOutputCharacterA(out, ' ', 80 * 10, top, &n);
    SetConsoleCursorPosition(out, top);
    press(0x10, 'q', 0);
    first = _getche();
    second = _putch('W');
    third = _cputs("one\r\ntwo");
    printf("_getche %c, _putch %c, _cputs %d:", first, second, third);
    line(0);
    line(1);
    first = _ungetch('z');
    second = _kbhit() != 0;
    third = _getche();
    printf("\n_ungetch %c, waits %d, _getche %c:", first, second, third);
    line(1);
    printf("\n_ungetch(EOF): %d\n", _ungetch(EOF));
}

#if defined(_MSC_VER) || defined(_UCRT)
static void wide(void)
{
    int first, second;
    press(0, 0x20AC, 0);
    printf("_getwch: %04x", _getwch());
    press(0x50, 0, ENHANCED_KEY);
    first = _getwch();
    second = _getwch();
    printf(", down: %d %d\n", first, second);
    first = _ungetwch('u');
    second = _getwch();
    printf("_ungetwch %c, _getwch %c\n", first, second);
    first = _putwch('!');
    second = _cputws(L"wide");
    printf("_putwch %c, _cputws %d:", first, second);
    line(1);
    printf("\n");
}
#endif

static void without_console(void)
{
    int waits = _kbhit(), first = _getch(), second = _ungetch('k'), third = _getch();
    printf("no console: %d %d, _ungetch %c, _getch %c\n", waits, first, second, third);
}

static int start(const char *what, DWORD flags)
{
    char path[MAX_PATH], command[MAX_PATH + 20];
    STARTUPINFOA si;
    PROCESS_INFORMATION pi;
    DWORD code = 1;
    GetModuleFileNameA(NULL, path, MAX_PATH);
    sprintf(command, "\"%s\" %s", path, what);
    memset(&si, 0, sizeof si);
    si.cb = sizeof si;
    si.dwFlags = STARTF_USESTDHANDLES;
    DuplicateHandle(GetCurrentProcess(), GetStdHandle(STD_OUTPUT_HANDLE), GetCurrentProcess(), &si.hStdOutput, 0, TRUE, DUPLICATE_SAME_ACCESS);
    si.hStdError = si.hStdOutput;
    if (!CreateProcessA(NULL, command, NULL, NULL, TRUE, flags, NULL, NULL, &si, &pi)) {
        printf("cannot start: %lu\n", GetLastError());
        return 1;
    }
    WaitForSingleObject(pi.hProcess, INFINITE);
    GetExitCodeProcess(pi.hProcess, &code);
    CloseHandle(pi.hThread);
    CloseHandle(pi.hProcess);
    CloseHandle(si.hStdOutput);
    return (int)code;
}

int main(int argc, char **argv)
{
    if (argc == 1)
        return start("console", CREATE_NO_WINDOW) | start("none", DETACHED_PROCESS);
    if (!strcmp(argv[1], "none")) {
        without_console();
        return 0;
    }
    in = CreateFileA("CONIN$", GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, NULL, OPEN_EXISTING, 0, NULL);
    out = CreateFileA("CONOUT$", GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, NULL, OPEN_EXISTING, 0, NULL);
    keys();
    scan_codes();
    echo();
#if defined(_MSC_VER) || defined(_UCRT)
    wide();
#endif
    return 0;
}
