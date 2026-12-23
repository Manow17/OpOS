/* What the programs here share: the test harness's USB controller (xtask's
   usbpeer), which they plug in, move and ask about with lines in OpOS's
   log. The harness types its answers on the serial port, which is the
   console input of a program that OpOS's shell runs. */
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define PATIENCE 10000 /* ms */

/* Has the harness do something: "pad0:a:down". OpOS cuts a line of its log
   at 240 bytes, so a long request becomes several, and several reports. */
static __inline void ask(const char *spec)
{
    char line[240];
    while (*spec) {
        int n = (int)strlen(spec);
        if (n > 200)
            for (n = 200; spec[n] != ' '; n--)
                ;
        snprintf(line, sizeof line, "OPOS-INJECT %.*s", n, spec);
        OutputDebugStringA(line);
        spec += n;
        spec += *spec == ' ';
    }
}

/* Plugs `model` in as pad 0 and waits until it is `there`; 0 if it does not
   come. An Xbox One pad is there from its first report on, so it reports
   until it is: a player touches it. */
static __inline int plug_in(const char *model, int (*there)(void))
{
    char spec[60];
    snprintf(spec, sizeof spec, "pad0:plug:%s", model);
    ask(spec);
    for (ULONGLONG end = GetTickCount64() + PATIENCE; GetTickCount64() < end;) {
        ask("pad0:neutral");
        for (int i = 0; i < 40; i++) {
            if (there())
                return 1;
            Sleep(5);
        }
    }
    return 0;
}

/* The harness's answer to a question; "" if none comes. One that arrives
   garbled is asked for again. */
static __inline const char *answer(const char *question)
{
    static char text[300];
    char line[300];
    HANDLE in = GetStdHandle(STD_INPUT_HANDLE);
    snprintf(line, sizeof line, "OPOS-USBPEER %s", question);
    for (int i = 0; i < 5; i++) {
        char typed[300], *end;
        FlushConsoleInputBuffer(in);
        OutputDebugStringA(line);
        /* The harness itself waits up to 20 s for what is asked. */
        if (WaitForSingleObject(in, 30000) != WAIT_OBJECT_0 || !fgets(typed, sizeof typed, stdin))
            break;
        if (strncmp(typed, "usbpeer: ", 9) || !(end = strstr(typed, " |")))
            continue;
        *end = 0;
        snprintf(text, sizeof text, "%s", typed + 9);
        if (atoi(end + 2) == (int)strlen(text))
            return text;
    }
    printf("the harness does not answer %s\n", question);
    return "";
}

/* Whether the motors of `model` come to do what XInput's speeds `low` and
   `high` ask for; prints what they do instead. */
static __inline int motors_do(const char *model, unsigned low, unsigned high)
{
    char question[60], want[40];
    unsigned speed[2] = {low, high};
    for (int i = 0; i < 2; i++) {
        unsigned v = speed[i];
        if (!strcmp(model, "xboxone") || !strcmp(model, "xboxseries")) { /* percent */
            unsigned percent = (v * 100 + 0x7FFF) / 0xFFFF;
            speed[i] = (percent || !v ? percent : 1) * 0xFFFF / 100;
        } else { /* one of 256 */
            speed[i] = (v >> 8 || !v ? v >> 8 : 1) * 257;
        }
    }
    snprintf(want, sizeof want, "%u %u", speed[0], speed[1]);
    snprintf(question, sizeof question, "pad0:rumble:%u:%u", speed[0], speed[1]);
    const char *is = answer(question);
    if (!strcmp(is, want))
        return 1;
    printf("%s: the motors do \"%s\", not \"%s\"\n", model, is, want);
    return 0;
}
