/* A device's property store: opening it, its interface, counting and
   reading by index and by key, errors, keys that are not there, and the
   properties every output has with their types: names, form factor, ids,
   the format of the shared mode.
   Not compared: the values themselves (they are the PC's), how many
   properties there are and in what order, properties only some drivers
   have, and opening for writing (nothing is ever written). */
// libs: ole32
#include "helpers/wasapi.h"
#include <propidl.h>

#define FILLED ((void *)(ULONG_PTR)0x55)
#define AUDIO_KEY(id) {{0x1DA5D803, 0xD492, 0x4EDD, {0x8C, 0x23, 0xE0, 0xC0, 0xFF, 0xEE, 0x7F, 0x0E}}, id}
#define DEVICE_KEY(id) {{0xA45C254E, 0xDF1C, 0x4EFD, {0x80, 0x20, 0x67, 0xD1, 0x46, 0xA8, 0x50, 0xE0}}, id}

static const PROPERTYKEY FriendlyName = DEVICE_KEY(14);
static const PROPERTYKEY DeviceDesc = DEVICE_KEY(2);
static const PROPERTYKEY EnumeratorName = DEVICE_KEY(24);
static const PROPERTYKEY InterfaceName = {{0x026E516E, 0xB814, 0x414B, {0x83, 0xCD, 0x85, 0x6D, 0x6F, 0xEF, 0x48, 0x22}}, 2};
static const PROPERTYKEY ContainerId = {{0x8C7ED206, 0x3F8A, 0x4827, {0xB3, 0xAB, 0xAE, 0x9E, 0x1F, 0xAE, 0xFC, 0x6C}}, 2};
static const PROPERTYKEY IconPath = {{0x259ABFFC, 0x50A7, 0x47CE, {0xAF, 0x08, 0x68, 0xC9, 0xA7, 0xD7, 0x33, 0x66}}, 12};
static const PROPERTYKEY FormFactor = AUDIO_KEY(0);
static const PROPERTYKEY Association = AUDIO_KEY(2);
static const PROPERTYKEY EndpointGuid = AUDIO_KEY(4);
static const PROPERTYKEY JackSubType = AUDIO_KEY(8);
static const PROPERTYKEY DeviceFormat = {{0xF19F064D, 0x082C, 0x4E27, {0xBC, 0x73, 0x68, 0x82, 0xA1, 0xBB, 0x8E, 0x4C}}, 0};
static const PROPERTYKEY Nothing = AUDIO_KEY(99);

static int same_key(const PROPERTYKEY *a, const PROPERTYKEY *b)
{
    return a->pid == b->pid && IsEqualGUID(&a->fmtid, &b->fmtid);
}

static void opening(void)
{
    static const DWORD modes[] = {STGM_READ, 3, STGM_SHARE_EXCLUSIVE, STGM_CREATE};
    HRESULT h;
    for (int i = 0; i < 4; i++) {
        void *q = FILLED;
        h = IMMDevice_OpenPropertyStore(was_dev, modes[i], (IPropertyStore **)&q);
        printf("OpenPropertyStore(%#lx): %s, %s\n", modes[i], hr(h), !q ? "null" : q == FILLED ? "untouched" : "set");
        if (h == S_OK)
            IUnknown_Release((IUnknown *)q);
    }
    h = IMMDevice_OpenPropertyStore(was_dev, STGM_READ, NULL);
    printf("OpenPropertyStore(null): %s\n", hr(h));
    h = IMMDevice_OpenPropertyStore(was_dev, 3, NULL);
    printf("OpenPropertyStore(3, null): %s\n", hr(h));
}

static void interfaces(IPropertyStore *store)
{
    static const struct { const char *name; const GUID *iid; } all[] = {
        {"IUnknown", &ID_IUnknown}, {"IPropertyStore", &ID_IPropertyStore}, {"IMMDevice", &ID_IMMDevice}};
    for (int i = 0; i < 3; i++) {
        void *q = FILLED;
        HRESULT h = IPropertyStore_QueryInterface(store, all[i].iid, &q);
        printf("store as %s: %s, %s\n", all[i].name, hr(h), q ? "set" : "null");
        if (h == S_OK)
            IUnknown_Release((IUnknown *)q);
    }
}

static void by_index(IPropertyStore *store)
{
    DWORD n = 0;
    HRESULT h = IPropertyStore_GetCount(store, &n);
    printf("GetCount: %s, some: %d\n", hr(h), n > 0);
    h = IPropertyStore_GetCount(store, NULL);
    printf("GetCount(null): %s\n", hr(h));
    PROPERTYKEY key;
    DWORD read = 0, names = 0;
    for (DWORD i = 0; i < n; i++) {
        PROPVARIANT v;
        memset(&v, 0, sizeof v);
        if (IPropertyStore_GetAt(store, i, &key) != S_OK)
            continue;
        names += same_key(&key, &FriendlyName);
        read += IPropertyStore_GetValue(store, &key, &v) == S_OK && v.vt != VT_EMPTY;
        PropVariantClear(&v);
    }
    printf("all have a value: %d, the name listed once: %d\n", read == n, names == 1);
    memset(&key, 0x55, sizeof key);
    h = IPropertyStore_GetAt(store, n, &key);
    printf("GetAt(count): %s, key untouched: %d\n", hr(h), key.pid == 0x55555555);
    h = IPropertyStore_GetAt(store, 0, NULL);
    printf("GetAt(0, null): %s\n", hr(h));
    h = IPropertyStore_GetAt(store, n, NULL);
    printf("GetAt(count, null): %s\n", hr(h));
}

static HRESULT value(IPropertyStore *store, const PROPERTYKEY *key, PROPVARIANT *v)
{
    memset(v, 0x55, sizeof *v);
    return IPropertyStore_GetValue(store, key, v);
}

/* A property that is a string; "" if it is not. */
static void text(IPropertyStore *store, const char *name, const PROPERTYKEY *key, WCHAR out[256])
{
    PROPVARIANT v;
    HRESULT h = value(store, key, &v);
    out[0] = 0;
    if (h == S_OK && v.vt == VT_LPWSTR && wcslen(v.pwszVal) < 256)
        wcscpy(out, v.pwszVal);
    printf("%s: %s, type %u, not empty: %d\n", name, hr(h), v.vt, out[0] != 0);
    PropVariantClear(&v);
}

static void by_key(IPropertyStore *store)
{
    WCHAR friendly[256], desc[256], from[256], other[256], both[520];
    text(store, "FriendlyName", &FriendlyName, friendly);
    text(store, "DeviceDesc", &DeviceDesc, desc);
    text(store, "DeviceInterface_FriendlyName", &InterfaceName, from);
    wcscpy(both, desc);
    wcscat(both, L" (");
    wcscat(both, from);
    wcscat(both, L")");
    printf("the name is made of the other two: %d\n", !wcscmp(friendly, both));
    text(store, "EnumeratorName", &EnumeratorName, other);
    text(store, "DeviceClass_IconPath", &IconPath, other);
    text(store, "AudioEndpoint_Association", &Association, other);
    text(store, "AudioEndpoint_JackSubType", &JackSubType, other);
    printf("a GUID in braces: %d\n", wcslen(other) == 38 && other[0] == '{' && other[37] == '}');
    text(store, "AudioEndpoint_GUID", &EndpointGuid, other);
    LPWSTR id = NULL;
    IMMDevice_GetId(was_dev, &id);
    printf("the end of the id, in capitals: %d, else the same: %d\n", !wcspbrk(other, L"abcdef"),
           id && wcslen(id) > 17 && !_wcsicmp(id + 17, other));
    CoTaskMemFree(id);

    PROPVARIANT v;
    HRESULT h = value(store, &FormFactor, &v);
    printf("AudioEndpoint_FormFactor: %s, type %u, known: %d\n", hr(h), v.vt, v.ulVal <= 10);
    h = value(store, &ContainerId, &v);
    printf("ContainerId: %s, type %u\n", hr(h), v.vt);
    PropVariantClear(&v);

    h = value(store, &DeviceFormat, &v);
    printf("AudioEngine_DeviceFormat: %s, type %u\n", hr(h), v.vt);
    IAudioClient *client = was_client();
    WAVEFORMATEX *mix = NULL;
    if (client)
        IAudioClient_GetMixFormat(client, &mix);
    if (h == S_OK && v.vt == VT_BLOB && v.blob.cbSize >= sizeof(WAVEFORMATEX) && mix) {
        WAVEFORMATEX w;
        memcpy(&w, v.blob.pBlobData, sizeof w);
        printf("a whole format: %d, consistent: %d, integers: %d, at the mix's rate: %d\n",
               v.blob.cbSize == sizeof w + w.cbSize,
               w.nBlockAlign == w.nChannels * w.wBitsPerSample / 8 && w.nAvgBytesPerSec == w.nSamplesPerSec * w.nBlockAlign,
               w.wFormatTag == WAVE_FORMAT_PCM ||
                   (w.wFormatTag == WAVE_FORMAT_EXTENSIBLE && w.cbSize == 22 && !memcmp(v.blob.pBlobData + 24, &SUB_PCM, 16)),
               w.nSamplesPerSec == mix->nSamplesPerSec);
    }
    PropVariantClear(&v);
    CoTaskMemFree(mix);
    if (client)
        IAudioClient_Release(client);

    h = value(store, &Nothing, &v);
    printf("a key that is not there: %s, type %u\n", hr(h), v.vt);
    h = IPropertyStore_GetValue(store, &FriendlyName, NULL);
    printf("GetValue(null): %s\n", hr(h));
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    CoInitializeEx(NULL, COINIT_MULTITHREADED);
    if (!was_open())
        return 1;
    opening();
    IPropertyStore *store = NULL;
    HRESULT h = IMMDevice_OpenPropertyStore(was_dev, STGM_READ, &store);
    if (h != S_OK) {
        printf("no store: %s\n", hr(h));
        return 1;
    }
    interfaces(store);
    by_index(store);
    by_key(store);

    /* Values are copies, and the store lives without its device. */
    PROPVARIANT a, b;
    value(store, &FriendlyName, &a);
    value(store, &FriendlyName, &b);
    printf("each reading its own copy: %d\n", a.pwszVal != b.pwszVal && !wcscmp(a.pwszVal, b.pwszVal));
    PropVariantClear(&a);
    printf("cleared: type %u\n", a.vt);
    IMMDevice_Release(was_dev);
    IMMDeviceEnumerator_Release(was_enum);
    h = value(store, &FriendlyName, &a);
    printf("after the device: %s, same name: %d\n", hr(h), h == S_OK && !wcscmp(a.pwszVal, b.pwszVal));
    PropVariantClear(&a);
    PropVariantClear(&b);
    IPropertyStore_Release(store);
    CoUninitialize();
    return 0;
}
