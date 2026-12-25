/* Serial ports and tapes, which are not there: what the functions say of
 * other handles, and how BuildCommDCB reads its text. */
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <stdio.h>
#include <string.h>

#define ASK(call) (SetLastError(0), ok = (call) != 0, printf(" %s%lu", ok ? "ok " : "", GetLastError()))

static void port(const char *what, HANDLE h)
{
    DCB dcb;
    COMMTIMEOUTS times;
    COMSTAT stat;
    COMMPROP prop;
    DWORD n = 0;
    BOOL ok;
    memset(&dcb, 0, sizeof dcb);
    memset(&times, 0, sizeof times);
    memset(&prop, 0, sizeof prop);
    dcb.DCBlength = sizeof dcb;
    printf("%s, a port:", what);
    ASK(GetCommState(h, &dcb));
    ASK(SetCommState(h, &dcb));
    ASK(GetCommTimeouts(h, &times));
    ASK(SetCommTimeouts(h, &times));
    ASK(GetCommProperties(h, &prop));
    ASK(ClearCommError(h, &n, &stat));
    ASK(GetCommModemStatus(h, &n));
    ASK(PurgeComm(h, PURGE_TXABORT));
    ASK(SetupComm(h, 10, 10));
    ASK(GetCommMask(h, &n));
    ASK(SetCommMask(h, EV_RXCHAR));
    ASK(WaitCommEvent(h, &n, NULL));
    ASK(SetCommBreak(h));
    ASK(ClearCommBreak(h));
    ASK(TransmitCommChar(h, 'a'));
    ASK(EscapeCommFunction(h, SETDTR));
    printf("\n");
}

static void tape(const char *what, HANDLE h)
{
    DWORD a = sizeof(TAPE_GET_MEDIA_PARAMETERS), b = 0, c = 0;
    TAPE_GET_MEDIA_PARAMETERS media;
    memset(&media, 0, sizeof media);
    printf("%s, a tape:", what);
    printf(" %lu", CreateTapePartition(h, TAPE_FIXED_PARTITIONS, 1, 1));
    printf(" %lu", EraseTape(h, TAPE_ERASE_SHORT, FALSE));
    printf(" %lu", PrepareTape(h, TAPE_LOAD, FALSE));
    printf(" %lu", GetTapeStatus(h));
    printf(" %lu", GetTapeParameters(h, GET_TAPE_MEDIA_INFORMATION, &a, &media));
    printf(" %lu", GetTapePosition(h, TAPE_ABSOLUTE_POSITION, &a, &b, &c));
    printf(" %lu", SetTapePosition(h, TAPE_REWIND, 0, 0, 0, FALSE));
    printf(" %lu\n", WriteTapemark(h, TAPE_SETMARKS, 1, FALSE));
}

static void dcb(const char *text, int fill)
{
    DCB d;
    DWORD e;
    BOOL ok;
    memset(&d, fill, sizeof d);
    SetLastError(0);
    ok = BuildCommDCBA(text, &d);
    e = GetLastError();
    printf("[%s] %d %lu: baud %lx, size %x, parity %x, stop %x", text, ok, e, d.BaudRate, d.ByteSize, d.Parity, d.StopBits);
    printf(", cts %u dsr %u dtr %u rts %u sense %u xon %u %u\n", d.fOutxCtsFlow, d.fOutxDsrFlow, d.fDtrControl, d.fRtsControl, d.fDsrSensitivity, d.fOutX, d.fInX);
}

int main(void)
{
    static const char *const texts[] = {
        "9600,n,8,1", "9600", "9600,", "9600,,8", "9600,n,8,1.5", "9600,n,8,1,p", "9600,n,8,1,x", "9600,n,8,1,z", "9600,o,8,1",
        "9600,q,8,1", "110,n,8", "11", "19", "115200,N,8,1", "9600,n,9,1", "9600,n,8,3", "COM1:9600,n,8,1", "COM1 9600,n,8,1",
        "baud=9600", "BAUD=96 PARITY=e", "parity=x", "data=5", "stop=1.5", "xon=off", "odsr=on", "octs=on", "dtr=hs", "rts=tg",
        "idsr=on", "to=on", "baud=9600,parity=n", "baud=9600 junk", " 9600,n,8,1", "baud=9600 baud=1200", "bogus", "",
    };
    HANDLE file, event = CreateEventA(NULL, FALSE, FALSE, NULL);
    int i;
    file = CreateFileA("k32comm.tmp", GENERIC_READ | GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, FILE_FLAG_DELETE_ON_CLOSE, NULL);
    port("a file", file);
    port("an event", event);
    port("no handle", (HANDLE)(ULONG_PTR)0x12340);
    tape("a file", file);
    tape("no handle", (HANDLE)(ULONG_PTR)0x12340);
    for (i = 0; i < (int)(sizeof texts / sizeof *texts); i++)
        dcb(texts[i], 0);
    dcb("9600,n,8,1", 255);
    dcb("9600,n,8,1,x", 255);
    dcb("dtr=on", 255);
    dcb("dtr=off rts=hs xon=off octs=off odsr=off idsr=off", 255);
    return 0;
}
