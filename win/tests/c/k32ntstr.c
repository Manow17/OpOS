/* ntdll's strings, as programs find them with GetProcAddress: making,
 * copying, appending, comparing and converting them, with too little room. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

typedef struct {
    USHORT length, maximum;
    WCHAR *buffer;
} STR;
typedef struct {
    USHORT length, maximum;
    char *buffer;
} ANSI;

static void *find(const char *name)
{
    void *p = (void *)GetProcAddress(GetModuleHandleA("ntdll"), name);
    if (!p)
        printf("no %s\n", name);
    return p;
}

#define FN(type, name, ...) type(WINAPI *name)(__VA_ARGS__) = (type(WINAPI *)(__VA_ARGS__))find(#name)
#define TEXT_OF(s) {sizeof(s) - sizeof(WCHAR), sizeof(s), s}

static WCHAR wide[70000];
static char narrow[70000];

/* The string, and the character behind it if the buffer has one. */
static void show(const char *what, LONG status, const STR *s)
{
    int i;
    printf("%s: %lx, %u of %u%s", what, status, s->length, s->maximum, s->buffer ? "" : ", no buffer");
    for (i = 0; s->buffer && i < s->length / 2 && i < 8; i++)
        printf(" %x", s->buffer[i]);
    if (s->buffer && s->maximum >= s->length + 2 && s->length < 100)
        printf(", then %x", s->buffer[s->length / 2]);
    printf("\n");
}

static void show_ansi(const char *what, LONG status, const ANSI *s)
{
    int i;
    printf("%s: %lx, %u of %u%s", what, status, s->length, s->maximum, s->buffer ? "" : ", no buffer");
    for (i = 0; s->buffer && i < s->length && i < 8; i++)
        printf(" %x", s->buffer[i] & 0xFF);
    printf("\n");
}

static void making(void)
{
    FN(void, RtlInitUnicodeString, STR *, const WCHAR *);
    FN(LONG, RtlInitUnicodeStringEx, STR *, const WCHAR *);
    FN(void, RtlInitAnsiString, ANSI *, const char *);
    FN(void, RtlInitString, ANSI *, const char *);
    FN(void, RtlFreeUnicodeString, STR *);
    FN(BOOLEAN, RtlCreateUnicodeString, STR *, const WCHAR *);
    FN(BOOLEAN, RtlCreateUnicodeStringFromAsciiz, STR *, const char *);
    FN(LONG, RtlDuplicateUnicodeString, ULONG, const STR *, STR *);
    STR s, abc = TEXT_OF(L"abc"), empty = TEXT_OF(L"");
    ANSI a;
    LONG r;
    int i;
    for (i = 0; i < 69999; i++) {
        wide[i] = L'x';
        narrow[i] = 'x';
    }
    RtlInitUnicodeString(&s, L"abc");
    show("init", 0, &s);
    RtlInitUnicodeString(&s, NULL);
    show("init with nothing", 0, &s);
    RtlInitUnicodeString(&s, wide);
    printf("init, too long: %u of %u\n", s.length, s.maximum);
    memset(&s, 0, sizeof s);
    r = RtlInitUnicodeStringEx(&s, wide);
    printf("init and ask, too long: %lx, %u of %u\n", r, s.length, s.maximum);
    wide[32766] = 0;
    r = RtlInitUnicodeStringEx(&s, wide);
    printf("just not: %lx, %u of %u\n", r, s.length, s.maximum);
    RtlInitAnsiString(&a, "abc");
    show_ansi("ansi", 0, &a);
    RtlInitString(&a, NULL);
    show_ansi("ansi with nothing", 0, &a);
    RtlInitAnsiString(&a, narrow);
    printf("ansi, too long: %u of %u\n", a.length, a.maximum);

    r = RtlCreateUnicodeString(&s, L"hey");
    show("create", r, &s);
    RtlFreeUnicodeString(&s);
    show("freed", 0, &s);
    r = RtlCreateUnicodeStringFromAsciiz(&s, "h\xe9y");
    show("create from ansi", r, &s);
    RtlFreeUnicodeString(&s);
    r = RtlCreateUnicodeStringFromAsciiz(&s, NULL);
    show("create from nothing", r, &s);
    RtlFreeUnicodeString(&s);
    for (i = 0; i < 5; i++) {
        memset(&s, 0, sizeof s);
        r = RtlDuplicateUnicodeString(i, &abc, &s);
        show("duplicate", r, &s);
        RtlFreeUnicodeString(&s);
        r = RtlDuplicateUnicodeString(i, &empty, &s);
        show("duplicate an empty one", r, &s);
        RtlFreeUnicodeString(&s);
    }
}

static void joining(void)
{
    FN(void, RtlCopyUnicodeString, STR *, const STR *);
    FN(LONG, RtlAppendUnicodeToString, STR *, const WCHAR *);
    FN(LONG, RtlAppendUnicodeStringToString, STR *, const STR *);
    STR s, abcd = TEXT_OF(L"abcd");
    WCHAR buffer[20];
    LONG r;
    USHORT i;
    s.buffer = buffer;
    for (i = 0; i < 12; i++) {
        memset(buffer, 0xAA, sizeof buffer);
        s.length = 77;
        s.maximum = i;
        RtlCopyUnicodeString(&s, &abcd);
        show("copy", 0, &s);
    }
    RtlCopyUnicodeString(&s, NULL);
    show("copy nothing", 0, &s);
    for (i = 9; i < 15; i++) {
        memset(buffer, 0xAA, sizeof buffer);
        buffer[0] = 'z';
        buffer[1] = 'y';
        s.length = 4;
        s.maximum = i;
        r = RtlAppendUnicodeToString(&s, L"abc");
        show("append", r, &s);
        s.length = 4;
        r = RtlAppendUnicodeStringToString(&s, &abcd);
        show("append a string", r, &s);
    }
    r = RtlAppendUnicodeToString(&s, NULL);
    show("append nothing", r, &s);
}

static void comparing(void)
{
    FN(LONG, RtlCompareUnicodeString, const STR *, const STR *, BOOLEAN);
    FN(BOOLEAN, RtlEqualUnicodeString, const STR *, const STR *, BOOLEAN);
    FN(BOOLEAN, RtlPrefixUnicodeString, const STR *, const STR *, BOOLEAN);
    FN(WCHAR, RtlUpcaseUnicodeChar, WCHAR);
    FN(WCHAR, RtlDowncaseUnicodeChar, WCHAR);
    FN(LONG, RtlUpcaseUnicodeString, STR *, const STR *, BOOLEAN);
    FN(LONG, RtlDowncaseUnicodeString, STR *, const STR *, BOOLEAN);
    FN(void, RtlFreeUnicodeString, STR *);
    STR all[] = {TEXT_OF(L""), TEXT_OF(L"ab"), TEXT_OF(L"abc"), TEXT_OF(L"ABD"), TEXT_OF(L"\x00e9"), TEXT_OF(L"\x00c9z"), TEXT_OF(L"\x00df")}, s;
    static const WCHAR letters[] = L"aZ\x00e9\x00d7\x00df\x00ff\x0130\x0131\x03c2\x0416\x00b5\x01c5\x1f80\x0526\x13a0\x212a";
    WCHAR buffer[10] = {0};
    LONG r;
    int i, k;
    for (i = 0; i < 7; i++) {
        for (k = 0; k < 7; k++)
            printf("%ld,%ld,%d%d%d%d ", RtlCompareUnicodeString(&all[i], &all[k], 0), RtlCompareUnicodeString(&all[i], &all[k], 1), RtlEqualUnicodeString(&all[i], &all[k], 0),
                   RtlEqualUnicodeString(&all[i], &all[k], 1), RtlPrefixUnicodeString(&all[i], &all[k], 0), RtlPrefixUnicodeString(&all[i], &all[k], 1));
        printf("\n");
    }
    for (i = 0; letters[i]; i++)
        printf("%x: %x %x\n", letters[i], RtlUpcaseUnicodeChar(letters[i]), RtlDowncaseUnicodeChar(letters[i]));
    r = RtlUpcaseUnicodeString(&s, &all[2], TRUE);
    show("upper case", r, &s);
    RtlFreeUnicodeString(&s);
    s.buffer = buffer;
    s.maximum = 5;
    r = RtlUpcaseUnicodeString(&s, &all[2], FALSE);
    show("too short", r, &s);
    s.maximum = 6;
    r = RtlDowncaseUnicodeString(&s, &all[3], FALSE);
    show("lower case", r, &s);
}

static void ansi(void)
{
    FN(LONG, RtlAnsiStringToUnicodeString, STR *, const ANSI *, BOOLEAN);
    FN(LONG, RtlUnicodeStringToAnsiString, ANSI *, const STR *, BOOLEAN);
    FN(void, RtlFreeUnicodeString, STR *);
    FN(void, RtlFreeAnsiString, ANSI *);
    FN(LONG, RtlMultiByteToUnicodeN, WCHAR *, ULONG, ULONG *, const char *, ULONG);
    FN(LONG, RtlUnicodeToMultiByteN, char *, ULONG, ULONG *, const WCHAR *, ULONG);
    FN(LONG, RtlMultiByteToUnicodeSize, ULONG *, const char *, ULONG);
    FN(LONG, RtlUnicodeToMultiByteSize, ULONG *, const WCHAR *, ULONG);
    ANSI a = {5, 6, "h\xe9llo"}, b;
    STR s, t = TEXT_OF(L"h\x00e9l\x20acx\x4e00");
    WCHAR buffer[20];
    char bytes[20];
    ULONG n;
    LONG r;
    USHORT i;
    r = RtlAnsiStringToUnicodeString(&s, &a, TRUE);
    show("from ansi", r, &s);
    RtlFreeUnicodeString(&s);
    s.buffer = buffer;
    memset(buffer, 0, sizeof buffer);
    for (i = 10; i < 14; i++) {
        s.length = 0;
        s.maximum = i;
        r = RtlAnsiStringToUnicodeString(&s, &a, FALSE);
        show("into a buffer", r, &s);
    }
    r = RtlUnicodeStringToAnsiString(&b, &t, TRUE);
    show_ansi("to ansi", r, &b);
    RtlFreeAnsiString(&b);
    show_ansi("freed", 0, &b);
    b.buffer = bytes;
    for (i = 0; i < 8; i++) {
        memset(bytes, '.', sizeof bytes);
        b.length = 3;
        b.maximum = i;
        r = RtlUnicodeStringToAnsiString(&b, &t, FALSE);
        show_ansi("into a buffer", r, &b);
        printf("  then %x %x\n", bytes[b.length], bytes[i]);
    }
    memset(buffer, 0, sizeof buffer);
    r = RtlMultiByteToUnicodeN(buffer, 5, &n, "h\xe9llo", 5);
    printf("bytes: %lx, %lu, %x %x %x\n", r, n, buffer[0], buffer[1], buffer[2]);
    r = RtlUnicodeToMultiByteN(bytes, 3, &n, t.buffer, t.length);
    printf("characters: %lx, %lu, %x %x %x\n", r, n, bytes[0] & 0xFF, bytes[1] & 0xFF, bytes[2] & 0xFF);
    r = RtlMultiByteToUnicodeSize(&n, "hello", 5);
    printf("sizes: %lx %lu", r, n);
    r = RtlUnicodeToMultiByteSize(&n, t.buffer, t.length);
    printf(", %lx %lu\n", r, n);
}

static void utf8(void)
{
    FN(LONG, RtlUTF8ToUnicodeN, WCHAR *, ULONG, ULONG *, const char *, ULONG);
    FN(LONG, RtlUnicodeToUTF8N, char *, ULONG, ULONG *, const WCHAR *, ULONG);
    static const char *const texts[] = {"a\xc3\xa9\xe2\x82\xac\xf0\x9f\x98\x80z", "a\xffz", "\xc3", "\xe2\x82", "\xed\xa0\x80", "\xc0\x80", ""};
    static const WCHAR text[] = {'a', 0xe9, 0x20ac, 0xd83d, 0xde00, 0xd83d, 'z'};
    WCHAR out[20];
    char bytes[20];
    ULONG n, k;
    LONG r;
    int i;
    for (i = 0; i < 7; i++) {
        ULONG length = (ULONG)strlen(texts[i]);
        r = RtlUTF8ToUnicodeN(out, sizeof out, &n, texts[i], length);
        printf("text %d: %lx, %lu:", i, r, n);
        for (k = 0; k < n / 2; k++)
            printf(" %x", out[k]);
        r = RtlUTF8ToUnicodeN(NULL, 0, &n, texts[i], length);
        printf("; needs %lu (%lx)", n, r);
        for (k = 5; k < 11; k += 2) {
            r = RtlUTF8ToUnicodeN(out, k, &n, texts[i], length);
            printf("; in %lu: %lx, %lu", k, r, n);
        }
        printf("\n");
    }
    for (k = 0; k < 16; k++) {
        r = RtlUnicodeToUTF8N(bytes, k, &n, text, sizeof text);
        printf("in %lu: %lx, %lu\n", k, r, n);
    }
    for (i = 0; i < 14; i++)
        printf("%x ", bytes[i] & 0xFF);
    r = RtlUnicodeToUTF8N(NULL, 0, &n, text, sizeof text);
    printf("\nneeds %lu (%lx)\n", n, r);
    printf("no text %lx", RtlUTF8ToUnicodeN(out, 20, &n, NULL, 4));
    printf(" and %lx, odd %lx", RtlUnicodeToUTF8N(bytes, 20, &n, NULL, 4), RtlUnicodeToUTF8N(bytes, 20, &n, text, 3));
    printf(", nowhere %lx", RtlUTF8ToUnicodeN(NULL, 0, NULL, "a", 1));
    printf(" and %lx", RtlUnicodeToUTF8N(NULL, 0, NULL, text, 2));
    printf(", not counted %lx\n", RtlUTF8ToUnicodeN(out, 20, NULL, "a", 1));
}

int main(void)
{
    making();
    joining();
    comparing();
    ansi();
    utf8();
    return 0;
}
