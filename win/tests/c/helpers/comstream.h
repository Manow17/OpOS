/* Packets of marshaled interfaces: a stream, and what is in it. */
static __inline ULONG at(IStream *s)
{
    LARGE_INTEGER zero;
    ULARGE_INTEGER p;
    zero.QuadPart = 0;
    IStream_Seek(s, zero, STREAM_SEEK_CUR, &p);
    return p.LowPart;
}

static __inline void rewind_stream(IStream *s)
{
    LARGE_INTEGER zero;
    zero.QuadPart = 0;
    IStream_Seek(s, zero, STREAM_SEEK_SET, NULL);
}

static __inline void empty_stream(IStream *s)
{
    ULARGE_INTEGER zero;
    zero.QuadPart = 0;
    rewind_stream(s);
    IStream_SetSize(s, zero);
}

/* The packet from the start: its bytes but for those from `from` to `to`,
   which say who made it. */
static __inline void show_packet(IStream *s, ULONG from, ULONG to)
{
    BYTE b[256];
    ULONG n = 0, i, end = at(s);
    rewind_stream(s);
    IStream_Read(s, b, sizeof b, &n);
    printf("  %lu bytes, written to %lu:", (unsigned long)n, (unsigned long)end);
    for (i = 0; i < n; i++) {
        if (i >= from && i < to)
            printf("%s..", i % 4 ? "" : " ");
        else
            printf("%s%02X", i % 4 ? "" : " ", b[i]);
    }
    printf("\n");
    rewind_stream(s);
}
