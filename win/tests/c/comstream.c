// CreateStreamOnHGlobal: every method of its IStream, the block of memory
// under it, clones, copies between streams, bad arguments, two threads.
// libs: ole32
//
// Not tested, for Windows crashes there: a null buffer to Write, a null
// destination for CopyTo, a block made smaller behind the stream's back. Nor
// a copy to a clone that makes the block longer: Windows then sometimes copies
// from where the block was before.
#define COBJMACROS
#include <windows.h>
#include <objbase.h>
#include <stdio.h>
#include <string.h>

static const GUID ids[] = {
    {0x00000000, 0, 0, {0xC0, 0, 0, 0, 0, 0, 0, 0x46}},                               // IUnknown
    {0x0C733A30, 0x2A1C, 0x11CE, {0xAD, 0xE5, 0x00, 0xAA, 0x00, 0x44, 0x77, 0x3D}}, // ISequentialStream
    {0x0000000C, 0, 0, {0xC0, 0, 0, 0, 0, 0, 0, 0x46}},                               // IStream
    {0x00000003, 0, 0, {0xC0, 0, 0, 0, 0, 0, 0, 0x46}},                               // IMarshal
    {0x94EA2B94, 0xE9CC, 0x49E0, {0xC0, 0xFF, 0xEE, 0x64, 0xCA, 0x8F, 0x5B, 0x90}}, // IAgileObject
    {0x0000010C, 0, 0, {0xC0, 0, 0, 0, 0, 0, 0, 0x46}},                               // IPersist
    {0x0000000A, 0, 0, {0xC0, 0, 0, 0, 0, 0, 0, 0x46}},                               // ILockBytes
};

static long failed, moved;

static HRESULT seek(IStream *s, LONGLONG to, DWORD origin)
{
    LARGE_INTEGER o;
    ULARGE_INTEGER p;
    HRESULT h;
    o.QuadPart = to;
    p.QuadPart = 0x7777;
    h = IStream_Seek(s, o, origin, &p);
    printf("seek %08lX:%08lX from %lu: %08lX, now %08lX:%08lX\n", (unsigned long)o.HighPart, (unsigned long)o.LowPart, (unsigned long)origin, (unsigned long)h,
           (unsigned long)p.HighPart, (unsigned long)p.LowPart);
    return h;
}

static void go(IStream *s, LONGLONG to)
{
    LARGE_INTEGER o;
    o.QuadPart = to;
    IStream_Seek(s, o, STREAM_SEEK_SET, NULL);
}

static unsigned long where(IStream *s)
{
    LARGE_INTEGER o;
    ULARGE_INTEGER p;
    o.QuadPart = 0;
    IStream_Seek(s, o, STREAM_SEEK_CUR, &p);
    return p.LowPart;
}

static HRESULT size(IStream *s, ULONGLONG n)
{
    ULARGE_INTEGER u;
    u.QuadPart = n;
    return IStream_SetSize(s, u);
}

// The sizes, the position and the handle's flags.
static void state(const char *what, IStream *s)
{
    STATSTG g;
    HGLOBAL m = NULL;
    HRESULT a = IStream_Stat(s, &g, STATFLAG_NONAME), b = GetHGlobalFromStream(s, &m);
    unsigned long at = where(s), block = (unsigned long)GlobalSize(m), flags = GlobalFlags(m);
    printf("%s: %08lX %08lX size %lu at %lu, block %lu flags %04lX\n", what, (unsigned long)a, (unsigned long)b, g.cbSize.LowPart, at, block, flags);
}

static void dump(const char *what, IStream *s)
{
    char b[120];
    ULONG n = 0, i;
    unsigned long at = where(s);
    go(s, 0);
    IStream_Read(s, b, sizeof b - 1, &n);
    b[n] = 0;
    for (i = 0; i < n; i++)
        if (b[i] < ' ')
            b[i] = '.';
    go(s, at);
    printf("  %s \"%s\" at %lu\n", what, b, at);
}

static void letters(IStream *s)
{
    size(s, 0);
    go(s, 0);
    IStream_Write(s, "abcdefghijklmnopqrstuvwxyz", 26, NULL);
}

static void rd(IStream *s, ULONG n)
{
    char b[64];
    ULONG got = 99, i;
    HRESULT h;
    memset(b, '-', sizeof b);
    h = IStream_Read(s, b, n, &got);
    printf("read %lu: %08lX %lu \"", (unsigned long)n, (unsigned long)h, (unsigned long)got);
    for (i = 0; i < 12; i++)
        printf("%c", b[i] ? b[i] : '.');
    printf("\"\n");
}

static void wr(IStream *s, const char *t, ULONG n)
{
    ULONG put = 99;
    HRESULT h = IStream_Write(s, t, n, &put);
    printf("write %lu: %08lX %lu\n", (unsigned long)n, (unsigned long)h, (unsigned long)put);
}

static void copy(IStream *from, IStream *to, ULONGLONG n)
{
    ULARGE_INTEGER most, r, w;
    HRESULT h;
    most.QuadPart = n;
    r.QuadPart = w.QuadPart = 99;
    h = IStream_CopyTo(from, to, most, &r, &w);
    printf("copy %08lX:%08lX: %08lX read %lu written %lu\n", (unsigned long)most.HighPart, (unsigned long)most.LowPart, (unsigned long)h, (unsigned long)r.QuadPart,
           (unsigned long)w.QuadPart);
}

// ------------------------------------------------ a stream of the program's

static int mood; // 0: takes all, 1: half, 2: fails, 3: S_FALSE

static HRESULT STDMETHODCALLTYPE my_query(IStream *s, REFIID iid, void **out)
{
    printf("  [query]\n");
    *out = NULL;
    return E_NOINTERFACE;
}
static ULONG STDMETHODCALLTYPE my_ref(IStream *s)
{
    printf("  [count]\n");
    return 1;
}
static HRESULT STDMETHODCALLTYPE my_read(IStream *s, void *p, ULONG n, ULONG *got)
{
    printf("  [read]\n");
    return E_NOTIMPL;
}
static HRESULT STDMETHODCALLTYPE my_write(IStream *s, const void *p, ULONG n, ULONG *put)
{
    static const HRESULT answer[] = {S_OK, S_OK, STG_E_MEDIUMFULL, S_FALSE};
    printf("  [write %lu, a counter %d of %lu, first '%c']\n", (unsigned long)n, put != NULL, put ? (unsigned long)*put : 0, n < 100 ? *(const char *)p : '-');
    if (put && mood != 3)
        *put = mood == 1 ? n / 2 : mood == 2 ? 3 : n;
    return answer[mood];
}
static HRESULT STDMETHODCALLTYPE my_seek(IStream *s, LARGE_INTEGER o, DWORD w, ULARGE_INTEGER *p)
{
    printf("  [seek]\n");
    return E_NOTIMPL;
}
static HRESULT STDMETHODCALLTYPE my_size(IStream *s, ULARGE_INTEGER n)
{
    printf("  [size]\n");
    return E_NOTIMPL;
}
static HRESULT STDMETHODCALLTYPE my_stat(IStream *s, STATSTG *g, DWORD f)
{
    printf("  [stat]\n");
    return E_NOTIMPL;
}
static IStreamVtbl my_table; // the other methods stay null: nobody calls them
static IStream mine = {&my_table};

// --------------------------------------------------------------- sections

static void making(void)
{
    IStream *s = NULL;
    void *q;
    HGLOBAL m;
    STATSTG g;
    HRESULT h;
    unsigned i, other;
    ULONG n;
    printf("-- making\n");
    h = CreateStreamOnHGlobal(NULL, TRUE, NULL);
    printf("no place for it: %08lX\n", (unsigned long)h);
    h = CreateStreamOnHGlobal(NULL, TRUE, &s);
    printf("made: %08lX\n", (unsigned long)h);
    state("new", s);
    for (i = 0; i < sizeof ids / sizeof *ids; i++) {
        q = &m;
        h = IStream_QueryInterface(s, &ids[i], &q);
        printf("query %u: %08lX same %d null %d", i, (unsigned long)h, q == (void *)s, q == NULL);
        n = q ? IStream_Release(s) : 0;
        printf(" left %lu\n", (unsigned long)n);
    }
    h = IStream_QueryInterface(s, &ids[0], NULL);
    printf("query to nowhere: %08lX\n", (unsigned long)h);
    h = GetHGlobalFromStream(s, NULL);
    printf("handle to nowhere: %08lX\n", (unsigned long)h);
    h = GetHGlobalFromStream(NULL, &m);
    printf("handle of nothing: %08lX\n", (unsigned long)h);
    m = (HGLOBAL)5;
    h = GetHGlobalFromStream(&mine, &m);
    printf("handle of another stream: %08lX %d\n", (unsigned long)h, m == (HGLOBAL)5);
    IStream_Write(s, "abc", 3, NULL);
    for (i = 0; i < 4; i++) {
        unsigned char *b = (unsigned char *)&g;
        memset(&g, 0xCC, sizeof g);
        h = IStream_Stat(s, &g, i);
        for (n = 0, other = 0; n < sizeof g; n++)
            if (n < 12 || n >= 24)
                other += b[n] != 0;
        printf("stat %u: %08lX type %lu size %lu bytes not 0: %u\n", i, (unsigned long)h, (unsigned long)g.type, g.cbSize.LowPart, other);
    }
    h = IStream_Stat(s, NULL, 0);
    printf("stat to nowhere: %08lX\n", (unsigned long)h);
    h = IStream_Clone(s, NULL);
    printf("clone to nowhere: %08lX\n", (unsigned long)h);
    for (i = 0; i < 9; i += 4) {
        h = IStream_Commit(s, i);
        printf("commit %u: %08lX\n", i, (unsigned long)h);
    }
    h = IStream_Revert(s);
    printf("revert: %08lX\n", (unsigned long)h);
    {
        ULARGE_INTEGER a, b;
        a.QuadPart = 0;
        b.QuadPart = 1;
        h = IStream_LockRegion(s, a, b, LOCK_WRITE);
        printf("lock: %08lX\n", (unsigned long)h);
        h = IStream_UnlockRegion(s, a, b, LOCK_WRITE);
        printf("unlock: %08lX\n", (unsigned long)h);
    }
    n = IStream_AddRef(s);
    printf("add %lu\n", (unsigned long)n);
    n = IStream_Release(s);
    printf("release %lu\n", (unsigned long)n);
    n = IStream_Release(s);
    printf("release %lu\n", (unsigned long)n);
}

static void given(void)
{
    static const UINT flags[] = {GMEM_FIXED, GMEM_MOVEABLE, GMEM_MOVEABLE | GMEM_SHARE};
    IStream *s, *c;
    HGLOBAL m, now;
    unsigned i;
    printf("-- blocks of the program's\n");
    for (i = 0; i < 3; i++) {
        m = GlobalAlloc(flags[i], 10);
        memcpy(GlobalLock(m), "0123456789", 10);
        GlobalUnlock(m);
        CreateStreamOnHGlobal(m, FALSE, &s);
        state("given", s);
        dump("holds", s);
        wr(s, "ABCDE", 5);
        state("within", s);
        wr(s, "FGHIJKL", 7);
        state("grown", s);
        dump("holds", s);
        GetHGlobalFromStream(s, &now);
        IStream_Release(s);
        printf("kept: %lu\n", (unsigned long)GlobalSize(now));
        CreateStreamOnHGlobal(now, TRUE, &s);
        dump("again", s);
        IStream_Clone(s, &c);
        IStream_Release(s);
        dump("clone", c);
        IStream_Release(c);
        if (i)
            printf("gone: %04X\n", GlobalFlags(now));
    }
    m = GlobalAlloc(GMEM_MOVEABLE, 0);
    CreateStreamOnHGlobal(m, TRUE, &s);
    state("discarded", s);
    wr(s, "abc", 3);
    state("filled", s);
    GlobalLock(m);
    printf("grow a locked block: %08lX\n", (unsigned long)size(s, 200000));
    state("locked", s);
    GlobalUnlock(m);
    // The program changes the block itself: the stream's size is its own.
    size(s, 10);
    go(s, 8);
    GlobalReAlloc(m, 20, GMEM_MOVEABLE);
    state("made larger", s);
    rd(s, 9);
    size(s, 10);
    state("same size", s);
    size(s, 9);
    state("one less", s);
    GlobalReAlloc(m, 0, GMEM_MOVEABLE);
    state("thrown away", s);
    go(s, 0);
    rd(s, 4);
    wr(s, "abcd", 4);
    copy(s, &mine, 4);
    size(s, 12);
    state("back", s);
    IStream_Release(s);
    // No handle at all.
    CreateStreamOnHGlobal((HGLOBAL)0x18, FALSE, &s);
    state("no handle", s);
    rd(s, 4);
    wr(s, "abcd", 4);
    printf("size 9: %08lX\n", (unsigned long)size(s, 9));
    printf("size 0: %08lX\n", (unsigned long)size(s, 0));
    state("no handle", s);
    IStream_Release(s);
}

static void moving(void)
{
    IStream *s;
    HRESULT h;
    LARGE_INTEGER o;
    char b[8];
    ULONG n;
    int i;
    printf("-- reading, writing, seeking\n");
    CreateStreamOnHGlobal(NULL, TRUE, &s);
    rd(s, 4);
    for (i = 0; i < 40; i++) {
        IStream_Write(s, "0123456789", 10, NULL);
        if (i < 3 || i % 13 == 0)
            state("grows", s);
    }
    seek(s, 0, 0);
    seek(s, -1, 0);
    seek(s, 5, 1);
    seek(s, -6, 1);
    seek(s, -5, 1);
    seek(s, 0, 2);
    seek(s, -400, 2);
    seek(s, -401, 2);
    seek(s, 10, 2);
    rd(s, 5);
    seek(s, 0x7FFFFFFF, 0);
    seek(s, 0x80000000LL, 0);
    seek(s, 0xFFFFFFFFLL, 0);
    seek(s, 0x100000003LL, 0);
    seek(s, 0x7FFFFFFFFFFFFFFFLL, 0);
    seek(s, -0x7FFFFFFFFFFFFFFFLL - 1, 0);
    seek(s, 0, 3);
    seek(s, 0, 99);
    seek(s, 0x7FFFFFFF, 0);
    seek(s, 0x7FFFFFFF, 1);
    seek(s, 1, 1);
    seek(s, 1, 1);
    rd(s, 4);
    wr(s, "abcd", 4);
    seek(s, -0x7FFFFFFF, 1);
    seek(s, 0x7FFFFFFF, 2);
    o.QuadPart = 3;
    h = IStream_Seek(s, o, 0, NULL);
    printf("seek, no answer: %08lX at %lu\n", (unsigned long)h, where(s));
    rd(s, 5);
    h = IStream_Read(s, b, 5, NULL);
    printf("read, no counter: %08lX at %lu\n", (unsigned long)h, where(s));
    n = 99;
    h = IStream_Read(s, NULL, 5, &n);
    printf("read to nowhere: %08lX %lu\n", (unsigned long)h, (unsigned long)n);
    n = 99;
    h = IStream_Read(s, NULL, 0, &n);
    printf("read nothing to nowhere: %08lX %lu\n", (unsigned long)h, (unsigned long)n);
    rd(s, 0);
    wr(s, NULL, 0);
    wr(s, "ab", 0);
    h = IStream_Write(s, "ab", 2, NULL);
    printf("write, no counter: %08lX at %lu\n", (unsigned long)h, where(s));
    seek(s, -3, 2);
    rd(s, 10);
    rd(s, 10);
    seek(s, 1000, 0);
    wr(s, "z", 0);
    state("nothing past the end", s);
    wr(s, "zz", 2);
    state("past the end", s);
    go(s, 995);
    rd(s, 0xFFFFFFFF);
    go(s, 398);
    rd(s, 6);
    printf("-- sizes\n");
    printf("size 20: %08lX\n", (unsigned long)size(s, 20));
    state("20", s);
    rd(s, 4);
    printf("size 0: %08lX\n", (unsigned long)size(s, 0));
    state("0", s);
    size(s, 5);
    dump("after 0", s);
    size(s, 0);
    printf("size 5000: %08lX\n", (unsigned long)size(s, 5000));
    state("5000", s);
    go(s, 15);
    rd(s, 10);
    printf("size 4 GB: %08lX\n", (unsigned long)size(s, 0x100000000ULL));
    state("4 GB", s);
    printf("size 4 GB + 5: %08lX\n", (unsigned long)size(s, 0x100000005ULL));
    state("4 GB + 5", s);
    // Old bytes do not come back.
    letters(s);
    size(s, 3);
    size(s, 9);
    dump("shorter, longer", s);
    letters(s);
    size(s, 3);
    go(s, 8);
    IStream_Write(s, "!", 1, NULL);
    dump("shorter, a gap", s);
    IStream_Release(s);
}

static void copying(void)
{
    IStream *s, *d, *c;
    HGLOBAL a, b;
    HRESULT h;
    ULARGE_INTEGER n;
    printf("-- copies\n");
    CreateStreamOnHGlobal(NULL, TRUE, &s);
    CreateStreamOnHGlobal(NULL, TRUE, &d);
    letters(s);
    go(s, 3);
    copy(s, d, 5);
    dump("from", s);
    dump("to", d);
    copy(s, d, 100);
    dump("from", s);
    dump("to", d);
    copy(s, d, 100);
    copy(s, d, 0);
    copy(s, NULL, 0);
    copy(s, NULL, 7);
    go(s, 100);
    copy(s, d, 5);
    copy(s, d, 0);
    go(s, 20);
    copy(s, d, 0xFFFFFFFFFFFFFFFFULL);
    go(s, 23);
    copy(s, d, 0x100000002ULL);
    dump("to", d);
    go(s, 0);
    n.QuadPart = 3;
    h = IStream_CopyTo(s, d, n, NULL, NULL);
    printf("copy, no counters: %08lX\n", (unsigned long)h);
    dump("from", s);
    dump("to", d);
    go(d, 1);
    copy(s, d, 2);
    dump("into the middle", d);
    printf("to itself\n");
    letters(s);
    go(s, 2);
    copy(s, s, 10);
    dump("itself", s);
    go(s, 20);
    copy(s, s, 10);
    dump("itself", s);
    printf("to its clone\n");
    c = NULL;
    h = IStream_Clone(s, &c);
    GetHGlobalFromStream(s, &a);
    GetHGlobalFromStream(c, &b);
    printf("clone: %08lX, the same block %d, at %lu\n", (unsigned long)h, a == b, where(c));
    letters(s);
    go(s, 0);
    go(c, 4);
    copy(s, c, 10);
    dump("forward", s);
    dump("clone", c);
    letters(s);
    go(s, 4);
    go(c, 0);
    copy(s, c, 10);
    dump("back", s);
    dump("clone", c);
    size(c, 4);
    state("cut by the clone", s);
    IStream_Release(s);
    state("the clone alone", c);
    wr(c, "end", 3);
    state("the clone alone", c);
    IStream_Release(c);
    printf("block after both: %04X\n", GlobalFlags(a));
    printf("to another kind of stream\n");
    CreateStreamOnHGlobal(NULL, TRUE, &s);
    letters(s);
    for (mood = 0; mood < 4; mood++) {
        go(s, 2);
        copy(s, &mine, 10);
        printf("at %lu\n", where(s));
    }
    mood = 0;
    size(s, 300000);
    go(s, 0);
    copy(s, &mine, 300000);
    copy(s, &mine, 10);
    go(s, 0);
    copy(s, &mine, 0);
    n.QuadPart = 20;
    h = IStream_CopyTo(s, &mine, n, NULL, NULL);
    printf("no counters: %08lX\n", (unsigned long)h);
    IStream_Release(s);
    IStream_Release(d);
}

// ---------------------------------------------------------------- threads

// Writes 4-byte records at the shared position, or grows and shrinks.
static DWORD WINAPI writer(void *p)
{
    IStream *s = p, *c;
    int i;
    for (i = 0; i < 5000; i++) {
        ULONG n = 0;
        if (IStream_Write(s, "\1\2\3\4", 4, &n) != S_OK || n != 4)
            InterlockedIncrement(&failed);
        IStream_Clone(s, &c);
        go(c, 0);
        if (IStream_Read(c, &n, 4, NULL) != S_OK || n != 0x04030201)
            InterlockedIncrement(&failed);
        if (IStream_Release(c) == 0)
            InterlockedIncrement(&moved);
    }
    return 0;
}

static void threads(void)
{
    IStream *s;
    HANDLE t[3];
    int i, bad = 0;
    ULONG n;
    DWORD word;
    printf("-- threads\n");
    CreateStreamOnHGlobal(NULL, TRUE, &s);
    IStream_Write(s, "\1\2\3\4", 4, NULL);
    for (i = 0; i < 3; i++)
        t[i] = CreateThread(NULL, 0, writer, s, 0, NULL);
    WaitForMultipleObjects(3, t, TRUE, INFINITE);
    for (i = 0; i < 3; i++)
        CloseHandle(t[i]);
    go(s, 0);
    while (IStream_Read(s, &word, 4, &n) == S_OK && n == 4)
        bad += word != 0x04030201;
    state("three writers", s);
    printf("failed %ld, clones %ld, bad records %d\n", failed, moved, bad);
    IStream_Release(s);
}

int main(void)
{
    my_table.QueryInterface = my_query;
    my_table.AddRef = my_ref;
    my_table.Release = my_ref;
    my_table.Read = my_read;
    my_table.Write = my_write;
    my_table.Seek = my_seek;
    my_table.SetSize = my_size;
    my_table.Stat = my_stat;
    making();
    given();
    moving();
    copying();
    threads();
    return 0;
}
