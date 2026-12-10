/* GlobalAlloc and LocalAlloc: fixed and moveable memory (the handle
   table: a moveable handle is not the memory, its lock count shows in
   GlobalFlags), GlobalLock and GlobalUnlock (their answers and last
   errors), GlobalSize, GlobalHandle, GlobalReAlloc (growing, shrinking,
   GMEM_MODIFY, discarding and bringing back, while locked), GlobalFree
   of locked, freed and null handles, the flags that are refused, and
   LocalAlloc's handles, which are the same kind. Where the heap would
   decide (whether a block grows in place), nothing is printed. */
#include <windows.h>
#include <stdio.h>

static DWORD err;
#define E(expr) (SetLastError(0), (expr), err = GetLastError())

static void show(const char *what, HGLOBAL h)
{
    SetLastError(0);
    SIZE_T s = GlobalSize(h);
    DWORD e1 = GetLastError();
    SetLastError(0);
    UINT f = GlobalFlags(h);
    DWORD e2 = GetLastError();
    printf("%s: h&15 %llu size %llu (error %lu) flags %#x (error %lu)\n", what, (unsigned long long)((UINT_PTR)h & 15), (unsigned long long)s, e1, f, e2);
}

static int bytes_are(const char *p, int n, char c)
{
    for (int i = 0; i < n; i++)
        if (p[i] != c)
            return 0;
    return 1;
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    void *p;
    HGLOBAL h, r;
    BOOL b;

    printf("-- fixed\n");
    HGLOBAL f = GlobalAlloc(GMEM_FIXED, 10);
    show("fixed 10", f);
    E(p = GlobalLock(f));
    printf("lock: the block itself %d (error %lu)\n", p == f, err);
    show("fixed locked", f);
    E(b = GlobalUnlock(f));
    printf("unlock: %d (error %lu)\n", b, err);
    E(b = GlobalUnlock(f));
    printf("unlock again: %d (error %lu)\n", b, err);
    E(h = GlobalHandle(f));
    printf("handle: itself %d (error %lu)\n", h == f, err);
    E(r = GlobalFree(f));
    printf("free: null %d (error %lu)\n", r == NULL, err);

    printf("-- moveable\n");
    HGLOBAL m = GlobalAlloc(GMEM_MOVEABLE, 10);
    show("moveable 10", m);
    E(p = GlobalLock(m));
    printf("lock: p&15 %llu not the handle %d (error %lu)\n", (unsigned long long)((UINT_PTR)p & 15), p != (void *)m, err);
    memset(p, 'a', 10);
    show("locked once", m);
    void *p2 = GlobalLock(m);
    printf("lock again: same %d\n", p2 == p);
    show("locked twice", m);
    E(h = GlobalHandle(p));
    printf("handle of the memory: the handle %d (error %lu)\n", h == m, err);
    for (int i = 1; i <= 3; i++) {
        E(b = GlobalUnlock(m));
        printf("unlock %d: %d (error %lu)\n", i, b, err);
    }
    show("unlocked", m);

    printf("-- reallocating\n");
    E(r = GlobalReAlloc(m, 100000, 0));
    printf("grow unlocked: same %d (error %lu)\n", r == m, err);
    p = GlobalLock(m);
    printf("kept %d\n", bytes_are(p, 10, 'a'));
    show("grown", m);
    E(r = GlobalReAlloc(m, 50, 0));
    printf("shrink locked: same %d (error %lu)\n", r == m, err);
    show("shrunk", m);
    E(r = GlobalReAlloc(m, 1000000, GMEM_MOVEABLE));
    printf("grow locked, GMEM_MOVEABLE: same %d (error %lu)\n", r == m, err);
    p = GlobalLock(m);
    printf("kept %d\n", bytes_are(p, 10, 'a'));
    show("big", m);
    GlobalUnlock(m);
    GlobalUnlock(m);
    E(r = GlobalReAlloc(m, 0, GMEM_MOVEABLE));
    printf("discard: same %d (error %lu)\n", r == m, err);
    show("discarded", m);
    E(p = GlobalLock(m));
    printf("lock discarded: null %d (error %lu)\n", p == NULL, err);
    E(r = GlobalReAlloc(m, 20, GMEM_ZEROINIT));
    printf("bring back: same %d (error %lu)\n", r == m, err);
    show("back", m);
    p = GlobalLock(m);
    printf("zeroed %d\n", p && bytes_are(p, 20, 0));
    GlobalUnlock(m);
    HGLOBAL m7 = GlobalAlloc(GMEM_MOVEABLE, 7);
    show("moveable 7", m7);
    GlobalReAlloc(m7, 3, 0);
    show("to 3", m7);
    E(r = GlobalReAlloc(m7, 0, 0));
    printf("to 0 without GMEM_MOVEABLE: null %d (error %lu)\n", r == NULL, err);
    show("still", m7);
    GlobalLock(m7);
    E(r = GlobalReAlloc(m7, 0, GMEM_MOVEABLE));
    printf("discard locked: null %d (error %lu)\n", r == NULL, err);
    E(r = GlobalDiscard(m7));
    printf("GlobalDiscard locked: null %d (error %lu)\n", r == NULL, err);
    GlobalUnlock(m7);
    r = GlobalDiscard(m7);
    printf("GlobalDiscard: same %d\n", r == m7);
    show("discarded", m7);
    GlobalFree(m7);

    printf("-- GMEM_MODIFY\n");
    f = GlobalAlloc(GMEM_FIXED, 16);
    E(r = GlobalReAlloc(f, 0, GMEM_MODIFY | GMEM_MOVEABLE));
    printf("fixed made moveable: null %d same %d (error %lu)\n", r == NULL, r == f, err);
    /* (Its GlobalFlags show GMEM_DDESHARE in some builds on Windows and
       not in others: only the rest is printed.) */
    if (r)
        printf("made moveable: h&15 %llu size %llu flags without GMEM_DDESHARE %#x\n", (unsigned long long)((UINT_PTR)r & 15),
               (unsigned long long)GlobalSize(r), GlobalFlags(r) & ~GMEM_DDESHARE);
    GlobalFree(r ? r : f);
    h = GlobalAlloc(GMEM_MOVEABLE, 16);
    E(r = GlobalReAlloc(h, 0, GMEM_MODIFY | GMEM_DISCARDABLE));
    printf("made discardable: same %d (error %lu)\n", r == h, err);
    show("discardable", h);
    GlobalFree(h);
    f = GlobalAlloc(GMEM_FIXED, 16);
    E(r = GlobalReAlloc(f, 100000, GMEM_MOVEABLE));
    printf("fixed grown with GMEM_MOVEABLE: null %d h&15 %llu (error %lu)\n", r == NULL, (unsigned long long)((UINT_PTR)r & 15), err);
    if (r)
        f = r;
    E(r = GlobalReAlloc(f, 0, 0));
    printf("fixed to 0: same %d (error %lu)\n", r == f, err);
    show("fixed 0", f);
    GlobalFree(f);

    printf("-- freeing\n");
    m = GlobalAlloc(GMEM_MOVEABLE, 8);
    GlobalLock(m);
    E(r = GlobalFree(m));
    printf("free locked: null %d (error %lu)\n", r == NULL, err);
    show("freed", m);
    E(p = GlobalLock(m));
    printf("lock freed: null %d (error %lu)\n", p == NULL, err);
    E(b = GlobalUnlock(m));
    printf("unlock freed: %d (error %lu)\n", b, err);
    E(r = GlobalFree(m));
    printf("free freed: same %d (error %lu)\n", r == m, err);

    printf("-- sizes and flags\n");
    h = GlobalAlloc(GMEM_MOVEABLE, 0);
    show("moveable 0", h);
    E(p = GlobalLock(h));
    printf("lock: null %d (error %lu)\n", p == NULL, err);
    GlobalFree(h);
    f = GlobalAlloc(GMEM_FIXED, 0);
    show("fixed 0", f);
    GlobalFree(f);
    f = GlobalAlloc(GMEM_FIXED, 7);
    show("fixed 7", f);
    GlobalFree(f);
    h = GlobalAlloc(GMEM_MOVEABLE | GMEM_DDESHARE, 4);
    show("GMEM_DDESHARE", h);
    GlobalFree(h);
    h = GlobalAlloc(GMEM_MOVEABLE | GMEM_DISCARDABLE, 4);
    show("GMEM_DISCARDABLE", h);
    GlobalFree(h);
    h = GlobalAlloc(GMEM_MOVEABLE | GMEM_NOCOMPACT | GMEM_NODISCARD | GMEM_LOWER | GMEM_NOT_BANKED | GMEM_NOTIFY | GMEM_SHARE, 4);
    show("old flags", h);
    GlobalFree(h);
    E(h = GlobalAlloc(0x8000, 4));
    printf("flag 0x8000: null %d (error %lu)\n", h == NULL, err);
    E(h = GlobalAlloc(GMEM_MOVEABLE | 0x4000, 4));
    printf("flag 0x4000: null %d (error %lu)\n", h == NULL, err);
    GlobalFree(h);
    h = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, 64);
    p = GlobalLock(h);
    printf("GMEM_ZEROINIT zeroed %d\n", bytes_are(p, 64, 0));
    GlobalUnlock(h);
    GlobalFree(h);
    E(h = GlobalAlloc(GMEM_MOVEABLE, (SIZE_T)1 << 50));
    printf("huge: null %d (error %lu)\n", h == NULL, err);
    m = GlobalAlloc(GMEM_MOVEABLE, 16);
    for (int i = 0; i < 300; i++)
        GlobalLock(m);
    show("locked 300 times", m);
    GlobalFree(m);

    printf("-- null\n");
    E(p = GlobalLock(NULL));
    printf("lock: null %d (error %lu)\n", p == NULL, err);
    show("null", NULL);
    E(b = GlobalUnlock(NULL));
    printf("unlock: %d (error %lu)\n", b, err);
    E(r = GlobalFree(NULL));
    printf("free: null %d (error %lu)\n", r == NULL, err);
    E(r = GlobalHandle(NULL));
    printf("handle: null %d (error %lu)\n", r == NULL, err);

    printf("-- local\n");
    HLOCAL l = LocalAlloc(LMEM_MOVEABLE, 10);
    show("LocalAlloc moveable", (HGLOBAL)l);
    E(p = GlobalLock((HGLOBAL)l));
    printf("GlobalLock of it: null %d (error %lu) LocalFlags %#x\n", p == NULL, err, LocalFlags(l));
    E(b = LocalUnlock(l));
    printf("LocalUnlock: %d (error %lu)\n", b, err);
    E(h = LocalHandle(LocalLock(l)));
    printf("LocalHandle: the handle %d (error %lu)\n", h == l, err);
    LocalUnlock(l);
    E(h = LocalReAlloc(l, 200, LMEM_MOVEABLE | LMEM_ZEROINIT));
    printf("LocalReAlloc: same %d (error %lu) size %llu\n", h == l, err, (unsigned long long)LocalSize(l));
    E(h = LocalFree(l));
    printf("LocalFree: null %d (error %lu)\n", h == NULL, err);
    l = LocalAlloc(LMEM_FIXED, 0);
    printf("LocalAlloc fixed 0: size %llu\n", (unsigned long long)LocalSize(l));
    LocalFree(l);
    l = LocalAlloc(LMEM_MOVEABLE, 0);
    printf("LocalAlloc moveable 0: size %llu flags %#x\n", (unsigned long long)LocalSize(l), LocalFlags(l));
    E(p = LocalLock(l));
    printf("LocalLock: null %d (error %lu)\n", p == NULL, err);
    LocalFree(l);
    l = LocalAlloc(LMEM_MOVEABLE | LMEM_DISCARDABLE, 8);
    printf("LMEM_DISCARDABLE: flags %#x\n", LocalFlags(l));
    LocalFree(l);
    E(l = LocalAlloc(0x8000, 8));
    printf("LocalAlloc 0x8000: null %d (error %lu)\n", l == NULL, err);
    l = LocalAlloc(LPTR, 32);
    printf("LPTR: h&15 %llu zeroed %d flags %#x\n", (unsigned long long)((UINT_PTR)l & 15), bytes_are((char *)l, 32, 0), LocalFlags(l));
    LocalFree(l);
    return 0;
}
