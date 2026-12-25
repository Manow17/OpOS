/* Bytes as Base64 and hexadecimal text and back. */
// libs: crypt32
#include <windows.h>
#include <wincrypt.h>
#include <stdio.h>
#include <string.h>

static void text(const char *s)
{
    for (; *s; s++)
        printf(*s == '\r' ? "\\r" : *s == '\n' ? "\\n" : *s == '\t' ? "\\t" : "%c", *s);
}

static void to(DWORD flags, DWORD bytes)
{
    BYTE b[80];
    char a[600];
    WCHAR w[600];
    DWORD i, need = 0, n = 600, m = 600, small_n = 3;
    BOOL ok;
    for (i = 0; i < 80; i++)
        b[i] = (BYTE)(i * 7 + 60);
    memset(a, 0, sizeof a);
    CryptBinaryToStringA(b, bytes, flags, NULL, &need);
    ok = CryptBinaryToStringA(b, bytes, flags, a, &n);
    printf("%lx of %lu: %d, %lu %lu [", flags, bytes, ok, need, n);
    text(a);
    ok = CryptBinaryToStringW(b, bytes, flags, w, &m);
    printf("] wide %d %lu", ok, m);
    SetLastError(0);
    ok = CryptBinaryToStringA(b, bytes, flags, a, &small_n);
    printf(", no room %d %lx %lu\n", ok, GetLastError(), small_n);
}

static void from(const char *s, DWORD flags)
{
    BYTE b[200];
    WCHAR w[300];
    DWORD i, need = 0, n = 200, m = 200, skip = 77, was = 77;
    BOOL ok;
    memset(b, 0, sizeof b);
    printf("[");
    text(s);
    ok = CryptStringToBinaryA(s, 0, flags, NULL, &need, NULL, NULL);
    printf("] %lx: %d %lu", flags, ok, need);
    SetLastError(0);
    ok = CryptStringToBinaryA(s, (DWORD)strlen(s), flags, b, &n, &skip, &was);
    if (!ok) {
        printf(", %d %lx\n", ok, GetLastError());
        return;
    }
    for (i = 0; i <= strlen(s); i++)
        w[i] = (BYTE)s[i];
    printf(", %d %lu, skipped %lu, was %lx:", ok, n, skip, was);
    for (i = 0; i < n && i < 20; i++)
        printf(" %02x", b[i]);
    ok = CryptStringToBinaryW(w, 0, flags, b, &m, NULL, NULL);
    printf(", wide %d %lu\n", ok, m);
}

int main(void)
{
    static const DWORD kinds[] = {0, 1, 2, 3, 4, 5, 9, 10, 11, 12};
    static const DWORD reads[] = {0, 1, 3, 4, 5, 6, 7, 8, 10, 11, 12};
    static const char pem[] = "text before\r\n-----BEGIN CERTIFICATE-----\r\nAQID\r\nBAU=\r\n-----END CERTIFICATE-----\r\nafter";
    BYTE b[4];
    DWORD i, n = 2;
    BOOL ok;
    for (i = 0; i < 10; i++)
        to(kinds[i], kinds[i] == 2 ? 5 : 53);
    to(1, 0);
    to(1, 48);
    to(1, 1);
    to(4, 16);
    to(4, 3);
    to(10, 3);
    to(11, 17);
    to(1 | CRYPT_STRING_NOCRLF, 53);
    to(1 | CRYPT_STRING_NOCR, 53);
    to(0 | CRYPT_STRING_NOCR, 53);
    to(4 | CRYPT_STRING_NOCRLF, 20);
    to(11 | CRYPT_STRING_NOCRLF, 20);
    to(12 | CRYPT_STRING_NOCRLF, 20);
    to(12 | CRYPT_STRING_NOCR, 20);
    to(13, 5);
    to(8, 5);
    to(0 | CRYPT_STRING_NOCRLF, 53);
    to(10 | CRYPT_STRING_NOCRLF, 20);
    to(5 | CRYPT_STRING_NOCRLF, 20);
    to(6, 5);
    to(7, 5);
    to(14, 5);

    from("AQIDBAU=", 1);
    from("AQIDBAU=", 0);
    from("AQIDBAU=", 6);
    from("AQIDBAU", 1);
    from("AQIDBA==", 1);
    from("AQIDBA=", 1);
    from("AQ ID\r\n BA\tU=\r\n", 1);
    from("AQID!BAU=", 1);
    from("AQIDBAU=more", 1);
    from("AQIDB", 1);
    from("AQIDBAV=", 1);
    from("", 1);
    from("=", 1);
    from("AQIDBAU= ", 1);
    from("AQIDBAU=", 1 | CRYPT_STRING_STRICT);
    from("AQIDBA==x", 1 | CRYPT_STRING_STRICT);
    for (i = 0; i < 11; i++)
        from(pem, reads[i]);
    from("-----BEGIN X-----\nAQID\n-----END Y-----\n", 0);
    from("-----BEGIN X-----\nAQID\n", 0);
    from("0102ff", 12);
    from("0102ff", 4);
    from("0102ff", 8);
    from("01 02 fF", 4);
    from("01 2 f", 4);
    from("01 02 0", 4);
    from("0x01 0x02", 4);
    from("0x0102", 4);
    from("01,02:03", 4);
    from("01 02 zz", 4);
    from("0102f", 12);
    from("01 02", 12);
    from("0000\t3c 43 4a 51\r\n", 10);
    from("0000\t3c 43 4a 51   <CJQ\r\n", 11);
    from("3c 43 4a 51   <CJQ\r\n", 5);
    from("3c 43 4a 51   <CJQ\r\n", 8);
    from("", 4);
    from("AQID", 13);
    ok = CryptStringToBinaryA("AQID", 0, 1, b, &n, NULL, NULL);
    printf("no room: %d %lx %lu\n", ok, GetLastError(), n);
    return 0;
}
