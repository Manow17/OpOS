/* Drives httpget (net/tests/apps/httpget.c), the HTTP/1.1 downloader on
   getaddrinfo and WSAPoll, against the harness's web site on the host
   (xtask/src/netsvc.rs HttpSite). netsvc.txt names it: `localhost` on
   Windows; in OpOS `http.peer.test`, which only the harness's frame-level
   peer knows (its DNS server answers 10.0.2.2, the host through QEMU's
   user-mode network), so the name is looked up over one network card
   and the site reached over the other. Bodies framed by Content-Length,
   chunked with an extension and a trailer, and ended by the server's
   close; redirects absolute and relative, and a loop; a 404; persistent
   connections (the count of connections is printed); a refused
   connection; a bad URL; a body saved with -o and read back here.

   In OpOS the name is known only once the peer's DHCP lease came in on
   the second card, which may be after this program starts: it waits for
   the name first (printing nothing about it). */
// app: httpget
// libs: ws2_32
#include "helpers/netdrive.h"

static unsigned long crc32_file(const char *name, long *size)
{
    FILE *f = fopen(name, "rb");
    unsigned long crc = 0xFFFFFFFFul;
    int c;
    *size = 0;
    if (!f)
        return 0;
    while ((c = getc(f)) != EOF) {
        crc ^= (unsigned)c;
        for (int k = 0; k < 8; k++)
            crc = (crc >> 1) ^ (0xEDB88320ul & (0ul - (crc & 1)));
        ++*size;
    }
    fclose(f);
    return ~crc & 0xFFFFFFFFul;
}

/* Waits up to 30 s for `name` to resolve. */
static void wait_for_name(const char *name)
{
    WSADATA wsa;
    struct addrinfo *res;
    WSAStartup(MAKEWORD(2, 2), &wsa);
    for (int i = 0; i < 300; i++) {
        if (getaddrinfo(name, "80", NULL, &res) == 0) {
            freeaddrinfo(res);
            break;
        }
        Sleep(100);
    }
    WSACleanup();
}

int main(void)
{
    char addr[64], name[256], args[4096], base[300];
    unsigned tport, uport, hport;
    Prog p;
    setvbuf(stdout, NULL, _IONBF, 0);
    nd_services(addr, &tport, &uport, &hport, name);
    snprintf(base, sizeof base, "http://%s:%u", name, hport);
    wait_for_name(name);

    const char *paths[] = {"/hello.txt", "/big.bin", "/chunked.txt", "/moved", "/found", "/missing", "/close.txt", "/hello.txt", "/loop"};
    int n = 0;
    for (size_t i = 0; i < sizeof paths / sizeof *paths; i++)
        n += snprintf(args + n, sizeof args - n, "%s%s%s", i ? " " : "", base, paths[i]);
    nd_start(&p, "httpget", "httpget", args, 0);
    nd_finish(&p);

    /* A port where nothing listens, on this machine's loopback. (Through
       QEMU's user-mode network a closed port of the Windows host is not
       refused: the connection times out, there being no RST to pass on.) */
    (void)uport;
    snprintf(args, sizeof args, "-t 30 http://127.0.0.1:1/");
    nd_start(&p, "refused", "httpget", args, 0);
    nd_finish(&p);

    snprintf(args, sizeof args, "ftp://files.example.test/");
    nd_start(&p, "bad url", "httpget", args, 0);
    nd_finish(&p);

    DeleteFileA("saved.bin");
    snprintf(args, sizeof args, "-o saved.bin %s/found", base);
    nd_start(&p, "saved", "httpget", args, 0);
    nd_finish(&p);
    long size;
    unsigned long crc = crc32_file("saved.bin", &size);
    printf("saved.bin: %ld bytes, CRC-32 %08lx\n", size, crc);
    DeleteFileA("saved.bin");
    return 0;
}
