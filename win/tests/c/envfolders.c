/* The folders a program finds in its environment, as games look for a place
   for their saved games: they are there, can be written into, and are the
   ones SHGetFolderPath gives. */
// libs: shell32 user32
#include <windows.h>
#include <shlobj.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static void folder(const char *name, int number)
{
    char path[MAX_PATH] = "", known[MAX_PATH] = "";
    const char *value = getenv(name);
    DWORD n = GetEnvironmentVariableA(name, path, MAX_PATH), kind = GetFileAttributesA(path);
    printf("%s: set %d, both the same %d, a folder %d", name, n > 3 && n < MAX_PATH, value && strcmp(value, path) == 0,
           kind != INVALID_FILE_ATTRIBUTES && (kind & FILE_ATTRIBUTE_DIRECTORY) != 0);
    if (number >= 0)
        printf(", the shell's %d", SHGetFolderPathA(NULL, number, NULL, 0, known) == S_OK && lstrcmpiA(known, path) == 0);
    printf("\n");
}

int main(void)
{
    BOOL again;
    char text[300], name[MAX_COMPUTERNAME_LENGTH + 1], drive[10] = "", home[MAX_PATH] = "";
    DWORD n = sizeof name;
    folder("APPDATA", CSIDL_APPDATA);
    folder("LOCALAPPDATA", CSIDL_LOCAL_APPDATA);
    folder("USERPROFILE", CSIDL_PROFILE);
    folder("ProgramData", CSIDL_COMMON_APPDATA);
    folder("ALLUSERSPROFILE", CSIDL_COMMON_APPDATA);
    folder("ProgramFiles", CSIDL_PROGRAM_FILES);
    folder("PUBLIC", -1);
    folder("SystemRoot", CSIDL_WINDOWS);
    folder("TEMP", -1);

    GetEnvironmentVariableA("HOMEDRIVE", drive, sizeof drive);
    GetEnvironmentVariableA("HOMEPATH", home, sizeof home);
    lstrcatA(drive, home[0] == '\\' ? "" : "?");
    snprintf(text, sizeof text, "%s%s", drive, home);
    printf("home is the profile: %d\n", GetFileAttributesA(text) != INVALID_FILE_ATTRIBUTES && lstrcmpiA(text, getenv("USERPROFILE") ? getenv("USERPROFILE") : "") == 0);
    GetComputerNameA(name, &n);
    printf("the computer's name: %d\n", getenv("COMPUTERNAME") && strcmp(getenv("COMPUTERNAME"), name) == 0);

    /* A game's own folder for what it saves. */
    ExpandEnvironmentStringsA("%APPDATA%\\OpOS envfolders test", text, sizeof text);
    printf("made %d", CreateDirectoryA(text, NULL));
    again = CreateDirectoryA(text, NULL);
    printf(", again %d %lu", again, GetLastError());
    printf(", removed %d\n", RemoveDirectoryA(text));
    return 0;
}
