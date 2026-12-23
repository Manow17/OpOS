/* Keyboard translation without input: TranslateMessage on key messages
   made up with SetKeyboardState's shift, control, Alt and Caps Lock
   states (the WM_CHAR and WM_SYSCHAR it posts, with their lParams),
   ToUnicode and ToAscii, MapVirtualKey both ways, VkKeyScan for the
   printable ASCII characters, GetKeyState after SetKeyboardState, and
   GetKeyNameText. The US layout is the one compared: the host's reference
   run must be made with it. */
// libs: user32
#include "helpers/wndlog.h"
#include <string.h>

static HWND w;
static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    return DefWindowProcA(h, m, wp, lp);
}

static void tr(const char *what, UINT msg, UINT vk, UINT scan, int ext, int up, int prev, int alt)
{
    MSG m = {0};
    m.hwnd = w;
    m.message = msg;
    m.wParam = vk;
    m.lParam = 1 | (scan << 16) | (ext << 24) | (alt << 29) | (prev << 30) | (up << 31);
    BOOL r = TranslateMessage(&m);
    printf("%s: translate %d", what, r);
    MSG o;
    while (PeekMessageW(&o, NULL, 0, 0, PM_REMOVE)) {
        printf(" -> %04x %04llx %08llx", o.message, (unsigned long long)o.wParam, (unsigned long long)(o.lParam & 0xFFFFFFFF));
    }
    printf("\n");
}

static void st(int shift, int ctrl, int alt, int caps)
{
    BYTE k[256] = {0};
    if (shift) k[VK_SHIFT] = k[VK_LSHIFT] = 0x80;
    if (ctrl) k[VK_CONTROL] = k[VK_LCONTROL] = 0x80;
    if (alt) k[VK_MENU] = k[VK_LMENU] = 0x80;
    if (caps) k[VK_CAPITAL] = 1;
    SetKeyboardState(k);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    WNDCLASSA c = {0};
    c.lpfnWndProc = proc;
    c.lpszClassName = "P";
    RegisterClassA(&c);
    w = CreateWindowA("P", "p", WS_OVERLAPPEDWINDOW, 0, 0, 100, 100, NULL, NULL, NULL, NULL);
    MSG o;
    while (PeekMessageW(&o, NULL, 0, 0, PM_REMOVE))
        DispatchMessageW(&o);
    char klid[KL_NAMELENGTH];
    CHECK("GetKeyboardLayoutNameA", GetKeyboardLayoutNameA(klid));
    printf("layout name %s\n", klid);
    if (strcmp(klid, "00000409") != 0)
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: the host's keyboard layout is %s, not US (00000409)\n", klid);
    st(0, 0, 0, 0);
    tr("a", WM_KEYDOWN, 'A', 0x1E, 0, 0, 0, 0);
    tr("a up", WM_KEYUP, 'A', 0x1E, 0, 1, 1, 0);
    tr("1", WM_KEYDOWN, '1', 0x02, 0, 0, 0, 0);
    tr("space", WM_KEYDOWN, VK_SPACE, 0x39, 0, 0, 0, 0);
    tr("enter", WM_KEYDOWN, VK_RETURN, 0x1C, 0, 0, 0, 0);
    tr("numpad enter", WM_KEYDOWN, VK_RETURN, 0x1C, 1, 0, 0, 0);
    tr("tab", WM_KEYDOWN, VK_TAB, 0x0F, 0, 0, 0, 0);
    tr("back", WM_KEYDOWN, VK_BACK, 0x0E, 0, 0, 0, 0);
    tr("esc", WM_KEYDOWN, VK_ESCAPE, 0x01, 0, 0, 0, 0);
    tr("left", WM_KEYDOWN, VK_LEFT, 0x4B, 1, 0, 0, 0);
    tr("f1", WM_KEYDOWN, VK_F1, 0x3B, 0, 0, 0, 0);
    tr("shift", WM_KEYDOWN, VK_SHIFT, 0x2A, 0, 0, 0, 0);
    tr("oem1 ;", WM_KEYDOWN, VK_OEM_1, 0x27, 0, 0, 0, 0);
    tr("oem7 '", WM_KEYDOWN, VK_OEM_7, 0x28, 0, 0, 0, 0);
    tr("oem102", WM_KEYDOWN, VK_OEM_102, 0x56, 0, 0, 0, 0);
    tr("numpad 5", WM_KEYDOWN, VK_NUMPAD5, 0x4C, 0, 0, 0, 0);
    tr("decimal", WM_KEYDOWN, VK_DECIMAL, 0x53, 0, 0, 0, 0);
    tr("divide", WM_KEYDOWN, VK_DIVIDE, 0x35, 1, 0, 0, 0);
    tr("multiply", WM_KEYDOWN, VK_MULTIPLY, 0x37, 0, 0, 0, 0);
    tr("repeat a", WM_KEYDOWN, 'A', 0x1E, 0, 0, 1, 0);
    tr("packet", WM_KEYDOWN, VK_PACKET, 0xE9, 0, 0, 0, 0);
    tr("sys a", WM_SYSKEYDOWN, 'A', 0x1E, 0, 0, 0, 1);
    tr("char", WM_CHAR, 'A', 0x1E, 0, 0, 0, 0);
    tr("vk 0", WM_KEYDOWN, 0, 0, 0, 0, 0, 0);
    tr("vk e8", WM_KEYDOWN, 0xE8, 0, 0, 0, 0, 0);
    st(1, 0, 0, 0);
    tr("shift a", WM_KEYDOWN, 'A', 0x1E, 0, 0, 0, 0);
    tr("shift 1", WM_KEYDOWN, '1', 0x02, 0, 0, 0, 0);
    tr("shift 2", WM_KEYDOWN, '2', 0x03, 0, 0, 0, 0);
    tr("shift oem1", WM_KEYDOWN, VK_OEM_1, 0x27, 0, 0, 0, 0);
    tr("shift space", WM_KEYDOWN, VK_SPACE, 0x39, 0, 0, 0, 0);
    tr("shift tab", WM_KEYDOWN, VK_TAB, 0x0F, 0, 0, 0, 0);
    tr("shift enter", WM_KEYDOWN, VK_RETURN, 0x1C, 0, 0, 0, 0);
    tr("shift numpad5", WM_KEYDOWN, VK_NUMPAD5, 0x4C, 0, 0, 0, 0);
    st(0, 0, 0, 1);
    tr("caps a", WM_KEYDOWN, 'A', 0x1E, 0, 0, 0, 0);
    tr("caps 1", WM_KEYDOWN, '1', 0x02, 0, 0, 0, 0);
    tr("caps oem1", WM_KEYDOWN, VK_OEM_1, 0x27, 0, 0, 0, 0);
    st(1, 0, 0, 1);
    tr("caps shift a", WM_KEYDOWN, 'A', 0x1E, 0, 0, 0, 0);
    tr("caps shift 1", WM_KEYDOWN, '1', 0x02, 0, 0, 0, 0);
    st(0, 1, 0, 0);
    tr("ctrl a", WM_KEYDOWN, 'A', 0x1E, 0, 0, 0, 0);
    tr("ctrl z", WM_KEYDOWN, 'Z', 0x2C, 0, 0, 0, 0);
    tr("ctrl 2", WM_KEYDOWN, '2', 0x03, 0, 0, 0, 0);
    tr("ctrl 6", WM_KEYDOWN, '6', 0x07, 0, 0, 0, 0);
    tr("ctrl [", WM_KEYDOWN, VK_OEM_4, 0x1A, 0, 0, 0, 0);
    tr("ctrl ]", WM_KEYDOWN, VK_OEM_6, 0x1B, 0, 0, 0, 0);
    tr("ctrl \\", WM_KEYDOWN, VK_OEM_5, 0x2B, 0, 0, 0, 0);
    tr("ctrl -", WM_KEYDOWN, VK_OEM_MINUS, 0x0C, 0, 0, 0, 0);
    tr("ctrl space", WM_KEYDOWN, VK_SPACE, 0x39, 0, 0, 0, 0);
    tr("ctrl enter", WM_KEYDOWN, VK_RETURN, 0x1C, 0, 0, 0, 0);
    tr("ctrl back", WM_KEYDOWN, VK_BACK, 0x0E, 0, 0, 0, 0);
    tr("ctrl tab", WM_KEYDOWN, VK_TAB, 0x0F, 0, 0, 0, 0);
    tr("ctrl esc", WM_KEYDOWN, VK_ESCAPE, 0x01, 0, 0, 0, 0);
    st(1, 1, 0, 0);
    tr("ctrl shift a", WM_KEYDOWN, 'A', 0x1E, 0, 0, 0, 0);
    tr("ctrl shift 2", WM_KEYDOWN, '2', 0x03, 0, 0, 0, 0);
    tr("ctrl shift 6", WM_KEYDOWN, '6', 0x07, 0, 0, 0, 0);
    tr("ctrl shift -", WM_KEYDOWN, VK_OEM_MINUS, 0x0C, 0, 0, 0, 0);
    st(0, 0, 1, 0);
    tr("alt a sys", WM_SYSKEYDOWN, 'A', 0x1E, 0, 0, 0, 1);
    tr("alt a key", WM_KEYDOWN, 'A', 0x1E, 0, 0, 0, 1);
    tr("alt menu", WM_SYSKEYDOWN, VK_MENU, 0x38, 0, 0, 0, 1);
    tr("alt space", WM_SYSKEYDOWN, VK_SPACE, 0x39, 0, 0, 0, 1);
    st(0, 1, 1, 0);
    tr("ctrl alt a", WM_KEYDOWN, 'A', 0x1E, 0, 0, 0, 1);
    st(0, 0, 0, 0);
    /* ToUnicode and ToAscii. */
    BYTE k[256] = {0};
    WCHAR buf[8];
    int n = ToUnicode('A', 0x1E, k, buf, 8, 0);
    printf("ToUnicode a: %d %04x\n", n, buf[0]);
    k[VK_SHIFT] = 0x80;
    n = ToUnicode('A', 0x1E, k, buf, 8, 0);
    printf("ToUnicode A: %d %04x\n", n, buf[0]);
    n = ToUnicode(VK_F1, 0x3B, k, buf, 8, 0);
    printf("ToUnicode f1: %d\n", n);
    n = ToUnicode('A', 0x1E | 0x8000, k, buf, 8, 0);
    printf("ToUnicode a up: %d %04x\n", n, buf[0]);
    WORD a2[2] = {0};
    n = ToAscii('2', 0x03, k, a2, 0);
    printf("ToAscii @: %d %04x\n", n, a2[0]);
    /* MapVirtualKey. */
    UINT vks[] = {'A', '1', VK_SHIFT, VK_LSHIFT, VK_RSHIFT, VK_CONTROL, VK_RCONTROL, VK_MENU, VK_RMENU, VK_RETURN, VK_LEFT, VK_DELETE, VK_NUMPAD0,
                  VK_OEM_1, VK_OEM_PLUS, VK_SPACE, VK_F12, VK_PAUSE, VK_DIVIDE, VK_SNAPSHOT, VK_LWIN, VK_APPS, VK_NUMLOCK, VK_CAPITAL, VK_ESCAPE,
                  /* Media keys. */
                  0xAC, 0xAD, 0xAE, 0xAF, 0xB0, 0xB1, 0xB2, 0xB3, 0xB7, 0};
    for (int i = 0; vks[i]; i++)
        printf("vk %02x: sc %02x  sc-ex %04x  char %08x\n", vks[i], MapVirtualKeyW(vks[i], MAPVK_VK_TO_VSC), MapVirtualKeyW(vks[i], MAPVK_VK_TO_VSC_EX),
               MapVirtualKeyW(vks[i], MAPVK_VK_TO_CHAR));
    UINT scs[] = {0x1E, 0x02, 0x2A, 0x36, 0x1D, 0x38, 0x1C, 0x4B, 0x53, 0x52, 0x47, 0x3B, 0x57, 0x45, 0x46, 0x37, 0x35, 0x5B, 0x5D, 0x56, 0x29, 0xE01D, 0xE038, 0xE04B, 0xE01C, 0xE035,
                  0xE010, 0xE019, 0xE020, 0xE021, 0xE022, 0xE024, 0xE02E, 0xE030, 0xE032, 0};
    for (int i = 0; scs[i]; i++)
        printf("sc %04x: vk %02x  vk-ex %02x\n", scs[i], MapVirtualKeyW(scs[i], MAPVK_VSC_TO_VK), MapVirtualKeyW(scs[i], MAPVK_VSC_TO_VK_EX));
    const char *chars = "aA1!@ \t\r\n;:'\"`~[{]}\\|,<.>/?-_=+\x7f\x01\x1b";
    for (const char *p = chars; *p; p++)
        printf("VkKeyScan %02x: %04x\n", (unsigned char)*p, (unsigned short)VkKeyScanA(*p));
    printf("GetKeyState(shift) %d a %d\n", GetKeyState(VK_SHIFT), GetKeyState('A'));
    st(1, 0, 0, 1);
    printf("after set: shift %d lshift %d rshift %d caps %d control %d\n", GetKeyState(VK_SHIFT), GetKeyState(VK_LSHIFT), GetKeyState(VK_RSHIFT), GetKeyState(VK_CAPITAL), GetKeyState(VK_CONTROL));
    /* Names of keys: plain, extended, and with "do not care" (bit 25). */
    LONG names[] = {0x1E << 16, 0x02 << 16, 0x39 << 16, 0x1C << 16, 0x011C << 16, 0x2A << 16, 0x36 << 16, 0x1D << 16, 0x011D << 16,
                    0x38 << 16, 0x0138 << 16, 0x3B << 16, 0x58 << 16, 0x4B << 16, 0x014B << 16, 0x0153 << 16, 0x53 << 16,
                    0x01 << 16, 0x0E << 16, 0x0F << 16, 0x27 << 16, 0x0135 << 16, 0x37 << 16, 0x2A << 16 | 1 << 25, 0};
    for (int i = 0; names[i]; i++) {
        char name[64] = "";
        int ln = GetKeyNameTextA(names[i], name, 64);
        printf("name %08lx: %d %s\n", (unsigned long)names[i], ln, name);
    }
    WCHAR wname[4];
    CHECK("GetKeyNameTextW(a, 4)", GetKeyNameTextW(0x1E << 16, wname, 4));
    char tiny[3];
    int sn = GetKeyNameTextA(0x39 << 16, tiny, 3);
    printf("name space in 3: %d %.2s\n", sn, tiny);
    CHECK("GetKeyboardLayout != 0", GetKeyboardLayout(0) != NULL);
    CHECK("GetKeyboardType(0)", GetKeyboardType(0));
    /* The thread's own state goes back to nothing pressed. */
    st(0, 0, 0, 0);
    printf("shift %d caps %d\n", GetKeyState(VK_SHIFT), GetKeyState(VK_CAPITAL));
    return 0;
}
