/*
 * wicimg.c - Windows Imaging Component (WIC) probe for the OpOS image tests.
 *
 * Encodes raw pixels into BMP/PNG/JPEG files and decodes image files back to
 * raw 32bpp BGRA, so OpOS's image code can be compared with what Windows
 * does. A test-data tool only; it is not shipped. See README.md here.
 *
 *   wicimg encode <bmp|png|jpeg> <pixfmt> <width> <height> <in.bin> <out.file> [options]
 *   wicimg decode <in.file> <out.bin> [--time N]
 *
 * Exit codes: 0 ok; 1 an HRESULT or file I/O failure; 2 a usage error;
 * 3 (encode) the encoder changed the pixel format given to SetPixelFormat.
 */
#define COBJMACROS
#include <windows.h>
#include <wincodec.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef struct {
    const char *name;
    const GUID *guid;
    UINT bpp;
    int indexed;
} PixFmt;

/* The formats `encode` accepts, by their short names. */
static const PixFmt g_fmts[] = {
    { "bw",     &GUID_WICPixelFormatBlackWhite,   1, 0 },
    { "1idx",   &GUID_WICPixelFormat1bppIndexed,  1, 1 },
    { "2idx",   &GUID_WICPixelFormat2bppIndexed,  2, 1 },
    { "4idx",   &GUID_WICPixelFormat4bppIndexed,  4, 1 },
    { "8idx",   &GUID_WICPixelFormat8bppIndexed,  8, 1 },
    { "2gray",  &GUID_WICPixelFormat2bppGray,     2, 0 },
    { "4gray",  &GUID_WICPixelFormat4bppGray,     4, 0 },
    { "8gray",  &GUID_WICPixelFormat8bppGray,     8, 0 },
    { "16gray", &GUID_WICPixelFormat16bppGray,   16, 0 },
    { "555",    &GUID_WICPixelFormat16bppBGR555, 16, 0 },
    { "565",    &GUID_WICPixelFormat16bppBGR565, 16, 0 },
    { "24bgr",  &GUID_WICPixelFormat24bppBGR,    24, 0 },
    { "32bgr",  &GUID_WICPixelFormat32bppBGR,    32, 0 },
    { "32bgra", &GUID_WICPixelFormat32bppBGRA,   32, 0 },
    { "48rgb",  &GUID_WICPixelFormat48bppRGB,    48, 0 },
    { "64rgba", &GUID_WICPixelFormat64bppRGBA,   64, 0 },
};

typedef struct {
    const char *name;
    const GUID *guid;
} NamedGuid;

/* Other formats a decoder or encoder may report, under WIC's own names. */
static const NamedGuid g_other_fmts[] = {
    { "DontCare",          &GUID_WICPixelFormatDontCare },
    { "8bppAlpha",         &GUID_WICPixelFormat8bppAlpha },
    { "16bppBGRA5551",     &GUID_WICPixelFormat16bppBGRA5551 },
    { "16bppGrayHalf",     &GUID_WICPixelFormat16bppGrayHalf },
    { "16bppGrayFixedPoint", &GUID_WICPixelFormat16bppGrayFixedPoint },
    { "24bppRGB",          &GUID_WICPixelFormat24bppRGB },
    { "32bppPBGRA",        &GUID_WICPixelFormat32bppPBGRA },
    { "32bppRGB",          &GUID_WICPixelFormat32bppRGB },
    { "32bppRGBA",         &GUID_WICPixelFormat32bppRGBA },
    { "32bppPRGBA",        &GUID_WICPixelFormat32bppPRGBA },
    { "32bppGrayFloat",    &GUID_WICPixelFormat32bppGrayFloat },
    { "32bppBGR101010",    &GUID_WICPixelFormat32bppBGR101010 },
    { "32bppRGBA1010102",  &GUID_WICPixelFormat32bppRGBA1010102 },
    { "32bppRGBE",         &GUID_WICPixelFormat32bppRGBE },
    { "32bppCMYK",         &GUID_WICPixelFormat32bppCMYK },
    { "40bppCMYKAlpha",    &GUID_WICPixelFormat40bppCMYKAlpha },
    { "48bppBGR",          &GUID_WICPixelFormat48bppBGR },
    { "48bppRGBHalf",      &GUID_WICPixelFormat48bppRGBHalf },
    { "64bppRGB",          &GUID_WICPixelFormat64bppRGB },
    { "64bppBGRA",         &GUID_WICPixelFormat64bppBGRA },
    { "64bppPRGBA",        &GUID_WICPixelFormat64bppPRGBA },
    { "64bppPBGRA",        &GUID_WICPixelFormat64bppPBGRA },
    { "64bppRGBAHalf",     &GUID_WICPixelFormat64bppRGBAHalf },
    { "64bppRGBHalf",      &GUID_WICPixelFormat64bppRGBHalf },
    { "64bppCMYK",         &GUID_WICPixelFormat64bppCMYK },
    { "32bppGrayFixedPoint", &GUID_WICPixelFormat32bppGrayFixedPoint },
    { "48bppRGBFixedPoint", &GUID_WICPixelFormat48bppRGBFixedPoint },
    { "48bppBGRFixedPoint", &GUID_WICPixelFormat48bppBGRFixedPoint },
    { "64bppRGBFixedPoint", &GUID_WICPixelFormat64bppRGBFixedPoint },
    { "64bppRGBAFixedPoint", &GUID_WICPixelFormat64bppRGBAFixedPoint },
    { "64bppBGRAFixedPoint", &GUID_WICPixelFormat64bppBGRAFixedPoint },
    { "128bppRGBAFixedPoint", &GUID_WICPixelFormat128bppRGBAFixedPoint },
    { "80bppCMYKAlpha",    &GUID_WICPixelFormat80bppCMYKAlpha },
    { "96bppRGBFloat",     &GUID_WICPixelFormat96bppRGBFloat },
    { "128bppRGBAFloat",   &GUID_WICPixelFormat128bppRGBAFloat },
    { "128bppPRGBAFloat",  &GUID_WICPixelFormat128bppPRGBAFloat },
    { "128bppRGBFloat",    &GUID_WICPixelFormat128bppRGBFloat },
    { "8bppY",             &GUID_WICPixelFormat8bppY },
};

static const NamedGuid g_containers[] = {
    { "bmp",  &GUID_ContainerFormatBmp },
    { "png",  &GUID_ContainerFormatPng },
    { "jpeg", &GUID_ContainerFormatJpeg },
    { "gif",  &GUID_ContainerFormatGif },
    { "tiff", &GUID_ContainerFormatTiff },
    { "ico",  &GUID_ContainerFormatIco },
    { "wmp",  &GUID_ContainerFormatWmp },
    { "dds",  &GUID_ContainerFormatDds },
    { "heif", &GUID_ContainerFormatHeif },
    { "webp", &GUID_ContainerFormatWebp },
    { "adng", &GUID_ContainerFormatAdng },
    { "raw",  &GUID_ContainerFormatRaw },
};

#define COUNT(a) (sizeof(a) / sizeof((a)[0]))

static __declspec(noreturn) void usage(void)
{
    printf("usage:\n"
           "  wicimg encode <bmp|png|jpeg> <pixfmt> <width> <height> <in.bin> <out.file> [options]\n"
           "    pixfmt: bw 1idx 2idx 4idx 8idx 2gray 4gray 8gray 16gray 555 565\n"
           "            24bgr 32bgr 32bgra 48rgb 64rgba\n"
           "    options: --palette pal.bin (indexed formats; u32 0xAARRGGBB entries)\n"
           "             --quality Q (jpeg, 0.0-1.0)  --subsampling 420|422|444|440 (jpeg)\n"
           "             --interlace (png)  --filter none|sub|up|avg|paeth|adaptive (png)\n"
           "             --v5 (bmp)\n"
           "  wicimg decode <in.file> <out.bin> [--time N]\n");
    exit(2);
}

static __declspec(noreturn) void usage_error(const char *msg, const char *arg)
{
    printf("error: %s%s%s\n", msg, arg ? ": " : "", arg ? arg : "");
    exit(2);
}

static __declspec(noreturn) void fail_hr(const char *call, HRESULT hr)
{
    printf("%s failed: hr=0x%08lX\n", call, (unsigned long)hr);
    exit(1);
}

#define CHECK(expr)                       \
    do {                                  \
        HRESULT hr_ = (expr);             \
        if (FAILED(hr_))                  \
            fail_hr(#expr, hr_);          \
    } while (0)

static const char *guid_str(const GUID *g)
{
    static char buf[64];
    sprintf_s(buf, sizeof buf,
              "{%08lX-%04X-%04X-%02X%02X-%02X%02X%02X%02X%02X%02X}",
              (unsigned long)g->Data1, (unsigned)g->Data2, (unsigned)g->Data3,
              (unsigned)g->Data4[0], (unsigned)g->Data4[1], (unsigned)g->Data4[2],
              (unsigned)g->Data4[3], (unsigned)g->Data4[4], (unsigned)g->Data4[5],
              (unsigned)g->Data4[6], (unsigned)g->Data4[7]);
    return buf;
}

static const char *fmt_name(const GUID *g)
{
    size_t i;
    for (i = 0; i < COUNT(g_fmts); i++)
        if (IsEqualGUID(g, g_fmts[i].guid))
            return g_fmts[i].name;
    for (i = 0; i < COUNT(g_other_fmts); i++)
        if (IsEqualGUID(g, g_other_fmts[i].guid))
            return g_other_fmts[i].name;
    return guid_str(g);
}

static const char *container_name(const GUID *g)
{
    size_t i;
    for (i = 0; i < COUNT(g_containers); i++)
        if (IsEqualGUID(g, g_containers[i].guid))
            return g_containers[i].name;
    return guid_str(g);
}

static BYTE *read_file(const char *path, DWORD *size_out)
{
    FILE *f = NULL;
    __int64 size;
    BYTE *data;

    if (fopen_s(&f, path, "rb") != 0 || !f) {
        printf("error: cannot open %s\n", path);
        exit(1);
    }
    if (_fseeki64(f, 0, SEEK_END) != 0 || (size = _ftelli64(f)) < 0 ||
        _fseeki64(f, 0, SEEK_SET) != 0) {
        printf("error: cannot get the size of %s\n", path);
        exit(1);
    }
    if (size > 0x7FFFFFFF) {
        printf("error: %s is too large\n", path);
        exit(1);
    }
    data = (BYTE *)malloc(size ? (size_t)size : 1);
    if (!data) {
        printf("error: out of memory\n");
        exit(1);
    }
    if (size && fread(data, 1, (size_t)size, f) != (size_t)size) {
        printf("error: cannot read %s\n", path);
        exit(1);
    }
    fclose(f);
    *size_out = (DWORD)size;
    return data;
}

static void write_file(const char *path, const void *head, size_t head_size,
                       const void *data, size_t size)
{
    FILE *f = NULL;
    int ok;

    if (fopen_s(&f, path, "wb") != 0 || !f) {
        printf("error: cannot create %s\n", path);
        exit(1);
    }
    ok = (!head_size || fwrite(head, 1, head_size, f) == head_size) &&
         (!size || fwrite(data, 1, size, f) == size);
    if (fclose(f) != 0)
        ok = 0;
    if (!ok) {
        printf("error: cannot write %s\n", path);
        exit(1);
    }
}

static UINT parse_u32(const char *s, const char *what)
{
    char *end;
    unsigned long v;

    if (!*s || *s == '-' || *s == '+')
        usage_error(what, s);
    v = strtoul(s, &end, 10);
    if (*end || v == 0 || v > 0xFFFFFFFFul)
        usage_error(what, s);
    return (UINT)v;
}

static IWICImagingFactory *make_factory(void)
{
    IWICImagingFactory *factory = NULL;

    CHECK(CoInitializeEx(NULL, COINIT_MULTITHREADED));
    CHECK(CoCreateInstance(&CLSID_WICImagingFactory, NULL, CLSCTX_INPROC_SERVER,
                           &IID_IWICImagingFactory, (void **)&factory));
    return factory;
}

static void write_prop(IPropertyBag2 *bag, wchar_t *name, VARIANT *value,
                       const char *what)
{
    PROPBAG2 opt;
    HRESULT hr;

    memset(&opt, 0, sizeof opt);
    opt.pstrName = name;
    hr = IPropertyBag2_Write(bag, 1, &opt, value);
    if (FAILED(hr))
        fail_hr(what, hr);
}

/* ---- encode ---------------------------------------------------------- */

static int cmd_encode(int argc, char **argv)
{
    const NamedGuid *cont = NULL;
    const PixFmt *fmt = NULL;
    UINT width, height, stride, size, ncolors = 0;
    const char *in_path, *out_path, *pal_path = NULL;
    int has_quality = 0, subsampling = -1, interlace = 0, filter = -1, v5 = 0;
    float quality = 0.0f;
    unsigned __int64 stride64, size64;
    BYTE *pixels;
    DWORD in_size;
    WICColor colors[256];
    IWICImagingFactory *factory;
    IStream *out_stream = NULL;
    IWICBitmapEncoder *enc = NULL;
    IWICBitmapFrameEncode *frame = NULL;
    IPropertyBag2 *props = NULL;
    IWICPalette *pal = NULL;
    IWICBitmap *bmp = NULL;
    WICPixelFormatGUID pf;
    HGLOBAL hg = NULL;
    STATSTG st;
    const void *out_data;
    VARIANT v;
    size_t i;
    int a;

    if (argc < 6)
        usage();
    for (i = 0; i < 3; i++)
        if (!strcmp(argv[0], g_containers[i].name))
            cont = &g_containers[i];
    if (!cont)
        usage_error("unknown container (bmp, png or jpeg)", argv[0]);
    for (i = 0; i < COUNT(g_fmts); i++)
        if (!strcmp(argv[1], g_fmts[i].name))
            fmt = &g_fmts[i];
    if (!fmt)
        usage_error("unknown pixel format", argv[1]);
    width = parse_u32(argv[2], "bad width");
    height = parse_u32(argv[3], "bad height");
    in_path = argv[4];
    out_path = argv[5];

    for (a = 6; a < argc; a++) {
        const char *o = argv[a];
        const char *val = a + 1 < argc ? argv[a + 1] : NULL;

        if (!strcmp(o, "--palette")) {
            if (!val)
                usage_error("--palette needs a file", NULL);
            if (!fmt->indexed)
                usage_error("--palette is only for indexed formats", fmt->name);
            pal_path = val;
            a++;
        } else if (!strcmp(o, "--quality")) {
            char *end;
            double q;
            if (!val)
                usage_error("--quality needs a value", NULL);
            if (!IsEqualGUID(cont->guid, &GUID_ContainerFormatJpeg))
                usage_error("--quality is only for jpeg", NULL);
            q = strtod(val, &end);
            if (!*val || *end || !(q >= 0.0 && q <= 1.0))
                usage_error("--quality must be 0.0-1.0", val);
            quality = (float)q;
            has_quality = 1;
            a++;
        } else if (!strcmp(o, "--subsampling")) {
            if (!val)
                usage_error("--subsampling needs a value", NULL);
            if (!IsEqualGUID(cont->guid, &GUID_ContainerFormatJpeg))
                usage_error("--subsampling is only for jpeg", NULL);
            if (!strcmp(val, "420"))
                subsampling = WICJpegYCrCbSubsampling420;
            else if (!strcmp(val, "422"))
                subsampling = WICJpegYCrCbSubsampling422;
            else if (!strcmp(val, "444"))
                subsampling = WICJpegYCrCbSubsampling444;
            else if (!strcmp(val, "440"))
                subsampling = WICJpegYCrCbSubsampling440;
            else
                usage_error("--subsampling must be 420, 422, 444 or 440", val);
            a++;
        } else if (!strcmp(o, "--interlace")) {
            if (!IsEqualGUID(cont->guid, &GUID_ContainerFormatPng))
                usage_error("--interlace is only for png", NULL);
            interlace = 1;
        } else if (!strcmp(o, "--filter")) {
            if (!val)
                usage_error("--filter needs a value", NULL);
            if (!IsEqualGUID(cont->guid, &GUID_ContainerFormatPng))
                usage_error("--filter is only for png", NULL);
            if (!strcmp(val, "none"))
                filter = WICPngFilterNone;
            else if (!strcmp(val, "sub"))
                filter = WICPngFilterSub;
            else if (!strcmp(val, "up"))
                filter = WICPngFilterUp;
            else if (!strcmp(val, "avg"))
                filter = WICPngFilterAverage;
            else if (!strcmp(val, "paeth"))
                filter = WICPngFilterPaeth;
            else if (!strcmp(val, "adaptive"))
                filter = WICPngFilterAdaptive;
            else
                usage_error("--filter must be none, sub, up, avg, paeth or adaptive", val);
            a++;
        } else if (!strcmp(o, "--v5")) {
            if (!IsEqualGUID(cont->guid, &GUID_ContainerFormatBmp))
                usage_error("--v5 is only for bmp", NULL);
            v5 = 1;
        } else {
            usage_error("unknown option", o);
        }
    }
    if (fmt->indexed && !pal_path)
        usage_error("indexed formats need --palette", fmt->name);

    stride64 = ((unsigned __int64)width * fmt->bpp + 7) / 8;
    size64 = stride64 * height;
    if (size64 > 0x7FFFFFFF)
        usage_error("image too large", NULL);
    stride = (UINT)stride64;
    size = (UINT)size64;

    pixels = read_file(in_path, &in_size);
    if (in_size != size) {
        printf("error: %s has %lu bytes, expected %u (stride %u x %u rows)\n",
               in_path, (unsigned long)in_size, size, stride, height);
        exit(2);
    }
    if (pal_path) {
        DWORD pal_size;
        BYTE *pal_data = read_file(pal_path, &pal_size);
        if (pal_size == 0 || pal_size % 4 != 0 || pal_size / 4 > 256) {
            printf("error: %s must hold 1-256 u32 entries (has %lu bytes)\n",
                   pal_path, (unsigned long)pal_size);
            exit(2);
        }
        ncolors = pal_size / 4;
        memcpy(colors, pal_data, pal_size);
        free(pal_data);
    }

    factory = make_factory();
    /* Encode to memory and write the file only when everything worked. */
    CHECK(CreateStreamOnHGlobal(NULL, TRUE, &out_stream));
    CHECK(IWICImagingFactory_CreateEncoder(factory, cont->guid, NULL, &enc));
    CHECK(IWICBitmapEncoder_Initialize(enc, out_stream, WICBitmapEncoderNoCache));
    CHECK(IWICBitmapEncoder_CreateNewFrame(enc, &frame, &props));

    if (has_quality) {
        memset(&v, 0, sizeof v); /* VT_EMPTY, as VariantInit (oleaut32) would */
        V_VT(&v) = VT_R4;
        V_R4(&v) = quality;
        write_prop(props, L"ImageQuality", &v, "IPropertyBag2_Write(ImageQuality)");
    }
    if (subsampling >= 0) {
        memset(&v, 0, sizeof v); /* VT_EMPTY, as VariantInit (oleaut32) would */
        V_VT(&v) = VT_UI1;
        V_UI1(&v) = (BYTE)subsampling;
        write_prop(props, L"JpegYCrCbSubsampling", &v,
                   "IPropertyBag2_Write(JpegYCrCbSubsampling)");
    }
    if (interlace) {
        memset(&v, 0, sizeof v); /* VT_EMPTY, as VariantInit (oleaut32) would */
        V_VT(&v) = VT_BOOL;
        V_BOOL(&v) = VARIANT_TRUE;
        write_prop(props, L"InterlaceOption", &v, "IPropertyBag2_Write(InterlaceOption)");
    }
    if (filter >= 0) {
        memset(&v, 0, sizeof v); /* VT_EMPTY, as VariantInit (oleaut32) would */
        V_VT(&v) = VT_UI1;
        V_UI1(&v) = (BYTE)filter;
        write_prop(props, L"FilterOption", &v, "IPropertyBag2_Write(FilterOption)");
    }
    if (v5) {
        memset(&v, 0, sizeof v); /* VT_EMPTY, as VariantInit (oleaut32) would */
        V_VT(&v) = VT_BOOL;
        V_BOOL(&v) = VARIANT_TRUE;
        write_prop(props, L"EnableV5Header32bppBGRA", &v,
                   "IPropertyBag2_Write(EnableV5Header32bppBGRA)");
    }

    CHECK(IWICBitmapFrameEncode_Initialize(frame, props));
    CHECK(IWICBitmapFrameEncode_SetSize(frame, width, height));
    pf = *fmt->guid;
    CHECK(IWICBitmapFrameEncode_SetPixelFormat(frame, &pf));
    if (!IsEqualGUID(&pf, fmt->guid)) {
        printf("format changed to %s\n", fmt_name(&pf));
        exit(3);
    }

    if (ncolors) {
        CHECK(IWICImagingFactory_CreatePalette(factory, &pal));
        CHECK(IWICPalette_InitializeCustom(pal, colors, ncolors));
        CHECK(IWICBitmapFrameEncode_SetPalette(frame, pal));
    }
    CHECK(IWICImagingFactory_CreateBitmapFromMemory(factory, width, height, fmt->guid,
                                                    stride, size, pixels, &bmp));
    if (pal)
        CHECK(IWICBitmap_SetPalette(bmp, pal));
    CHECK(IWICBitmapFrameEncode_WriteSource(frame, (IWICBitmapSource *)bmp, NULL));
    CHECK(IWICBitmapFrameEncode_Commit(frame));
    CHECK(IWICBitmapEncoder_Commit(enc));

    CHECK(IStream_Stat(out_stream, &st, STATFLAG_NONAME));
    CHECK(GetHGlobalFromStream(out_stream, &hg));
    out_data = GlobalLock(hg);
    if (!out_data) {
        printf("error: GlobalLock failed\n");
        exit(1);
    }
    write_file(out_path, NULL, 0, out_data, (size_t)st.cbSize.QuadPart);
    GlobalUnlock(hg);
    printf("encoded %ux%u container=%s pixfmt=%s bytes=%llu\n", width, height,
           cont->name, fmt->name, (unsigned long long)st.cbSize.QuadPart);

    IWICBitmap_Release(bmp);
    if (pal)
        IWICPalette_Release(pal);
    IPropertyBag2_Release(props);
    IWICBitmapFrameEncode_Release(frame);
    IWICBitmapEncoder_Release(enc);
    IStream_Release(out_stream);
    IWICImagingFactory_Release(factory);
    free(pixels);
    CoUninitialize();
    return 0;
}

/* ---- decode ---------------------------------------------------------- */

typedef struct {
    UINT width, height;
    GUID container;
    WICPixelFormatGUID pixfmt;
} DecodeInfo;

/* Decodes frame 0 of an image held in memory into straight 32bpp BGRA.
 * Allocates *pixels on the first call (when it is NULL). */
static void decode_mem(IWICImagingFactory *factory, BYTE *data, DWORD size,
                       BYTE **pixels, UINT *pixels_size, DecodeInfo *info)
{
    IWICStream *stream = NULL;
    IWICBitmapDecoder *dec = NULL;
    IWICBitmapFrameDecode *frame = NULL;
    IWICFormatConverter *conv = NULL;
    unsigned __int64 size64;

    CHECK(IWICImagingFactory_CreateStream(factory, &stream));
    CHECK(IWICStream_InitializeFromMemory(stream, data, size));
    CHECK(IWICImagingFactory_CreateDecoderFromStream(factory, (IStream *)stream, NULL,
                                                     WICDecodeMetadataCacheOnDemand, &dec));
    CHECK(IWICBitmapDecoder_GetFrame(dec, 0, &frame));
    if (!*pixels) {
        CHECK(IWICBitmapDecoder_GetContainerFormat(dec, &info->container));
        CHECK(IWICBitmapFrameDecode_GetSize(frame, &info->width, &info->height));
        CHECK(IWICBitmapFrameDecode_GetPixelFormat(frame, &info->pixfmt));
        size64 = (unsigned __int64)info->width * 4 * info->height;
        if (size64 > 0x7FFFFFFF) {
            printf("error: decoded image too large (%ux%u)\n", info->width, info->height);
            exit(1);
        }
        *pixels_size = (UINT)size64;
        *pixels = (BYTE *)malloc(size64 ? (size_t)size64 : 1);
        if (!*pixels) {
            printf("error: out of memory\n");
            exit(1);
        }
    }
    CHECK(IWICImagingFactory_CreateFormatConverter(factory, &conv));
    CHECK(IWICFormatConverter_Initialize(conv, (IWICBitmapSource *)frame,
                                         &GUID_WICPixelFormat32bppBGRA,
                                         WICBitmapDitherTypeNone, NULL, 0.0,
                                         WICBitmapPaletteTypeCustom));
    CHECK(IWICFormatConverter_CopyPixels(conv, NULL, info->width * 4, *pixels_size, *pixels));

    IWICFormatConverter_Release(conv);
    IWICBitmapFrameDecode_Release(frame);
    IWICBitmapDecoder_Release(dec);
    IWICStream_Release(stream);
}

static int cmp_double(const void *a, const void *b)
{
    double x = *(const double *)a, y = *(const double *)b;
    return x < y ? -1 : x > y ? 1 : 0;
}

static int cmd_decode(int argc, char **argv)
{
    const char *in_path, *out_path;
    UINT runs = 0, pixels_size = 0, i;
    BYTE *data, *pixels = NULL;
    DWORD size;
    IWICImagingFactory *factory;
    DecodeInfo info;
    BYTE head[8];

    if (argc < 2)
        usage();
    in_path = argv[0];
    out_path = argv[1];
    for (i = 2; i < (UINT)argc; i++) {
        if (!strcmp(argv[i], "--time")) {
            if (i + 1 >= (UINT)argc)
                usage_error("--time needs a count", NULL);
            runs = parse_u32(argv[i + 1], "bad --time count");
            i++;
        } else {
            usage_error("unknown option", argv[i]);
        }
    }

    data = read_file(in_path, &size);
    factory = make_factory();
    memset(&info, 0, sizeof info);
    decode_mem(factory, data, size, &pixels, &pixels_size, &info);

    head[0] = (BYTE)info.width;
    head[1] = (BYTE)(info.width >> 8);
    head[2] = (BYTE)(info.width >> 16);
    head[3] = (BYTE)(info.width >> 24);
    head[4] = (BYTE)info.height;
    head[5] = (BYTE)(info.height >> 8);
    head[6] = (BYTE)(info.height >> 16);
    head[7] = (BYTE)(info.height >> 24);
    write_file(out_path, head, sizeof head, pixels, pixels_size);
    printf("decoded %ux%u container=%s ", info.width, info.height,
           container_name(&info.container));
    printf("pixfmt=%s\n", fmt_name(&info.pixfmt));

    if (runs) {
        LARGE_INTEGER freq, t0, t1;
        double *ms = (double *)malloc(sizeof(double) * runs);
        double best, median;

        if (!ms) {
            printf("error: out of memory\n");
            exit(1);
        }
        QueryPerformanceFrequency(&freq);
        for (i = 0; i < runs; i++) {
            QueryPerformanceCounter(&t0);
            decode_mem(factory, data, size, &pixels, &pixels_size, &info);
            QueryPerformanceCounter(&t1);
            ms[i] = (double)(t1.QuadPart - t0.QuadPart) * 1000.0 / (double)freq.QuadPart;
        }
        qsort(ms, runs, sizeof(double), cmp_double);
        best = ms[0];
        median = runs % 2 ? ms[runs / 2] : (ms[runs / 2 - 1] + ms[runs / 2]) / 2.0;
        printf("time best=%.3f ms median=%.3f ms\n", best, median);
        free(ms);
    }

    IWICImagingFactory_Release(factory);
    free(pixels);
    free(data);
    CoUninitialize();
    return 0;
}

int main(int argc, char **argv)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc >= 2 && !strcmp(argv[1], "encode"))
        return cmd_encode(argc - 2, argv + 2);
    if (argc >= 2 && !strcmp(argv[1], "decode"))
        return cmd_decode(argc - 2, argv + 2);
    usage();
}
