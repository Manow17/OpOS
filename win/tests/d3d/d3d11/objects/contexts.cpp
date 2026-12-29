// Direct3D 11: context states: which a device makes, and what they are.
// (What a context does with one: below draws/.)
// waits: 114
// Not here: no list but a count, which WARP does not live through.
#include "grid.h"
#include <d3d10_1.h>
#include <d3d11_4.h>

static const D3D_FEATURE_LEVEL ALL[] = {D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_9_3, D3D_FEATURE_LEVEL_9_2, D3D_FEATURE_LEVEL_9_1};

static void state(const char *what, ID3D11Device1 *device, UINT flags, const D3D_FEATURE_LEVEL *levels, UINT count, const IID &as, UINT sdk = D3D11_SDK_VERSION) {
    ID3DDeviceContextState *out = (ID3DDeviceContextState *)1;
    D3D_FEATURE_LEVEL level = (D3D_FEATURE_LEVEL)1;
    const HRESULT code = device->CreateDeviceContextState(flags, levels, count, sdk, as, &level, &out);
    say("%s: %08lx level %x state %s", what, code, level, !out ? "none" : out == (ID3DDeviceContextState *)1 ? "untouched" : "made");
    if (SUCCEEDED(code) && out && out != (ID3DDeviceContextState *)1) out->Release();
}

struct Name { const char *text; const IID *iid; };
#define N(type) {#type, &__uuidof(type)}

static void with(D3D_FEATURE_LEVEL own, UINT made) {
    ID3D11Device *old = nullptr;
    ID3D11Device1 *device = nullptr;
    if (FAILED(D3D11CreateDevice(nullptr, D3D_DRIVER_TYPE_WARP, nullptr, made, &own, 1, D3D11_SDK_VERSION, &old, nullptr, nullptr))) return;
    old->QueryInterface(&device);
    say("== a device of %x, flags %x", own, made);
    char text[64];
    for (const D3D_FEATURE_LEVEL &level : ALL) {
        sprintf_s(text, "level %x", level);
        state(text, device, made, &level, 1, __uuidof(ID3D11Device));
        sprintf_s(text, "level %x as 10", level);
        state(text, device, made, &level, 1, __uuidof(ID3D10Device));
        sprintf_s(text, "level %x as 10.1", level);
        state(text, device, made, &level, 1, __uuidof(ID3D10Device1));
    }
    state("all levels", device, made, ALL, 7, __uuidof(ID3D11Device1));
    state("no list", device, made, nullptr, 0, __uuidof(ID3D11Device1));
    for (UINT flags = 0; flags < 4; flags++) {
        sprintf_s(text, "flags %x", flags);
        state(text, device, flags, ALL, 7, __uuidof(ID3D11Device1));
    }
    device->Release(), old->Release();
}

int main() {
    with(D3D_FEATURE_LEVEL_11_1, 0);
    with(D3D_FEATURE_LEVEL_9_1, 0); // asks the same of a state as the best
    with(D3D_FEATURE_LEVEL_11_0, D3D11_CREATE_DEVICE_SINGLETHREADED);

    ID3D11Device *old = nullptr;
    ID3D11Device1 *device = nullptr;
    D3D11CreateDevice(nullptr, D3D_DRIVER_TYPE_WARP, nullptr, 0, ALL, 7, D3D11_SDK_VERSION, &old, nullptr, nullptr);
    old->QueryInterface(&device);
    say("== lists");
    const D3D_FEATURE_LEVEL up[] = {D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_11_0}, high[] = {D3D_FEATURE_LEVEL_12_2, D3D_FEATURE_LEVEL_11_0}, strange[] = {(D3D_FEATURE_LEVEL)0xa800, D3D_FEATURE_LEVEL_11_0}, late[] = {D3D_FEATURE_LEVEL_11_0, (D3D_FEATURE_LEVEL)0xa800};
    state("10_0, then 11_0", device, 0, up, 2, __uuidof(ID3D11Device));
    state("12_2 alone", device, 0, high, 1, __uuidof(ID3D11Device));
    state("12_2, then 11_0", device, 0, high, 2, __uuidof(ID3D11Device));
    state("a level there is not, then 11_0", device, 0, strange, 2, __uuidof(ID3D11Device));
    state("11_0, then one there is not", device, 0, late, 2, __uuidof(ID3D11Device));
    state("an empty list", device, 0, ALL, 0, __uuidof(ID3D11Device));
    state("all levels as 10", device, 0, ALL, 7, __uuidof(ID3D10Device));
    state("11_0, then one there is not, as 10", device, 0, late, 2, __uuidof(ID3D10Device));
    state("sdk 6", device, 0, ALL, 7, __uuidof(ID3D11Device), 6);
    state("sdk 8", device, 0, ALL, 7, __uuidof(ID3D11Device), 8);
    for (UINT flag = 4; flag; flag <<= 1) {
        char text[32];
        sprintf_s(text, "flag %x", flag);
        state(text, device, flag, ALL, 7, __uuidof(ID3D11Device));
    }

    say("== the interfaces");
    const Name names[] = {N(ID3D11Device), N(ID3D11Device1), N(ID3D11Device2), N(ID3D11Device3), N(ID3D11Device4), N(ID3D11Device5), N(ID3D10Device), N(ID3D10Device1), N(IUnknown), N(IDXGIDevice), N(ID3D11DeviceContext), N(ID3D11DeviceContext1), N(ID3D10Multithread), N(ID3D11Buffer)};
    for (const Name &n : names) state(n.text, device, 0, ALL, 7, *n.iid);

    say("== places");
    D3D_FEATURE_LEVEL level = (D3D_FEATURE_LEVEL)1;
    ID3DDeviceContextState *one = nullptr, *two = nullptr;
    result("no place for the level", device->CreateDeviceContextState(0, ALL, 7, D3D11_SDK_VERSION, __uuidof(ID3D11Device), nullptr, &one));
    result("no place for the state", device->CreateDeviceContextState(0, ALL, 7, D3D11_SDK_VERSION, __uuidof(ID3D11Device), &level, nullptr));
    say("level %x", level);
    result("no place at all", device->CreateDeviceContextState(0, ALL, 7, D3D11_SDK_VERSION, __uuidof(ID3D11Device), nullptr, nullptr));
    result("no place, and a wrong level", device->CreateDeviceContextState(0, strange, 2, D3D11_SDK_VERSION, __uuidof(ID3D11Device), &level, nullptr));
    say("level %x", level);

    say("== the object");
    result("a second one", device->CreateDeviceContextState(0, ALL, 7, D3D11_SDK_VERSION, __uuidof(ID3D11Device), nullptr, &two));
    say("the same: %d", one == two);
    if (two) say("left %lu", two->Release());
    if (one) {
        const Name faces[] = {N(IUnknown), N(ID3D11DeviceChild), N(ID3DDeviceContextState), N(ID3D11DeviceContext), N(ID3D10DeviceChild), N(ID3D11Device)};
        for (const Name &n : faces) {
            IUnknown *out = (IUnknown *)1;
            const HRESULT code = one->QueryInterface(*n.iid, (void **)&out);
            say("as %s: %08lx %d", n.text, code, !!out);
            if (SUCCEEDED(code) && out) out->Release();
        }
        ID3D11Device *whose = nullptr;
        one->GetDevice(&whose);
        say("its device: %d", whose == old);
        if (whose) whose->Release();
        const UINT kept = 7;
        UINT size = 4, back = 0;
        result("private data", one->SetPrivateData(__uuidof(ID3D11Device), 4, &kept));
        result("and back", one->GetPrivateData(__uuidof(ID3D11Device), &size, &back));
        say("%u of %u bytes", back, size);
        device->AddRef();
        const ULONG with = device->Release();
        const ULONG left = one->Release();
        device->AddRef();
        say("left %lu, of the device %ld", left, (long)(device->Release() - with));
    }
    device->Release();
    say("the device: %lu", old->Release());
}
