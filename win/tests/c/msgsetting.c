/* WM_SETTINGCHANGE's string between processes: this program started again
   as "msgsetting child" makes a window (ANSI and Unicode ones), and the
   parent sends it WM_SETTINGCHANGE with a string (from SendMessageA and
   SendMessageW) or none; the child's procedure answers with what it read
   (its length and first character), so the copy and the conversion
   between kinds show in the parent. Posting it, with and without a
   string, and WM_SETTINGCHANGE in the same process too. */
// libs: user32
#include <windows.h>
#include <stdio.h>
#include <string.h>

/* What a procedure read: length * 1000 + first character (0: no string). */
static LRESULT CALLBACK kid_w(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    if (m == WM_SETTINGCHANGE) {
        const WCHAR *s = (const WCHAR *)lp;
        return s ? (LRESULT)wcslen(s) * 1000 + s[0] : 0;
    }
    if (m == WM_USER + 5) {
        PostQuitMessage(0);
        return 0;
    }
    return DefWindowProcW(h, m, wp, lp);
}

static LRESULT CALLBACK kid_a(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    if (m == WM_SETTINGCHANGE) {
        const char *s = (const char *)lp;
        return s ? (LRESULT)strlen(s) * 1000 + (unsigned char)s[0] : 0;
    }
    if (m == WM_USER + 5) {
        PostQuitMessage(0);
        return 0;
    }
    return DefWindowProcA(h, m, wp, lp);
}

static int child(void)
{
    WNDCLASSW cw = {0};
    cw.lpfnWndProc = kid_w;
    cw.lpszClassName = L"MsgSettingKidW";
    RegisterClassW(&cw);
    WNDCLASSA ca = {0};
    ca.lpfnWndProc = kid_a;
    ca.lpszClassName = "MsgSettingKidA";
    RegisterClassA(&ca);
    CreateWindowExW(0, L"MsgSettingKidW", L"msgsetting kid", WS_POPUP, 0, 0, 10, 10, NULL, NULL, NULL, NULL);
    CreateWindowExA(0, "MsgSettingKidA", "msgsetting kid", WS_POPUP, 0, 0, 10, 10, NULL, NULL, NULL, NULL);
    MSG msg;
    while (GetMessageW(&msg, NULL, 0, 0) > 0)
        DispatchMessageW(&msg);
    return 0;
}

static void sends(const char *who, HWND h)
{
    printf("%s: SendMessageA \"Policy\": %lld\n", who, (long long)SendMessageA(h, WM_SETTINGCHANGE, 0, (LPARAM) "Policy"));
    printf("%s: SendMessageW L\"Environment\": %lld\n", who, (long long)SendMessageW(h, WM_SETTINGCHANGE, 0, (LPARAM)L"Environment"));
    printf("%s: SendMessageW no string: %lld\n", who, (long long)SendMessageW(h, WM_SETTINGCHANGE, SPI_SETWORKAREA, 0));
    DWORD_PTR r = 0;
    LRESULT ok = SendMessageTimeoutW(h, WM_SETTINGCHANGE, 0, (LPARAM)L"intl", SMTO_ABORTIFHUNG, 5000, &r);
    printf("%s: SendMessageTimeoutW L\"intl\": %lld %lld\n", who, (long long)ok, (long long)r);
    SetLastError(0);
    BOOL p = PostMessageW(h, WM_SETTINGCHANGE, 0, 0);
    printf("%s: PostMessageW no string: %d (error %lu)\n", who, p, GetLastError());
    SetLastError(0);
    p = PostMessageW(h, WM_SETTINGCHANGE, 0, (LPARAM)L"x");
    printf("%s: PostMessageW a string: %d (error %lu)\n", who, p, GetLastError());
}

int main(int argc, char **argv)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc > 1 && strcmp(argv[1], "child") == 0)
        return child();
    printf("-- in this process\n");
    WNDCLASSW cw = {0};
    cw.lpfnWndProc = kid_w;
    cw.lpszClassName = L"MsgSettingHereW";
    RegisterClassW(&cw);
    WNDCLASSA ca = {0};
    ca.lpfnWndProc = kid_a;
    ca.lpszClassName = "MsgSettingHereA";
    RegisterClassA(&ca);
    HWND hw = CreateWindowExW(0, L"MsgSettingHereW", L"", WS_POPUP, 0, 0, 10, 10, NULL, NULL, NULL, NULL);
    HWND ha = CreateWindowExA(0, "MsgSettingHereA", "", WS_POPUP, 0, 0, 10, 10, NULL, NULL, NULL, NULL);
    sends("wide here", hw);
    sends("ANSI here", ha);
    MSG msg;
    while (PeekMessageW(&msg, NULL, 0, 0, PM_REMOVE))
        ;

    printf("-- in another process\n");
    char path[MAX_PATH], cmd[MAX_PATH + 16];
    GetModuleFileNameA(NULL, path, MAX_PATH);
    snprintf(cmd, sizeof cmd, "\"%s\" child", path);
    STARTUPINFOA si = {sizeof si};
    PROCESS_INFORMATION pi;
    if (!CreateProcessA(NULL, cmd, NULL, NULL, FALSE, 0, NULL, NULL, &si, &pi)) {
        printf("CreateProcess failed: %lu\n", GetLastError());
        return 1;
    }
    HWND kw = NULL, ka = NULL;
    for (int i = 0; i < 1000 && (!kw || !ka); i++) {
        Sleep(10);
        kw = FindWindowW(L"MsgSettingKidW", L"msgsetting kid");
        ka = FindWindowA("MsgSettingKidA", "msgsetting kid");
    }
    printf("the child's windows: %d %d\n", kw != NULL, ka != NULL);
    if (kw && ka) {
        sends("wide there", kw);
        sends("ANSI there", ka);
        SendMessageW(kw, WM_USER + 5, 0, 0);
    }
    WaitForSingleObject(pi.hProcess, 10000);
    DWORD code = 1;
    GetExitCodeProcess(pi.hProcess, &code);
    printf("the child's exit code: %lu\n", code);
    CloseHandle(pi.hProcess);
    CloseHandle(pi.hThread);
    return 0;
}
