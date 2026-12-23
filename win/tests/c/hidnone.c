/* hid.dll without a HID device: HidD_GetHidGuid; the HidD_ functions on
   handles that are none, or something else's; the HidP_ functions on what
   is no preparsed data, and what they leave alone then; the difference of
   two usage lists; and every keyboard usage as i8042 scan codes, with the
   modifiers and locks that change them.

   (HidP_MaxUsageListLength, HidP_MaxDataListLength and
   HidD_FreePreparsedData crash on Windows when the block is null.) */
// libs: hid
#include <windows.h>
#include <hidsdi.h>
#include <stdio.h>
#include <string.h>

#define COUNT(a) (int)(sizeof(a) / sizeof(a[0]))
#define UNTOUCHED 0xCC

static void bytes(const char *what, const void *p, int n)
{
    const unsigned char *b = p;
    printf("%s:", what);
    for (int i = 0; i < n; i++)
        printf(" %02x", b[i]);
    printf("\n");
}

/* --------------------------------------------------------- handles ---- */

static unsigned char buffer[64];

/* What a call returns, its last error, and whether it wrote anything. */
#define REFUSED(call)                                                         \
    do {                                                                      \
        memset(buffer, UNTOUCHED, sizeof buffer);                             \
        SetLastError(777);                                                    \
        int ok_ = (call);                                                     \
        DWORD error_ = GetLastError();                                        \
        int wrote_ = 0;                                                       \
        for (int i_ = 0; i_ < COUNT(buffer); i_++)                            \
            wrote_ |= buffer[i_] != UNTOUCHED;                                \
        printf("  %s: %d, error %lu%s\n", #call, ok_, error_, wrote_ ? ", wrote" : ""); \
    } while (0)

static void handle(const char *what, HANDLE h)
{
    PHIDP_PREPARSED_DATA block = (PHIDP_PREPARSED_DATA)buffer;
    HIDD_CONFIGURATION configuration;
    printf("%s\n", what);
    REFUSED(HidD_GetAttributes(h, (PHIDD_ATTRIBUTES)buffer));
    REFUSED(HidD_GetPreparsedData(h, &block));
    printf("  the block's pointer is %s\n", block == (PHIDP_PREPARSED_DATA)buffer ? "untouched" : "changed");
    REFUSED(HidD_FlushQueue(h));
    REFUSED(HidD_GetConfiguration(h, (PHIDD_CONFIGURATION)buffer, sizeof configuration));
    REFUSED(HidD_GetConfiguration(h, (PHIDD_CONFIGURATION)buffer, sizeof configuration - 1));
    memset(&configuration, 0, sizeof configuration);
    configuration.size = sizeof configuration;
    REFUSED(HidD_SetConfiguration(h, &configuration, sizeof configuration));
    /* The cookie that HidD_GetConfiguration leaves is its own address. */
    HidD_GetConfiguration(h, &configuration, sizeof configuration);
    printf("  the cookie is %s\n", configuration.cookie == (PVOID)GetProcAddress(GetModuleHandleA("hid.dll"), "HidD_GetConfiguration") ? "the function" : "something else");
    REFUSED(HidD_SetConfiguration(h, &configuration, sizeof configuration));
    REFUSED(HidD_SetConfiguration(h, &configuration, sizeof configuration - 1));
    REFUSED(HidD_GetFeature(h, buffer, 8));
    REFUSED(HidD_SetFeature(h, buffer, 8));
    REFUSED(HidD_GetInputReport(h, buffer, 8));
    REFUSED(HidD_SetOutputReport(h, buffer, 8));
    REFUSED(HidD_GetNumInputBuffers(h, (PULONG)buffer));
    REFUSED(HidD_SetNumInputBuffers(h, 32));
    REFUSED(HidD_GetPhysicalDescriptor(h, buffer, sizeof buffer));
    REFUSED(HidD_GetManufacturerString(h, buffer, sizeof buffer));
    REFUSED(HidD_GetProductString(h, buffer, sizeof buffer));
    REFUSED(HidD_GetSerialNumberString(h, buffer, sizeof buffer));
    REFUSED(HidD_GetIndexedString(h, 1, buffer, sizeof buffer));
}

static void handles(void)
{
    char path[MAX_PATH];
    HANDLE h;
    handle("null", NULL);
    handle("INVALID_HANDLE_VALUE", INVALID_HANDLE_VALUE);
    handle("a number that is no handle", (HANDLE)0x123454);
    h = CreateEventA(NULL, FALSE, FALSE, NULL);
    handle("an event", h);
    CloseHandle(h);
    GetModuleFileNameA(NULL, path, sizeof path);
    h = CreateFileA(path, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    handle("this program's file", h);
    CloseHandle(h);
    h = CreateFileA("NUL", GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, NULL, OPEN_EXISTING, 0, NULL);
    handle("NUL", h);
    CloseHandle(h);
}

/* --------------------------------------------- no preparsed data ---- */

/* What a call returns, then what became of the length 5 and the list. */
#define STATUS(call)                                                          \
    do {                                                                      \
        memset(list, UNTOUCHED, sizeof space);                                \
        length = 5;                                                           \
        words = 5;                                                            \
        unsigned long s_ = (unsigned long)(call);                             \
        int wrote_ = 0;                                                       \
        for (int i_ = 0; i_ < (int)sizeof space; i_++)                        \
            wrote_ |= list[i_] != UNTOUCHED;                                  \
        printf("  %s: %08lx%s%s\n", #call, s_, wrote_ ? ", wrote" : "", length != 5 || words != 5 ? ", length changed" : ""); \
    } while (0)

static void block(const char *what, PHIDP_PREPARSED_DATA pp)
{
    static ULONGLONG space[75];
    unsigned char *const list = (unsigned char *)space;
    static char report[8];
    USAGE usages[5] = {1, 2, 3, 4, 5};
    ULONG length;
    USHORT words;
    printf("%s\n", what);
    if (pp) {
        STATUS(HidP_MaxUsageListLength(HidP_Input, 0, pp));
        STATUS(HidP_MaxDataListLength(HidP_Input, pp));
    }
    STATUS(HidP_GetCaps(pp, (PHIDP_CAPS)list));
    STATUS(HidP_GetLinkCollectionNodes((PHIDP_LINK_COLLECTION_NODE)list, &length, pp));
    /* (In brackets: hidpi.h has macros of these names, too.) */
    STATUS((HidP_GetButtonCaps)(HidP_Input, (PHIDP_BUTTON_CAPS)list, &words, pp));
    STATUS((HidP_GetValueCaps)(HidP_Input, (PHIDP_VALUE_CAPS)list, &words, pp));
    STATUS(HidP_GetSpecificButtonCaps(HidP_Input, 9, 0, 1, (PHIDP_BUTTON_CAPS)list, &words, pp));
    STATUS(HidP_GetSpecificValueCaps((HIDP_REPORT_TYPE)7, 1, 0, 0x30, (PHIDP_VALUE_CAPS)list, &words, pp));
    STATUS(HidP_InitializeReportForID(HidP_Input, 0, pp, (PCHAR)list, 8));
    STATUS(HidP_GetData(HidP_Input, (PHIDP_DATA)list, &length, pp, report, 8));
    STATUS(HidP_SetData(HidP_Input, (PHIDP_DATA)list, &length, pp, report, 8));
    STATUS(HidP_GetUsages(HidP_Input, 9, 0, (PUSAGE)list, &length, pp, report, 8));
    STATUS(HidP_GetUsages(HidP_Input, 0, 0, (PUSAGE)list, &length, pp, report, 8));
    STATUS(HidP_GetUsagesEx(HidP_Input, 0, (PUSAGE_AND_PAGE)list, &length, pp, report, 8));
    STATUS(HidP_SetUsages(HidP_Input, 9, 0, usages, &length, pp, report, 8));
    STATUS(HidP_UnsetUsages(HidP_Input, 9, 0, usages, &length, pp, report, 8));
    STATUS(HidP_GetUsageValue(HidP_Input, 1, 0, 0x30, (PULONG)list, pp, report, 8));
    STATUS(HidP_SetUsageValue(HidP_Input, 1, 0, 0x30, 1, pp, report, 8));
    STATUS(HidP_GetScaledUsageValue(HidP_Input, 1, 0, 0x30, (PLONG)list, pp, report, 8));
    STATUS(HidP_SetScaledUsageValue(HidP_Input, 1, 0, 0x30, 1, pp, report, 8));
    STATUS(HidP_GetUsageValueArray(HidP_Input, 1, 0, 0x30, (PCHAR)list, 8, pp, report, 8));
    STATUS(HidP_SetUsageValueArray(HidP_Input, 1, 0, 0x30, (PCHAR)list, 8, pp, report, 8));
    bytes("  the report", report, sizeof report);
}

static void blocks(void)
{
    static ULONGLONG zeros[8], start[8];
    BOOLEAN freed;
    DWORD error;
    memcpy(start, "OpOSHidP", 8);
    block("null", NULL);
    block("zeros", (PHIDP_PREPARSED_DATA)zeros);
    block("the first bytes of OpOS's own, and nothing", (PHIDP_PREPARSED_DATA)start);
    SetLastError(777);
    freed = HidD_FreePreparsedData((PHIDP_PREPARSED_DATA)zeros);
    error = GetLastError();
    printf("freed: %d, error %lu\n", freed, error);
}

/* ------------------------------------------------------ usage lists ---- */

static void difference(const char *what, const USAGE *before, const USAGE *now, ULONG n)
{
    USAGE b[6], c[6], gone[6], new[6];
    unsigned long s;
    memcpy(b, before, sizeof b);
    memcpy(c, now, sizeof c);
    memset(gone, UNTOUCHED, sizeof gone);
    memset(new, UNTOUCHED, sizeof new);
    s = (unsigned long)HidP_UsageListDifference(b, c, gone, new, n);
    printf("%s: %08lx, gone", what, s);
    for (int i = 0; i < 6; i++)
        printf(" %x", gone[i]);
    printf(", new");
    for (int i = 0; i < 6; i++)
        printf(" %x", new[i]);
    printf("\n");
}

static void differences(void)
{
    static const USAGE none[6] = {0}, a[6] = {1, 2, 3}, b[6] = {3, 4, 1}, full[6] = {1, 2, 3, 4, 5, 6}, twice[6] = {7, 7, 2}, hole[6] = {1, 0, 3};
    difference("none, none", none, none, 6);
    difference("none, some", none, a, 6);
    difference("some, none", a, none, 6);
    difference("some, others", a, b, 6);
    difference("some, others, 2 of them", a, b, 2);
    difference("full, some", full, b, 6);
    difference("the same", full, full, 6);
    difference("twice, some", twice, a, 6);
    difference("some, twice", a, twice, 6);
    difference("a hole, full", hole, full, 6);
    difference("no length", a, b, 0);
}

/* ------------------------------------------------------- scan codes ---- */

static char codes[200];
static BOOLEAN answer = TRUE;

static BOOLEAN NTAPI insert(PVOID context, PCHAR code, ULONG n)
{
    char *end = codes + strlen(codes);
    if (context != codes)
        end += sprintf(end, " (another context)");
    for (ULONG i = 0; i < n; i++)
        end += sprintf(end, " %02x", (unsigned char)code[i]);
    strcpy(end, ";");
    return answer;
}

/* The status; the codes are in `codes` then, the new state in `state`. */
static unsigned long translate(USAGE *usages, ULONG n, int action, ULONG *state)
{
    HIDP_KEYBOARD_MODIFIER_STATE m;
    unsigned long s;
    m.ul = *state;
    codes[0] = 0;
    s = (unsigned long)HidP_TranslateUsagesToI8042ScanCodes(usages, n, (HIDP_KEYBOARD_DIRECTION)action, &m, insert, codes);
    *state = m.ul;
    return s;
}

static void list(const char *what, USAGE *usages, ULONG n, int action, ULONG before)
{
    ULONG state = before;
    unsigned long s = translate(usages, n, action, &state);
    printf("%s: %08lx, state %lx to %lx,%s\n", what, s, before, state, codes);
}

static void scan_codes(void)
{
    /* Left and right Ctrl, Shift, Alt and GUI; Caps, Scroll and Num Lock;
       and some together. */
    static const ULONG states[] = {0x1, 0x2, 0x4, 0x8, 0x10, 0x20, 0x40, 0x80, 0x100, 0x200, 0x400, 0x402, 0x420, 0x401, 0x500, 0x44, 0x7FF};
    USAGE some[] = {4, 5, 0, 6}, bad[] = {4, 0xFF, 5}, shifted[] = {0xE1, 0x4F}, nothing[] = {0};
    int known = 0;
    for (int u = 0; u < 0x100; u++) {
        USAGE usage = (USAGE)u;
        ULONG down = 0, up = 0;
        char pressed[sizeof codes];
        unsigned long s = translate(&usage, 1, HidP_Keyboard_Make, &down), t;
        strcpy(pressed, codes);
        t = translate(&usage, 1, HidP_Keyboard_Break, &up);
        if (s == HIDP_STATUS_SUCCESS && t == s)
            printf("%02x:%s state %lx, then%s state %lx\n", u, pressed, down, codes, up);
        else
            printf("%02x: %08lx, %08lx\n", u, s, t);
    }
    for (int u = 0x100; u < 0x10000; u++) {
        USAGE usage = (USAGE)u;
        ULONG state = 0;
        known += translate(&usage, 1, HidP_Keyboard_Make, &state) == HIDP_STATUS_SUCCESS;
    }
    printf("beyond ff: %d\n", known);

    for (int i = 0; i < COUNT(states); i++) {
        printf("with state %lx\n", states[i]);
        for (int u = 1; u < 0x100; u++)
            for (int action = HidP_Keyboard_Break; action <= HidP_Keyboard_Make; action++) {
                USAGE usage = (USAGE)u;
                char plain[sizeof codes];
                ULONG zero = 0, state = states[i];
                translate(&usage, 1, action, &zero);
                strcpy(plain, codes);
                translate(&usage, 1, action, &state);
                if (strcmp(plain, codes) != 0 || state != states[i])
                    printf("  %02x %s:%s state %lx\n", u, action == HidP_Keyboard_Make ? "down" : "up", codes, state);
            }
    }

    list("a zero ends the list", some, 4, HidP_Keyboard_Make, 0);
    list("no key's usage", bad, 3, HidP_Keyboard_Make, 0);
    list("Shift, then End", shifted, 2, HidP_Keyboard_Make, 0x400);
    list("nothing", nothing, 1, HidP_Keyboard_Make, 0);
    list("no length", some, 0, HidP_Keyboard_Make, 0);
    list("action 2", some, 2, 2, 0);
    answer = FALSE;
    list("the callback says no", some, 2, HidP_Keyboard_Make, 0);
}

int main(void)
{
    typedef NTSTATUS(NTAPI * VERSION)(PULONG);
    VERSION version = (VERSION)(void *)GetProcAddress(GetModuleHandleA("hid.dll"), "HidP_GetVersionInternal");
    GUID guid;
    ULONG number = 0;
    unsigned long s;

    HidD_GetHidGuid(&guid);
    bytes("the HID interface", &guid, sizeof guid);
    s = version ? (unsigned long)version(&number) : 0;
    printf("version: %08lx, %lu\n", s, number);
    puts("== handles");
    handles();
    puts("== no preparsed data");
    blocks();
    puts("== usage lists");
    differences();
    puts("== scan codes");
    scan_codes();
    return 0;
}
