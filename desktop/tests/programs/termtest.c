/* The Terminal scene's console program (the harness puts it on the test
   disk as termtest.exe, whatever toolchain built it):

   * termtest: draws, from the line its cursor is on: the sixteen
     background and foreground colours (SetConsoleTextAttribute); a line
     of VT colours and renditions (SGR); a box of box-drawing characters
     placed with SetConsoleCursorPosition and text placed in it with VT
     cursor movement (CUP, CUF, CUD, CUB); five lines moved up a row with
     ScrollConsoleScreenBuffer, which fills the row they leave; then
     "done" below it all.
   * termtest upper: copies its standard input to its standard output in
     capitals (the scene pipes into it).
   * termtest lines N: writes N numbered lines (the scene times the
     Terminal scrolling them). */
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static HANDLE out;

static void put(const char *s)
{
    DWORD n;
    WriteConsoleA(out, s, (DWORD)strlen(s), &n, NULL);
}

static void wput(const wchar_t *s)
{
    DWORD n;
    WriteConsoleW(out, s, (DWORD)wcslen(s), &n, NULL);
}

static void at(int x, int y)
{
    COORD c;
    c.X = (SHORT)x;
    c.Y = (SHORT)y;
    SetConsoleCursorPosition(out, c);
}

static int upper(void)
{
    HANDLE in = GetStdHandle(STD_INPUT_HANDLE);
    HANDLE o = GetStdHandle(STD_OUTPUT_HANDLE);
    char buf[4096];
    DWORD n, w, i;
    while (ReadFile(in, buf, sizeof buf, &n, NULL) && n > 0) {
        for (i = 0; i < n; i++)
            if (buf[i] >= 'a' && buf[i] <= 'z')
                buf[i] = (char)(buf[i] - 'a' + 'A');
        WriteFile(o, buf, n, &w, NULL);
    }
    return 0;
}

static int lines(int count)
{
    HANDLE o = GetStdHandle(STD_OUTPUT_HANDLE);
    char line[128];
    DWORD w;
    int i, n;
    for (i = 1; i <= count; i++) {
        n = sprintf(line, "line %3d: the quick brown fox jumps over the lazy dog\r\n", i);
        WriteFile(o, line, (DWORD)n, &w, NULL);
    }
    return 0;
}

int main(int argc, char **argv)
{
    CONSOLE_SCREEN_BUFFER_INFO info;
    DWORD mode;
    WORD normal;
    int top, row, i;
    char s[64];
    SMALL_RECT moving;
    COORD dest;
    CHAR_INFO fill;

    if (argc > 1 && strcmp(argv[1], "upper") == 0)
        return upper();
    if (argc > 2 && strcmp(argv[1], "lines") == 0)
        return lines(atoi(argv[2]));

    out = GetStdHandle(STD_OUTPUT_HANDLE);
    if (!GetConsoleScreenBufferInfo(out, &info)) {
        printf("termtest: no console\n");
        return 1;
    }
    normal = info.wAttributes;
    row = info.dwCursorPosition.Y;
    top = info.srWindow.Top;

    /* The colours: each background, then each foreground. */
    put("Backgrounds: ");
    for (i = 0; i < 16; i++) {
        SetConsoleTextAttribute(out, (WORD)(i << 4 | (i < 7 || i == 8 ? 15 : 0)));
        sprintf(s, " %X ", i);
        put(s);
    }
    SetConsoleTextAttribute(out, normal);
    put("\nForegrounds: ");
    for (i = 0; i < 16; i++) {
        SetConsoleTextAttribute(out, (WORD)(i == 0 ? 0x70 : i));
        sprintf(s, " %X ", i);
        put(s);
    }
    SetConsoleTextAttribute(out, normal);
    put("\n");

    /* VT renditions. */
    GetConsoleMode(out, &mode);
    SetConsoleMode(out, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING);
    put("VT: \x1b[31mred \x1b[32mgreen \x1b[33myellow \x1b[34mblue \x1b[35mmagenta \x1b[36mcyan\x1b[0m "
        "\x1b[1mbold\x1b[22m \x1b[4munderlined\x1b[24m \x1b[7mreversed\x1b[27m \x1b[97;44m white on blue \x1b[0m "
        "\x1b[38;2;255;0;0mtrue red\x1b[39m\n");

    /* A box, placed with the cursor. */
    at(2, row + 4);
    wput(L"\x250C");
    for (i = 0; i < 38; i++)
        wput(L"\x2500");
    wput(L"\x2510");
    for (i = 1; i <= 3; i++) {
        at(2, row + 4 + i);
        wput(L"\x2502");
        at(41, row + 4 + i);
        wput(L"\x2502");
    }
    at(2, row + 8);
    wput(L"\x2514");
    for (i = 0; i < 38; i++)
        wput(L"\x2500");
    wput(L"\x2518");
    /* Text in it with VT cursor movement (CUP counts from the window's
       top, from 1). */
    sprintf(s, "\x1b[%d;5HCUP put this here", row + 5 - top + 1);
    put(s);
    put("\x1b[1B\x1b[17DCUD and CUB: one down");
    put("\x1b[1B\x1b[21D\x1b[4C\x1b[1;36mCUF: four right\x1b[0m");

    /* Five lines, moved up a row; the row they leave is filled. */
    for (i = 1; i <= 5; i++) {
        at(0, row + 10 + i);
        sprintf(s, "scrolled line %d", i);
        put(s);
    }
    moving.Left = 0;
    moving.Top = (SHORT)(row + 11);
    moving.Right = 19;
    moving.Bottom = (SHORT)(row + 15);
    dest.X = 0;
    dest.Y = (SHORT)(row + 10);
    fill.Char.AsciiChar = '.';
    fill.Attributes = 0x1E;
    ScrollConsoleScreenBufferA(out, &moving, NULL, dest, &fill);

    at(0, row + 17);
    SetConsoleMode(out, mode);
    put("done\n");
    return 0;
}
