/* DirectSound's 3D buffers and listener: which buffers have them and
   which interfaces lead to which, their reference counts, the default
   parameters, every Get and Set with good and bad values (floats are
   printed with their bits, so that the normalising of directions is
   compared to the last bit), deferred settings, and what a duplicate and
   a new primary buffer keep. Every buffer is silent and none is played.

   Left out: an orientation that normalises to infinities or NaNs
   (infinite or very small denormal components), with which Windows's
   SetOrientation crashes. */
// libs: dsound dxguid user32 ole32
#define COBJMACROS /* IUnknown_AddRef and so on, with MinGW */
#include <windows.h>
#include <mmsystem.h>
#include <dsound.h>
#include <stdio.h>
#include <string.h>

typedef IDirectSound3DBuffer Buf3d;
typedef IDirectSound3DListener Ears;

static float from_bits(unsigned u)
{
    float f;
    memcpy(&f, &u, 4);
    return f;
}

static unsigned bits(float f)
{
    unsigned u;
    memcpy(&u, &f, 4);
    return u;
}

static void num(const char *name, float f)
{
    unsigned u = bits(f);
    if ((u & 0x7F800000) == 0x7F800000)
        printf("%s [%08x]", name, u);
    else
        printf("%s %g [%08x]", name, f, u);
}

static void vec(const char *name, D3DVECTOR v)
{
    printf(" %s (", name);
    num("", v.x);
    num("", v.y);
    num("", v.z);
    printf(")");
}

static void hr(const char *what, HRESULT r)
{
    printf("%s: %08lx\n", what, (unsigned long)r);
}

static D3DVECTOR xyz(float x, float y, float z)
{
    D3DVECTOR v;
    v.x = x;
    v.y = y;
    v.z = z;
    return v;
}

static void show_params(const DS3DBUFFER *d)
{
    vec("position", d->vPosition);
    vec("velocity", d->vVelocity);
    printf("\n   ");
    vec("cone", d->vConeOrientation);
    printf(" %lu to %lu, outside %ld,", d->dwInsideConeAngle, d->dwOutsideConeAngle, d->lConeOutsideVolume);
    num(" min", d->flMinDistance);
    num(" max", d->flMaxDistance);
    printf(" mode %lu\n", d->dwMode);
}

static void show(const char *when, Buf3d *q)
{
    DS3DBUFFER d;
    HRESULT r;
    memset(&d, 0xCC, sizeof d);
    d.dwSize = sizeof d;
    r = IDirectSound3DBuffer_GetAllParameters(q, &d);
    printf("  %s: %08lx\n   ", when, (unsigned long)r);
    show_params(&d);
}

static void show_ears_params(const DS3DLISTENER *d)
{
    vec("position", d->vPosition);
    vec("velocity", d->vVelocity);
    printf("\n   ");
    vec("front", d->vOrientFront);
    vec("top", d->vOrientTop);
    printf("\n   ");
    num(" distance", d->flDistanceFactor);
    num(" rolloff", d->flRolloffFactor);
    num(" doppler", d->flDopplerFactor);
    printf("\n");
}

static void show_ears(const char *when, Ears *l)
{
    DS3DLISTENER d;
    HRESULT r;
    memset(&d, 0xCC, sizeof d);
    d.dwSize = sizeof d;
    r = IDirectSound3DListener_GetAllParameters(l, &d);
    printf("  %s: %08lx\n   ", when, (unsigned long)r);
    show_ears_params(&d);
}

static ULONG refs(void *p)
{
    IUnknown_AddRef((IUnknown *)p);
    return IUnknown_Release((IUnknown *)p);
}

/* Which interfaces an object gives, and what that does to the counts. */
static void interfaces(const char *name, void *from)
{
    static const struct {
        const char *name;
        const IID *iid;
    } t[] = {
        { "IUnknown", &IID_IUnknown },
        { "IDirectSoundBuffer", &IID_IDirectSoundBuffer },
        { "IDirectSoundBuffer8", &IID_IDirectSoundBuffer8 },
        { "IDirectSound3DBuffer", &IID_IDirectSound3DBuffer },
        { "IDirectSound3DListener", &IID_IDirectSound3DListener },
        { "IDirectSoundNotify", &IID_IDirectSoundNotify },
        { "IDirectSound", &IID_IDirectSound },
    };
    int i;
    printf("%s's interfaces:\n", name);
    for (i = 0; i < (int)(sizeof t / sizeof t[0]); i++) {
        void *to = &i;
        HRESULT r = IUnknown_QueryInterface((IUnknown *)from, t[i].iid, &to);
        printf("  %s: %08lx", t[i].name, (unsigned long)r);
        if (SUCCEEDED(r)) {
            ULONG a = refs(to), b = refs(from);
            printf(" %s, references %lu and %lu", to == from ? "the same" : "another", a, b);
            a = IUnknown_Release((IUnknown *)to);
            b = refs(from);
            printf(", released %lu and %lu\n", a, b);
        } else {
            printf(" %s\n", to == NULL ? "NULL" : "untouched");
        }
    }
}

static HRESULT make(IDirectSound8 *ds, DWORD flags, int channels, int width, const GUID *algorithm, IDirectSoundBuffer **out)
{
    DSBUFFERDESC d;
    WAVEFORMATEX w;
    HRESULT r;
    memset(&d, 0, sizeof d);
    memset(&w, 0, sizeof w);
    w.wFormatTag = WAVE_FORMAT_PCM;
    w.nChannels = (WORD)channels;
    w.nSamplesPerSec = 22050;
    w.wBitsPerSample = (WORD)width;
    w.nBlockAlign = (WORD)(channels * width / 8);
    w.nAvgBytesPerSec = 22050 * w.nBlockAlign;
    d.dwSize = sizeof d;
    d.dwFlags = flags;
    if (!(flags & DSBCAPS_PRIMARYBUFFER)) {
        d.dwBufferBytes = 4096;
        d.lpwfxFormat = &w;
    }
    if (algorithm)
        d.guid3DAlgorithm = *algorithm;
    *out = NULL;
    r = IDirectSound8_CreateSoundBuffer(ds, &d, out, NULL);
    if (SUCCEEDED(r) && !(flags & DSBCAPS_PRIMARYBUFFER)) {
        void *p = NULL;
        DWORD n = 0;
        if (IDirectSoundBuffer_Lock(*out, 0, 0, &p, &n, NULL, NULL, DSBLOCK_ENTIREBUFFER) == DS_OK) {
            memset(p, width == 8 ? 0x80 : 0, n);
            IDirectSoundBuffer_Unlock(*out, p, n, NULL, 0);
        }
    }
    return r;
}

static void try_make(IDirectSound8 *ds, const char *name, DWORD flags, int channels, int width, const GUID *algorithm)
{
    IDirectSoundBuffer *b;
    HRESULT r = make(ds, flags, channels, width, algorithm, &b);
    printf("%s, %d channel(s) of %d bits: %08lx", name, channels, width, (unsigned long)r);
    if (b) {
        Buf3d *q = NULL;
        r = IDirectSoundBuffer_QueryInterface(b, &IID_IDirectSound3DBuffer, (void **)&q);
        printf(", 3D buffer %08lx", (unsigned long)r);
        if (q)
            IDirectSound3DBuffer_Release(q);
        IDirectSoundBuffer_Release(b);
    }
    printf("\n");
}

static void creation(IDirectSound8 *ds)
{
    static const GUID other = { 0x12345678, 0x1234, 0x5678, { 1, 2, 3, 4, 5, 6, 7, 8 } };
    int c;
    printf("== Buffers with 3D\n");
    for (c = 1; c <= 2; c++) {
        try_make(ds, "plain", 0, c, 16, NULL);
        try_make(ds, "3D", DSBCAPS_CTRL3D, c, 16, NULL);
        try_make(ds, "3D", DSBCAPS_CTRL3D, c, 8, NULL);
        try_make(ds, "3D and volume and frequency", DSBCAPS_CTRL3D | DSBCAPS_CTRLVOLUME | DSBCAPS_CTRLFREQUENCY, c, 16, NULL);
        try_make(ds, "3D and pan", DSBCAPS_CTRL3D | DSBCAPS_CTRLPAN, c, 16, NULL);
        try_make(ds, "3D, mute at the greatest distance", DSBCAPS_CTRL3D | DSBCAPS_MUTE3DATMAXDISTANCE, c, 16, NULL);
        try_make(ds, "mute at the greatest distance without 3D", DSBCAPS_MUTE3DATMAXDISTANCE, c, 16, NULL);
    }
    try_make(ds, "algorithm none", DSBCAPS_CTRL3D, 1, 16, &DS3DALG_NO_VIRTUALIZATION);
    try_make(ds, "algorithm full HRTF", DSBCAPS_CTRL3D, 1, 16, &DS3DALG_HRTF_FULL);
    try_make(ds, "algorithm light HRTF", DSBCAPS_CTRL3D, 1, 16, &DS3DALG_HRTF_LIGHT);
    try_make(ds, "an unknown algorithm", DSBCAPS_CTRL3D, 1, 16, &other);
    try_make(ds, "algorithm none without 3D", 0, 1, 16, &DS3DALG_NO_VIRTUALIZATION);
    try_make(ds, "algorithm full HRTF without 3D", 0, 1, 16, &DS3DALG_HRTF_FULL);
    try_make(ds, "an unknown algorithm without 3D", 0, 1, 16, &other);
}

/* The setters of one float and of one vector, by number. */
static HRESULT set_float(Buf3d *q, Ears *l, int which, float f, DWORD apply)
{
    switch (which) {
    case 0: return IDirectSound3DBuffer_SetMinDistance(q, f, apply);
    case 1: return IDirectSound3DBuffer_SetMaxDistance(q, f, apply);
    case 2: return IDirectSound3DListener_SetDistanceFactor(l, f, apply);
    case 3: return IDirectSound3DListener_SetRolloffFactor(l, f, apply);
    default: return IDirectSound3DListener_SetDopplerFactor(l, f, apply);
    }
}

static HRESULT get_float(Buf3d *q, Ears *l, int which, float *f)
{
    switch (which) {
    case 0: return IDirectSound3DBuffer_GetMinDistance(q, f);
    case 1: return IDirectSound3DBuffer_GetMaxDistance(q, f);
    case 2: return IDirectSound3DListener_GetDistanceFactor(l, f);
    case 3: return IDirectSound3DListener_GetRolloffFactor(l, f);
    default: return IDirectSound3DListener_GetDopplerFactor(l, f);
    }
}

static HRESULT set_vector(Buf3d *q, Ears *l, int which, D3DVECTOR v, DWORD apply)
{
    switch (which) {
    case 0: return IDirectSound3DBuffer_SetPosition(q, v.x, v.y, v.z, apply);
    case 1: return IDirectSound3DBuffer_SetVelocity(q, v.x, v.y, v.z, apply);
    case 2: return IDirectSound3DListener_SetPosition(l, v.x, v.y, v.z, apply);
    case 3: return IDirectSound3DListener_SetVelocity(l, v.x, v.y, v.z, apply);
    default: return IDirectSound3DBuffer_SetConeOrientation(q, v.x, v.y, v.z, apply);
    }
}

static HRESULT get_vector(Buf3d *q, Ears *l, int which, D3DVECTOR *v)
{
    switch (which) {
    case 0: return IDirectSound3DBuffer_GetPosition(q, v);
    case 1: return IDirectSound3DBuffer_GetVelocity(q, v);
    case 2: return IDirectSound3DListener_GetPosition(l, v);
    case 3: return IDirectSound3DListener_GetVelocity(l, v);
    default: return IDirectSound3DBuffer_GetConeOrientation(q, v);
    }
}

static const char *const FLOATS[5] = { "MinDistance", "MaxDistance", "DistanceFactor", "RolloffFactor", "DopplerFactor" };
static const char *const VECTORS[5] = { "Position", "Velocity", "listener's Position", "listener's Velocity", "ConeOrientation" };

static void floats(Buf3d *q, Ears *l)
{
    static const unsigned values[] = {
        0x00000000, 0x80000000, 0x00000001, 0x007FFFFF, 0x00800000, 0x3F800000, 0xBF800000, 0x41200000, 0x41200001,
        0x4E6E6B28, 0x501502F9, 0x7F7FFFFF, 0xFF7FFFFF, 0x7F800000, 0xFF800000, 0x7FC00000, 0xFFC00000,
    };
    int which, i;
    printf("== Distances and factors\n");
    for (which = 0; which < 5; which++) {
        for (i = 0; i < (int)(sizeof values / sizeof values[0]); i++) {
            float f = from_bits(values[i]), back = -5;
            HRESULT r, g;
            set_float(q, l, which, 3, DS3D_IMMEDIATE);
            r = set_float(q, l, which, f, DS3D_IMMEDIATE);
            g = get_float(q, l, which, &back);
            printf("%s", FLOATS[which]);
            num("", f);
            printf(": %08lx, %08lx", (unsigned long)r, (unsigned long)g);
            num("", back);
            printf("\n");
        }
        set_float(q, l, which, which == 1 ? DS3D_DEFAULTMAXDISTANCE : 1, DS3D_IMMEDIATE);
        hr("  to NULL", get_float(q, l, which, NULL));
    }
    IDirectSound3DBuffer_SetMinDistance(q, 50, DS3D_IMMEDIATE);
    hr("a greatest distance below the least", IDirectSound3DBuffer_SetMaxDistance(q, 10, DS3D_IMMEDIATE));
    show("buffer", q);
    IDirectSound3DBuffer_SetMinDistance(q, 1, DS3D_IMMEDIATE);
    IDirectSound3DBuffer_SetMaxDistance(q, DS3D_DEFAULTMAXDISTANCE, DS3D_IMMEDIATE);
}

static void vectors(Buf3d *q, Ears *l)
{
    static const unsigned values[][3] = {
        { 0x00000000, 0x00000000, 0x00000000 }, { 0x80000000, 0x00000000, 0x80000000 }, { 0x3F800000, 0x40000000, 0x40400000 },
        { 0xC0400000, 0x00000000, 0x40800000 }, { 0x00000001, 0x40000000, 0x40400000 }, { 0x006CE3EE, 0x000AE398, 0x00000000 },
        { 0x7F7FFFFF, 0x40000000, 0x40400000 }, { 0xFF7FFFFF, 0x7F7FFFFF, 0x00000000 }, { 0x7F61B1E6, 0x7F61B1E6, 0x7F61B1E6 },
        { 0x7F800000, 0x40000000, 0x40400000 }, { 0x3F800000, 0xFF800000, 0x40400000 }, { 0x7FC00000, 0x40000000, 0x40400000 },
        { 0x3F800000, 0x40000000, 0xFFC00000 }, { 0x1E3CE508, 0x1E3CE508, 0x9E3CE508 }, { 0x60AD78EC, 0x60AD78EC, 0x00000000 },
    };
    int which, i;
    printf("== Vectors\n");
    for (which = 0; which < 5; which++) {
        for (i = 0; i < (int)(sizeof values / sizeof values[0]); i++) {
            D3DVECTOR v = xyz(from_bits(values[i][0]), from_bits(values[i][1]), from_bits(values[i][2])), back = xyz(-5, -5, -5);
            HRESULT r, g;
            set_vector(q, l, which, xyz(1, 0, 0), DS3D_IMMEDIATE);
            r = set_vector(q, l, which, v, DS3D_IMMEDIATE);
            g = get_vector(q, l, which, &back);
            printf("%s", VECTORS[which]);
            vec("", v);
            printf(": %08lx, %08lx", (unsigned long)r, (unsigned long)g);
            vec("", back);
            printf("\n");
        }
        set_vector(q, l, which, which == 4 ? xyz(0, 0, 1) : xyz(0, 0, 0), DS3D_IMMEDIATE);
        hr("  to NULL", get_vector(q, l, which, NULL));
    }
}

static void orient(Ears *l, float fx, float fy, float fz, float tx, float ty, float tz)
{
    D3DVECTOR f, t;
    HRESULT r;
    IDirectSound3DListener_SetOrientation(l, 0, 0, 1, 0, 1, 0, DS3D_IMMEDIATE);
    r = IDirectSound3DListener_SetOrientation(l, fx, fy, fz, tx, ty, tz, DS3D_IMMEDIATE);
    f = t = xyz(-5, -5, -5);
    IDirectSound3DListener_GetOrientation(l, &f, &t);
    printf("(%g %g %g) (%g %g %g): %08lx", fx, fy, fz, tx, ty, tz, (unsigned long)r);
    vec("front", f);
    vec("top", t);
    printf("\n");
}

/* A component of a made-up vector: -1000 to 1000 in thousandths. */
static float component(unsigned *seed)
{
    *seed = *seed * 1103515245u + 12345u;
    return (float)((int)((*seed >> 8) % 2000001) - 1000000) / 1000.0f;
}

static void orientations(Ears *l)
{
    static const float t[][6] = {
        { 0, 0, 1, 0, 1, 0 },          { 0, 0, 2, 0, 5, 0 },       { 0, 0, -1, 0, 1, 0 },         { 1, 1, 0, 0, 1, 0 },
        { 0, 0, 1, 1, 1, 1 },          { 1, 2, 3, 4, 5, 6 },       { 3, 0, 4, 0, 1, 0 },          { 0, 0, 1, 0, 1e-6f, 1 },
        { 0, 0, 0, 0, 1, 0 },          { 0, 0, 1, 0, 0, 0 },       { 0, 0, 0, 0, 0, 0 },          { 0, 0, 1, 0, 0, 1 },
        { 0, 0, 1, 0, 0, -3 },         { 1, 2, 3, 2, 4, 6 },       { 1, 2, 3, -7, -14, -21 },     { 5, 7, 11, 55, 77, 121 },
        { 0, 0, 1e-20f, 0, 1e-20f, 0 }, { 0, 0, 1e20f, 0, 1e20f, 0 }, { 3e38f, 3e38f, 3e38f, 0, 1, 0 }, { 0, 0, 1, 0, 1e-30f, 1 },
    };
    D3DVECTOR v = xyz(9, 9, 9);
    float nan = from_bits(0x7FC00000);
    unsigned seed = 1;
    int i;
    printf("== Orientations\n");
    for (i = 0; i < (int)(sizeof t / sizeof t[0]); i++)
        orient(l, t[i][0], t[i][1], t[i][2], t[i][3], t[i][4], t[i][5]);
    hr("NaN in front", IDirectSound3DListener_SetOrientation(l, nan, 0, 1, 0, 1, 0, DS3D_IMMEDIATE));
    hr("NaN in top", IDirectSound3DListener_SetOrientation(l, 0, 0, 1, 0, nan, 0, DS3D_IMMEDIATE));
    hr("no front to write to", IDirectSound3DListener_GetOrientation(l, NULL, &v));
    hr("no top to write to", IDirectSound3DListener_GetOrientation(l, &v, NULL));
    printf("the other vector is %g\n", v.x);
    for (i = 0; i < 60; i++) {
        float c[6];
        int k;
        for (k = 0; k < 6; k++)
            c[k] = component(&seed);
        orient(l, c[0], c[1], c[2], c[3], c[4], c[5]);
    }
    IDirectSound3DListener_SetOrientation(l, 0, 0, 1, 0, 1, 0, DS3D_IMMEDIATE);
}

static void integers(Buf3d *q)
{
    static const DWORD angles[][2] = { { 0, 0 }, { 0, 360 }, { 10, 20 }, { 20, 10 }, { 90, 90 }, { 0, 361 }, { 361, 361 }, { 360, 0 }, { 0xFFFFFFFF, 0xFFFFFFFF }, { 360, 360 } };
    static const LONG volumes[] = { -1, -10000, -10001, 1, 10000, (LONG)0x80000000, -600, 0 };
    static const DWORD modes[] = { DS3DMODE_HEADRELATIVE, DS3DMODE_DISABLE, 3, 0xFFFFFFFF, DS3DMODE_NORMAL };
    DWORD a, b;
    LONG v;
    HRESULT r;
    int i;
    printf("== Cones and modes\n");
    for (i = 0; i < (int)(sizeof angles / sizeof angles[0]); i++) {
        r = IDirectSound3DBuffer_SetConeAngles(q, angles[i][0], angles[i][1], DS3D_IMMEDIATE);
        a = b = 7;
        IDirectSound3DBuffer_GetConeAngles(q, &a, &b);
        printf("ConeAngles %lu %lu: %08lx, %lu %lu\n", angles[i][0], angles[i][1], (unsigned long)r, a, b);
    }
    a = b = 7;
    r = IDirectSound3DBuffer_GetConeAngles(q, NULL, &b);
    printf("no inside angle: %08lx %lu\n", (unsigned long)r, b);
    r = IDirectSound3DBuffer_GetConeAngles(q, &a, NULL);
    printf("no outside angle: %08lx %lu\n", (unsigned long)r, a);
    hr("neither angle", IDirectSound3DBuffer_GetConeAngles(q, NULL, NULL));
    for (i = 0; i < (int)(sizeof volumes / sizeof volumes[0]); i++) {
        r = IDirectSound3DBuffer_SetConeOutsideVolume(q, volumes[i], DS3D_IMMEDIATE);
        v = 7;
        IDirectSound3DBuffer_GetConeOutsideVolume(q, &v);
        printf("ConeOutsideVolume %ld: %08lx, %ld\n", volumes[i], (unsigned long)r, v);
    }
    hr("no volume", IDirectSound3DBuffer_GetConeOutsideVolume(q, NULL));
    for (i = 0; i < (int)(sizeof modes / sizeof modes[0]); i++) {
        r = IDirectSound3DBuffer_SetMode(q, modes[i], DS3D_IMMEDIATE);
        a = 7;
        IDirectSound3DBuffer_GetMode(q, &a);
        printf("Mode %lu: %08lx, %lu\n", modes[i], (unsigned long)r, a);
    }
    hr("no mode", IDirectSound3DBuffer_GetMode(q, NULL));
}

/* Parameters unlike the defaults. */
static DS3DBUFFER sample(void)
{
    DS3DBUFFER d;
    memset(&d, 0, sizeof d);
    d.dwSize = sizeof d;
    d.vPosition = xyz(1, 2, 3);
    d.vVelocity = xyz(4, 5, 6);
    d.dwInsideConeAngle = 30;
    d.dwOutsideConeAngle = 60;
    d.vConeOrientation = xyz(1, 2, 3);
    d.lConeOutsideVolume = -500;
    d.flMinDistance = 2;
    d.flMaxDistance = 50;
    d.dwMode = DS3DMODE_HEADRELATIVE;
    return d;
}

static DS3DLISTENER sample_ears(void)
{
    DS3DLISTENER d;
    memset(&d, 0, sizeof d);
    d.dwSize = sizeof d;
    d.vPosition = xyz(1, 2, 3);
    d.vVelocity = xyz(4, 5, 6);
    d.vOrientFront = xyz(1, 2, 3);
    d.vOrientTop = xyz(4, 5, 6);
    d.flDistanceFactor = 2;
    d.flRolloffFactor = 3;
    d.flDopplerFactor = 4;
    return d;
}

static void all_at_once(Buf3d *q, Ears *l)
{
    static const DWORD sizes[] = { 0, 4, 60, 63, 65, 68, 128, 0xFFFFFFFF };
    static const char *const bad[] = { "size", "larger size", "angles", "cone", "volume", "least", "greatest", "mode", "NaN cone", "apply" };
    static const char *const bad_ears[] = { "size", "larger size", "front", "parallel", "distance", "rolloff", "doppler", "NaN top", "apply" };
    DS3DBUFFER d;
    DS3DLISTENER e;
    HRESULT r;
    int i;
    printf("== All parameters\n");
    for (i = 0; i < (int)(sizeof sizes / sizeof sizes[0]); i++) {
        HRESULT s;
        memset(&d, 0, sizeof d);
        memset(&e, 0, sizeof e);
        d.dwSize = e.dwSize = sizes[i];
        r = IDirectSound3DBuffer_GetAllParameters(q, &d);
        s = IDirectSound3DListener_GetAllParameters(l, &e);
        printf("size %lu: %08lx %08lx\n", sizes[i], (unsigned long)r, (unsigned long)s);
    }
    hr("Get to NULL", IDirectSound3DBuffer_GetAllParameters(q, NULL));
    hr("Get the listener's to NULL", IDirectSound3DListener_GetAllParameters(l, NULL));
    hr("Set from NULL", IDirectSound3DBuffer_SetAllParameters(q, NULL, DS3D_IMMEDIATE));
    hr("Set the listener's from NULL", IDirectSound3DListener_SetAllParameters(l, NULL, DS3D_IMMEDIATE));

    d = sample();
    hr("Set", IDirectSound3DBuffer_SetAllParameters(q, &d, DS3D_IMMEDIATE));
    printf("  the caller's structure after it:\n   ");
    show_params(&d);
    show("buffer", q);
    for (i = 0; i < (int)(sizeof bad / sizeof bad[0]); i++) {
        d = sample();
        d.vPosition = xyz(99, 99, 99);
        switch (i) {
        case 0: d.dwSize = 60; break;
        case 1: d.dwSize = 68; break;
        case 2: d.dwInsideConeAngle = 61; break;
        case 3: d.vConeOrientation = xyz(0, 0, 0); break;
        case 4: d.lConeOutsideVolume = 1; break;
        case 5: d.flMinDistance = 0; break;
        case 6: d.flMaxDistance = -1; break;
        case 7: d.dwMode = 3; break;
        case 8: d.vConeOrientation.y = from_bits(0x7FC00000); break;
        }
        r = IDirectSound3DBuffer_SetAllParameters(q, &d, i == 9 ? 2 : DS3D_IMMEDIATE);
        printf("Set, bad %s: %08lx, the caller's cone direction %g\n", bad[i], (unsigned long)r, d.vConeOrientation.x);
    }
    show("buffer", q);

    e = sample_ears();
    hr("Set the listener's", IDirectSound3DListener_SetAllParameters(l, &e, DS3D_IMMEDIATE));
    printf("  the caller's structure after it:\n   ");
    show_ears_params(&e);
    show_ears("listener", l);
    for (i = 0; i < (int)(sizeof bad_ears / sizeof bad_ears[0]); i++) {
        e = sample_ears();
        e.vPosition = xyz(99, 99, 99);
        switch (i) {
        case 0: e.dwSize = 60; break;
        case 1: e.dwSize = 68; break;
        case 2: e.vOrientFront = xyz(0, 0, 0); break;
        case 3: e.vOrientTop = e.vOrientFront; break;
        case 4: e.flDistanceFactor = 0; break;
        case 5: e.flRolloffFactor = 11; break;
        case 6: e.flDopplerFactor = -1; break;
        case 7: e.vOrientTop.x = from_bits(0x7FC00000); break;
        }
        r = IDirectSound3DListener_SetAllParameters(l, &e, i == 8 ? 2 : DS3D_IMMEDIATE);
        printf("Set the listener's, bad %s: %08lx, the caller's front %g\n", bad_ears[i], (unsigned long)r, e.vOrientFront.x);
    }
    show_ears("listener", l);
}

static void deferred(Buf3d *q, Ears *l)
{
    static const DWORD apply[] = { 2, 3, 0x80000000, 0xFFFFFFFF };
    DS3DBUFFER d = sample();
    DS3DLISTENER e = sample_ears();
    int i;
    printf("== Deferred settings\n");
    IDirectSound3DBuffer_SetAllParameters(q, &d, DS3D_IMMEDIATE);
    IDirectSound3DListener_SetAllParameters(l, &e, DS3D_IMMEDIATE);
    for (i = 0; i < (int)(sizeof apply / sizeof apply[0]); i++) {
        HRESULT r = IDirectSound3DBuffer_SetPosition(q, 8, 8, 8, apply[i]);
        HRESULT s = IDirectSound3DListener_SetPosition(l, 8, 8, 8, apply[i]);
        printf("apply %#lx: %08lx %08lx\n", apply[i], (unsigned long)r, (unsigned long)s);
    }
    hr("deferred position", IDirectSound3DBuffer_SetPosition(q, 7, 8, 9, DS3D_DEFERRED));
    hr("deferred mode", IDirectSound3DBuffer_SetMode(q, DS3DMODE_DISABLE, DS3D_DEFERRED));
    hr("deferred angles", IDirectSound3DBuffer_SetConeAngles(q, 1, 2, DS3D_DEFERRED));
    hr("deferred outside volume", IDirectSound3DBuffer_SetConeOutsideVolume(q, -9, DS3D_DEFERRED));
    hr("deferred least distance", IDirectSound3DBuffer_SetMinDistance(q, 5, DS3D_DEFERRED));
    hr("deferred bad least distance", IDirectSound3DBuffer_SetMinDistance(q, -5, DS3D_DEFERRED));
    hr("deferred cone", IDirectSound3DBuffer_SetConeOrientation(q, 0, 5, 0, DS3D_DEFERRED));
    show("before the commit", q);
    IDirectSound3DBuffer_SetVelocity(q, 40, 40, 40, DS3D_IMMEDIATE);
    IDirectSound3DBuffer_SetPosition(q, 70, 80, 90, DS3D_IMMEDIATE);
    show("velocity and position set at once", q);
    hr("deferred rolloff", IDirectSound3DListener_SetRolloffFactor(l, 5, DS3D_DEFERRED));
    hr("deferred orientation", IDirectSound3DListener_SetOrientation(l, 1, 0, 0, 0, 1, 0, DS3D_DEFERRED));
    hr("deferred bad orientation", IDirectSound3DListener_SetOrientation(l, 1, 0, 0, 1, 0, 0, DS3D_DEFERRED));
    IDirectSound3DListener_SetDopplerFactor(l, 1, DS3D_IMMEDIATE);
    show_ears("before the commit, Doppler set at once", l);
    hr("commit", IDirectSound3DListener_CommitDeferredSettings(l));
    show("after the commit", q);
    show_ears("after the commit", l);

    d = sample();
    d.vPosition = xyz(55, 0, 0);
    hr("all deferred", IDirectSound3DBuffer_SetAllParameters(q, &d, DS3D_DEFERRED));
    printf("  the caller's structure after it:\n   ");
    show_params(&d);
    IDirectSound3DBuffer_SetMaxDistance(q, 999, DS3D_DEFERRED);
    show("before the commit", q);
    e = sample_ears();
    e.vPosition = xyz(33, 0, 0);
    hr("all the listener's deferred", IDirectSound3DListener_SetAllParameters(l, &e, DS3D_DEFERRED));
    IDirectSound3DListener_SetPosition(l, 34, 0, 0, DS3D_IMMEDIATE);
    show_ears("position set at once", l);
    hr("commit", IDirectSound3DListener_CommitDeferredSettings(l));
    show("after the commit", q);
    show_ears("after the commit", l);
    hr("commit with nothing deferred", IDirectSound3DListener_CommitDeferredSettings(l));

    IDirectSound3DBuffer_SetPosition(q, 1, 1, 1, DS3D_DEFERRED);
    d = sample();
    IDirectSound3DBuffer_SetAllParameters(q, &d, DS3D_IMMEDIATE);
    show("all set at once over a deferred position", q);
    IDirectSound3DListener_CommitDeferredSettings(l);
    show("after the commit", q);
}

int main(void)
{
    IDirectSound8 *ds = NULL;
    IDirectSoundBuffer *primary, *second, *buffer, *copy = NULL, *back = NULL;
    IUnknown *a = NULL, *b = NULL;
    Buf3d *q = NULL, *q2 = NULL;
    Ears *l = NULL, *l2 = NULL;
    LONG pan = 77;
    HRESULT r;

    setvbuf(stdout, NULL, _IONBF, 0);
    r = DirectSoundCreate8(NULL, &ds, NULL);
    if (r == DSERR_NODRIVER) {
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: no sound device\n");
        return 0;
    }
    hr("DirectSoundCreate8", r);
    if (FAILED(r))
        return 1;
    hr("SetCooperativeLevel", IDirectSound8_SetCooperativeLevel(ds, GetDesktopWindow(), DSSCL_PRIORITY));

    creation(ds);

    printf("== Interfaces\n");
    hr("plain primary buffer", make(ds, DSBCAPS_PRIMARYBUFFER, 0, 0, NULL, &primary));
    interfaces("the plain primary buffer", primary);
    hr("3D primary buffer beside it", make(ds, DSBCAPS_PRIMARYBUFFER | DSBCAPS_CTRL3D, 0, 0, NULL, &second));
    printf("the same buffer: %d\n", second == primary);
    r = IDirectSoundBuffer_QueryInterface(second, &IID_IDirectSound3DListener, (void **)&l);
    hr("its listener", r);
    IDirectSoundBuffer_Release(second);
    printf("released: %lu\n", IDirectSoundBuffer_Release(primary));
    hr("3D primary buffer", make(ds, DSBCAPS_PRIMARYBUFFER | DSBCAPS_CTRL3D, 0, 0, NULL, &primary));
    interfaces("the 3D primary buffer", primary);
    hr("listener", IDirectSoundBuffer_QueryInterface(primary, &IID_IDirectSound3DListener, (void **)&l));
    interfaces("the listener", l);
    IDirectSoundBuffer_QueryInterface(primary, &IID_IUnknown, (void **)&a);
    IDirectSound3DListener_QueryInterface(l, &IID_IUnknown, (void **)&b);
    printf("one identity: %d\n", a == b);
    IUnknown_Release(a);
    IUnknown_Release(b);
    printf("primary released: %lu\n", IDirectSoundBuffer_Release(primary));
    show_ears("the defaults", l);

    hr("3D buffer", make(ds, DSBCAPS_CTRL3D | DSBCAPS_CTRLVOLUME, 1, 16, NULL, &buffer));
    interfaces("the buffer with 3D", buffer);
    hr("3D buffer", IDirectSoundBuffer_QueryInterface(buffer, &IID_IDirectSound3DBuffer, (void **)&q));
    interfaces("the 3D buffer", q);
    IDirectSoundBuffer_QueryInterface(buffer, &IID_IDirectSound3DBuffer, (void **)&q2);
    printf("asked again, the same: %d, references %lu\n", q2 == q, refs(q));
    IDirectSound3DBuffer_Release(q2);
    IDirectSoundBuffer_QueryInterface(buffer, &IID_IUnknown, (void **)&a);
    IDirectSound3DBuffer_QueryInterface(q, &IID_IUnknown, (void **)&b);
    IDirectSound3DBuffer_QueryInterface(q, &IID_IDirectSoundBuffer, (void **)&back);
    printf("one identity: %d, the buffer again: %d\n", a == b, back == buffer);
    IUnknown_Release(a);
    IUnknown_Release(b);
    IDirectSoundBuffer_Release(back);
    hr("QueryInterface to NULL", IDirectSound3DBuffer_QueryInterface(q, &IID_IDirectSound3DBuffer, NULL));
    show("the defaults", q);
    hr("SetPan", IDirectSoundBuffer_SetPan(buffer, 100));
    r = IDirectSoundBuffer_GetPan(buffer, &pan);
    printf("GetPan: %08lx %ld\n", (unsigned long)r, pan);

    floats(q, l);
    vectors(q, l);
    orientations(l);
    integers(q);
    all_at_once(q, l);
    deferred(q, l);

    printf("== What is kept\n");
    IDirectSound3DBuffer_SetPosition(q, 6, 6, 6, DS3D_DEFERRED);
    hr("DuplicateSoundBuffer", IDirectSound8_DuplicateSoundBuffer(ds, buffer, &copy));
    hr("its 3D buffer", IDirectSoundBuffer_QueryInterface(copy, &IID_IDirectSound3DBuffer, (void **)&q2));
    show("the copy", q2);
    IDirectSound3DListener_CommitDeferredSettings(l);
    show("the copy after a commit", q2);
    show("the original after it", q);
    printf("copy released: %lu\n", IDirectSoundBuffer_Release(copy));
    show("the copy, by its 3D interface alone", q2);
    printf("and that: %lu\n", IDirectSound3DBuffer_Release(q2));
    printf("buffer released: %lu\n", IDirectSoundBuffer_Release(buffer));
    show("the original, by its 3D interface alone", q);
    printf("and that: %lu\n", IDirectSound3DBuffer_Release(q));
    IDirectSound3DListener_SetPosition(l, 5, 5, 5, DS3D_IMMEDIATE);
    printf("listener released: %lu\n", IDirectSound3DListener_Release(l));
    hr("a new 3D primary buffer", make(ds, DSBCAPS_PRIMARYBUFFER | DSBCAPS_CTRL3D, 0, 0, NULL, &primary));
    hr("its listener", IDirectSoundBuffer_QueryInterface(primary, &IID_IDirectSound3DListener, (void **)&l2));
    show_ears("the listener", l2);
    printf("listener released: %lu\n", IDirectSound3DListener_Release(l2));
    printf("primary released: %lu\n", IDirectSoundBuffer_Release(primary));
    printf("DirectSound released: %lu\n", IDirectSound8_Release(ds));
    return 0;
}
