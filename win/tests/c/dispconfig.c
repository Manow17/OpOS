/* The display configuration: GetDisplayConfigBufferSizes,
   QueryDisplayConfig and DisplayConfigGetDeviceInfo for one screen: the
   flags they take, the errors, how paths and modes refer to each other, and
   how they agree with GetSystemMetrics and EnumDisplaySettings. Queries
   only. The host must have one screen; its timing, its connection and its
   names are not printed. */
// libs: user32
// toolchains: mt md
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <stdio.h>
#include <string.h>

static DISPLAYCONFIG_PATH_INFO path[8];
static DISPLAYCONFIG_MODE_INFO mode[24];

static void show(UINT32 n)
{
    UINT32 i;
    for (i = 0; i < n; i++) {
        DISPLAYCONFIG_MODE_INFO *m = &mode[i];
        int source = m->id == path[0].sourceInfo.id, target = m->id == path[0].targetInfo.id;
        if (m->infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE) {
            DISPLAYCONFIG_SOURCE_MODE *s = &m->sourceMode;
            printf("  %u: source %d, the screen's size %d, format %d, at %ld %ld\n", i, source, (int)s->width == GetSystemMetrics(SM_CXSCREEN) && (int)s->height == GetSystemMetrics(SM_CYSCREEN), s->pixelFormat, s->position.x, s->position.y);
        } else if (m->infoType == DISPLAYCONFIG_MODE_INFO_TYPE_TARGET) {
            DISPLAYCONFIG_VIDEO_SIGNAL_INFO *v = &m->targetMode.targetVideoSignalInfo;
            DISPLAYCONFIG_RATIONAL *r = &path[0].targetInfo.refreshRate;
            printf("  %u: target %d, total at least active %d, the path's rate %d, progressive %d\n", i, target, v->totalSize.cx >= v->activeSize.cx && v->totalSize.cy >= v->activeSize.cy,
                   v->vSyncFreq.Numerator == r->Numerator && v->vSyncFreq.Denominator == r->Denominator, v->scanLineOrdering == 1);
        } else {
            DISPLAYCONFIG_DESKTOP_IMAGE_INFO *d = &m->desktopImageInfo;
            printf("  %u: kind %d, target %d, the screen's size %d, region %d, clip %d\n", i, m->infoType, target, d->PathSourceSize.x == GetSystemMetrics(SM_CXSCREEN), d->DesktopImageRegion.right == d->PathSourceSize.x, d->DesktopImageClip.bottom == d->PathSourceSize.y);
        }
    }
}

static LONG info(void *p, DISPLAYCONFIG_DEVICE_INFO_TYPE type, UINT32 size, int source)
{
    DISPLAYCONFIG_DEVICE_INFO_HEADER *h = p;
    h->type = type;
    h->size = size;
    h->adapterId = path[0].sourceInfo.adapterId;
    h->id = source ? path[0].sourceInfo.id : path[0].targetInfo.id;
    return DisplayConfigGetDeviceInfo(h);
}

int main(void)
{
    static const UINT32 flags[] = {0, 2, 3, 4, 5, 8, 0x10, 0x12, 0x42, 0x80};
    UINT32 np, nm, i;
    LONG r;
    DISPLAYCONFIG_TOPOLOGY_ID top;
    DEVMODEW dm;

    setvbuf(stdout, NULL, _IONBF, 0);
    for (i = 0; i < sizeof flags / sizeof *flags; i++) {
        np = nm = 99;
        r = GetDisplayConfigBufferSizes(flags[i], &np, &nm);
        printf("sizes, flags %x: %ld, %u paths, %u modes\n", flags[i], r, np, nm);
    }
    printf("nowhere: %ld %ld\n", GetDisplayConfigBufferSizes(2, NULL, &nm), GetDisplayConfigBufferSizes(2, &np, NULL));

    np = 8, nm = 24;
    r = QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &np, path, &nm, mode, NULL);
    printf("active: %ld, %u paths, %u modes\n", r, np, nm);
    printf("  flags %x; source mode %u, status %x; target mode %u, status %x, rotation %d, scaling %d, there %d\n", path[0].flags, path[0].sourceInfo.modeInfoIdx, path[0].sourceInfo.statusFlags,
           path[0].targetInfo.modeInfoIdx, path[0].targetInfo.statusFlags, path[0].targetInfo.rotation, path[0].targetInfo.scaling, path[0].targetInfo.targetAvailable);
    show(nm);
    dm.dmSize = sizeof dm;
    EnumDisplaySettingsW(NULL, ENUM_CURRENT_SETTINGS, &dm);
    i = path[0].targetInfo.refreshRate.Numerator / path[0].targetInfo.refreshRate.Denominator;
    printf("  EnumDisplaySettings has its rate: %d\n", dm.dmDisplayFrequency >= i && dm.dmDisplayFrequency <= i + 1);

    np = 8, nm = 24;
    r = QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS | QDC_VIRTUAL_MODE_AWARE, &np, path, &nm, mode, NULL);
    printf("with virtual modes: %ld, %u paths, %u modes\n", r, np, nm);
    printf("  flags %x; source group %u, mode %u; target desktop %u, mode %u\n", path[0].flags, path[0].sourceInfo.cloneGroupId, path[0].sourceInfo.sourceModeInfoIdx, path[0].targetInfo.desktopModeInfoIdx, path[0].targetInfo.targetModeInfoIdx);
    show(nm);

    np = 8, nm = 24;
    printf("active with a topology: %ld\n", QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &np, path, &nm, mode, &top));
    r = QueryDisplayConfig(QDC_DATABASE_CURRENT, &np, path, &nm, mode, &top);
    printf("the database's: %ld, topology %d\n", r, top);
    printf("  without one: %ld\n", QueryDisplayConfig(QDC_DATABASE_CURRENT, &np, path, &nm, mode, NULL));
    np = nm = 0;
    r = QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &np, path, &nm, mode, NULL);
    printf("no room: %ld, %u %u\n", r, np, nm);
    np = nm = 1;
    r = QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &np, path, &nm, mode, NULL);
    printf("too little: %ld, %u %u\n", r, np, nm);
    np = 8, nm = 24;
    printf("no paths: %ld\n", QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &np, NULL, &nm, mode, NULL));
    printf("wrong flags: %ld\n", QueryDisplayConfig(7, &np, path, &nm, mode, NULL));

    np = 8, nm = 24;
    QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &np, path, &nm, mode, NULL);
    {
        DISPLAYCONFIG_SOURCE_DEVICE_NAME s;
        DISPLAYCONFIG_TARGET_DEVICE_NAME t;
        DISPLAYCONFIG_TARGET_PREFERRED_MODE p;
        DISPLAYCONFIG_ADAPTER_NAME a;
        DISPLAYCONFIG_TARGET_BASE_TYPE b;
        DISPLAYCONFIG_SDR_WHITE_LEVEL w;
        r = info(&s, DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, sizeof s, 1);
        printf("source: %ld %ls\n", r, s.viewGdiDeviceName);
        memset(&t, 0xCC, sizeof t);
        r = info(&t, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME, sizeof t, 0);
        printf("target: %ld, the path's technology %d, a device path %d\n", r, t.outputTechnology == path[0].targetInfo.outputTechnology, !wcsncmp(t.monitorDevicePath, L"\\\\?\\DISPLAY#", 12));
        r = info(&p, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_PREFERRED_MODE, sizeof p, 0);
        printf("preferred: %ld, its own size %d\n", r, p.width == p.targetMode.targetVideoSignalInfo.activeSize.cx && p.height > 0);
        r = info(&a, DISPLAYCONFIG_DEVICE_INFO_GET_ADAPTER_NAME, sizeof a, 0);
        printf("adapter: %ld, a device path %d\n", r, !wcsncmp(a.adapterDevicePath, L"\\\\?\\", 4));
        r = info(&b, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_BASE_TYPE, sizeof b, 0);
        printf("base type: %ld, the same %d\n", r, b.baseOutputTechnology == path[0].targetInfo.outputTechnology);
        r = info(&w, DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL, sizeof w, 0);
        printf("white: %ld, some %d\n", r, w.SDRWhiteLevel >= 1000);
        printf("too small: %ld\n", info(&s, DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, 20, 1));
        info(&s, DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, sizeof s, 1);
        s.header.id = 77;
        printf("no such source: %ld\n", DisplayConfigGetDeviceInfo(&s.header));
        s.header.adapterId.LowPart ^= 0x5A5A5A5A;
        printf("no such adapter: %ld\n", DisplayConfigGetDeviceInfo(&s.header));
        s.header.type = (DISPLAYCONFIG_DEVICE_INFO_TYPE)99;
        printf("no such question: %ld\n", DisplayConfigGetDeviceInfo(&s.header));
    }
    return 0;
}
