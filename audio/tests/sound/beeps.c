/* The system sounds, one after another, for the sound step's scenario
   `events/heard` (xtask/src/sound/events.rs, which knows the order):
   MessageBeep of each kind, a notification, two message boxes; then the
   same with the system sounds off; then one more with them on, so that the
   silence before it is known to be theirs. Started from the launcher, as
   the shell plays them; it ends the desktop. Its lines go to the kernel's
   log. */
// opos only: it plays the system sounds
// subsystem: windows
// libs: user32 advapi32
#include <windows.h>
#include <stdio.h>

/* From one sound to the next: more than the longest (700 ms) and the time
   it takes to be heard. */
#define GAP 1300

static void say(const char *what)
{
    char s[128];
    snprintf(s, sizeof s, "beeps: %s\n", what);
    OutputDebugStringA(s);
}

static void run(char *command)
{
    STARTUPINFOA si = {sizeof si};
    PROCESS_INFORMATION pi;
    if (!CreateProcessA(NULL, command, NULL, NULL, FALSE, 0, NULL, NULL, &si, &pi)) {
        say("cannot start opshell");
        return;
    }
    WaitForSingleObject(pi.hProcess, 10000);
    CloseHandle(pi.hThread);
    CloseHandle(pi.hProcess);
}

static void CALLBACK dismiss(HWND h, UINT msg, UINT_PTR id, DWORD now)
{
    (void)h, (void)msg, (void)now;
    HWND box = FindWindowA("#32770", "beeps");
    if (box) {
        KillTimer(NULL, id);
        PostMessageA(box, WM_CLOSE, 0, 0);
    }
}

static void box(UINT icon)
{
    SetTimer(NULL, 0, 300, dismiss);
    MessageBoxA(NULL, "A sound goes with this.", "beeps", MB_OK | icon);
    Sleep(GAP);
}

static void all(void)
{
    static const UINT kinds[] = {MB_OK, MB_ICONASTERISK, MB_ICONEXCLAMATION, MB_ICONHAND, MB_ICONQUESTION};
    for (int i = 0; i < (int)(sizeof kinds / sizeof *kinds); i++) {
        MessageBeep(kinds[i]);
        Sleep(GAP);
    }
    char notify[] = "opshell.exe notify Beeps heard?";
    run(notify);
    Sleep(GAP);
    box(MB_ICONHAND);
    box(0);
}

/* What Settings' switch writes last (opos_sounds::set_enabled). */
static void scheme(const char *name)
{
    HKEY k;
    LONG e = RegOpenKeyExA(HKEY_CURRENT_USER, "AppEvents\\Schemes", 0, KEY_SET_VALUE, &k);
    if (!e) {
        e = RegSetValueExA(k, NULL, 0, REG_SZ, (const BYTE *)name, (DWORD)strlen(name) + 1);
        RegCloseKey(k);
    }
    say(e ? "cannot set the scheme" : name);
}

int WINAPI WinMain(HINSTANCE module, HINSTANCE before, LPSTR line, int show)
{
    (void)module, (void)before, (void)line, (void)show;
    say("on");
    all();
    scheme(".None");
    all();
    scheme(".Default");
    MessageBeep(MB_ICONASTERISK);
    Sleep(GAP);
    say("done");
    char end[] = "opshell.exe exit";
    run(end);
    return 0;
}
