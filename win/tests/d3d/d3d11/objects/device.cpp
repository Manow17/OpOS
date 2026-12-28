// Direct3D 11: making devices, what they answer to, their counts and settings.
// waits: 114
#include "grid.h"
#include <d3d11on12.h>

static void create(const char *what, IDXGIAdapter *adapter, D3D_DRIVER_TYPE driver, HMODULE software, UINT flags, const D3D_FEATURE_LEVEL *levels, UINT count, UINT sdk = D3D11_SDK_VERSION) {
    ID3D11Device *device = (ID3D11Device *)1;
    ID3D11DeviceContext *context = (ID3D11DeviceContext *)1;
    D3D_FEATURE_LEVEL level = (D3D_FEATURE_LEVEL)1;
    const HRESULT code = D3D11CreateDevice(adapter, driver, software, flags, levels, count, sdk, &device, &level, &context);
    const bool made = SUCCEEDED(code) && device;
    say("%s: %08lx level %x device %d context %d flags %x", what, code, level, !!device, !!context, made ? device->GetCreationFlags() : 0);
    if (made) device->Release(), context->Release();
}

static ULONG count(IUnknown *object) {
    object->AddRef();
    return object->Release();
}

struct Name { const char *text; const IID *iid; };
#define N(type) {#type, &__uuidof(type)}

static void ask(const char *who, IUnknown *object, std::initializer_list<Name> names) {
    for (const Name &n : names) {
        IUnknown *out = (IUnknown *)1;
        const HRESULT code = object->QueryInterface(*n.iid, (void **)&out);
        say("%s as %s: %08lx %d", who, n.text, code, !!out);
        if (SUCCEEDED(code) && out) out->Release();
    }
}

int main() {
    // Not here: 12_0 and 12_1, which WARP has, and what a real card would answer.
    const D3D_FEATURE_LEVEL all[] = {D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_9_3, D3D_FEATURE_LEVEL_9_2, D3D_FEATURE_LEVEL_9_1};
    const D3D_DRIVER_TYPE WARP = D3D_DRIVER_TYPE_WARP;
    for (UINT i = 0; i < 7; i++) {
        char text[32];
        sprintf_s(text, "level %x alone", all[i]);
        create(text, nullptr, WARP, nullptr, 0, all + i, 1);
        sprintf_s(text, "list from %x", all[i]);
        create(text, nullptr, WARP, nullptr, 0, all + i, 7 - i);
    }
    const D3D_FEATURE_LEVEL up[] = {D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_11_0}, best[] = {D3D_FEATURE_LEVEL_12_2, D3D_FEATURE_LEVEL_11_1}, strange[] = {(D3D_FEATURE_LEVEL)0xa800}, core[] = {(D3D_FEATURE_LEVEL)0x1000}, late[] = {D3D_FEATURE_LEVEL_11_0, (D3D_FEATURE_LEVEL)0xa800};
    create("10_0, then 11_0", nullptr, WARP, nullptr, 0, up, 2);
    create("no list", nullptr, WARP, nullptr, 0, nullptr, 0);
    create("no list, but a count", nullptr, WARP, nullptr, 0, nullptr, 3);
    create("an empty list", nullptr, WARP, nullptr, 0, all, 0);
    create("12_2 alone", nullptr, WARP, nullptr, 0, best, 1);
    create("12_2, then 11_1", nullptr, WARP, nullptr, 0, best, 2);
    create("a level there is not", nullptr, WARP, nullptr, 0, strange, 1);
    create("1_0 core", nullptr, WARP, nullptr, 0, core, 1);
    create("one there is not behind one there is", nullptr, WARP, nullptr, 0, late, 2);
    create("sdk 6", nullptr, WARP, nullptr, 0, all, 7, 6);
    create("sdk 8", nullptr, WARP, nullptr, 0, all, 7, 8);
    create("reference", nullptr, D3D_DRIVER_TYPE_REFERENCE, nullptr, 0, all, 7);
    create("null", nullptr, D3D_DRIVER_TYPE_NULL, nullptr, 0, all, 7);
    create("a module for WARP", nullptr, WARP, GetModuleHandleW(nullptr), 0, all, 7);
    for (UINT flag = 1; flag; flag <<= 1) {
        if (flag == D3D11_CREATE_DEVICE_DEBUG) continue; // only where the SDK's layers are installed
        char text[32];
        sprintf_s(text, "flag %x", flag);
        create(text, nullptr, WARP, nullptr, flag, all, 7);
    }
    result("nothing asked for", D3D11CreateDevice(nullptr, WARP, nullptr, 0, all, 7, D3D11_SDK_VERSION, nullptr, nullptr, nullptr));
    D3D_FEATURE_LEVEL level = {};
    result("only the level asked for", D3D11CreateDevice(nullptr, WARP, nullptr, 0, all, 7, D3D11_SDK_VERSION, nullptr, &level, nullptr));
    say("level %x", level);

    // With a chain, but no window for it.
    for (int kind = 0; kind < 4; kind++) {
        DXGI_SWAP_CHAIN_DESC desc = {};
        desc.BufferDesc.Width = desc.BufferDesc.Height = 16, desc.BufferDesc.Format = DXGI_FORMAT_R8G8B8A8_UNORM;
        desc.SampleDesc.Count = 1, desc.BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT, desc.BufferCount = 1, desc.Windowed = TRUE;
        IDXGISwapChain *chain = (IDXGISwapChain *)1;
        ID3D11Device *device = (ID3D11Device *)1;
        ID3D11DeviceContext *context = (ID3D11DeviceContext *)1;
        level = (D3D_FEATURE_LEVEL)1;
        const HRESULT code = D3D11CreateDeviceAndSwapChain(nullptr, WARP, nullptr, 0, all, 7, D3D11_SDK_VERSION, kind & 1 ? &desc : nullptr, kind & 2 ? &chain : nullptr, &device, &level, &context);
        say("chain %d: %08lx level %x device %d context %d chain %d", kind, code, level, !!device, !!context, chain == (void *)1 ? 1 : chain ? 2 : 0);
        if (SUCCEEDED(code)) grid::drop(device), grid::drop(context);
    }

    // The adapter of a device, and a device of an adapter.
    ID3D11DeviceContext *context = nullptr;
    ID3D11Device *device = judge::eleven(&context);
    say("counts: device %lu context %lu", count(device), count(context));
    ID3D11DeviceContext *same = nullptr;
    device->GetImmediateContext(&same);
    say("the same context %d, counts: device %lu context %lu", same == context, count(device), count(context));
    same->Release();
    {
        IDXGIDevice *dxgi = nullptr;
        IDXGIAdapter *adapter = nullptr, *parent = nullptr;
        need("IDXGIDevice", device->QueryInterface(&dxgi));
        result("GetAdapter", dxgi->GetAdapter(&adapter));
        result("GetParent", dxgi->GetParent(IID_PPV_ARGS(&parent)));
        say("the same adapter %d", adapter == parent);
        IDXGIFactory *factory = nullptr;
        result("GetParent as a factory", dxgi->GetParent(IID_PPV_ARGS(&factory)));
        grid::drop(factory);
        create("its adapter", adapter, D3D_DRIVER_TYPE_UNKNOWN, nullptr, 0, all, 7);
        create("its adapter as WARP", adapter, WARP, nullptr, 0, all, 7);
        create("its adapter as the null device", adapter, D3D_DRIVER_TYPE_NULL, nullptr, 0, all, 7);
        create("its adapter, no list", adapter, D3D_DRIVER_TYPE_UNKNOWN, nullptr, 0, nullptr, 0);
        create("its adapter and a module", adapter, D3D_DRIVER_TYPE_UNKNOWN, GetModuleHandleW(nullptr), 0, all, 7);
        INT priority = 5;
        result("GetGPUThreadPriority", dxgi->GetGPUThreadPriority(&priority));
        say("priority %d", priority);
        for (INT p : {-8, -7, 7, 8}) say("set to %d: %08lx", p, dxgi->SetGPUThreadPriority(p)), dxgi->GetGPUThreadPriority(&priority), say("now %d", priority);
        IDXGIDevice1 *one = nullptr;
        need("IDXGIDevice1", dxgi->QueryInterface(&one));
        UINT latency = 0;
        for (UINT n : {99u, 1u, 16u, 17u, 0u}) {
            if (n != 99) say("latency %u: %08lx", n, one->SetMaximumFrameLatency(n));
            one->GetMaximumFrameLatency(&latency), say("now %u", latency);
        }
        result("latency to nowhere", one->GetMaximumFrameLatency(nullptr));
        result("priority to nowhere", dxgi->GetGPUThreadPriority(nullptr));
        result("adapter to nowhere", dxgi->GetAdapter(nullptr));
        one->Release(), adapter->Release(), parent->Release(), dxgi->Release();
    }

    // Who answers to what.
    ask("device", device, {N(IUnknown), N(ID3D11Device), N(ID3D11Device1), N(ID3D11Device2), N(ID3D11Device3), N(ID3D11Device4), N(ID3D11Device5), N(ID3D11Multithread), N(ID3D11On12Device), N(IDXGIObject), N(IDXGIDevice), N(IDXGIDevice1), N(IDXGIDevice2), N(IDXGIDevice3), N(IDXGIDevice4), N(ID3D11Debug), N(ID3D11InfoQueue), N(ID3D11DeviceContext), N(ID3D11DeviceChild)});
    ask("context", context, {N(IUnknown), N(ID3D11DeviceChild), N(ID3D11DeviceContext), N(ID3D11DeviceContext1), N(ID3D11DeviceContext2), N(ID3D11DeviceContext3), N(ID3D11DeviceContext4), N(ID3D11Multithread), N(ID3DUserDefinedAnnotation), N(ID3D11Device)});
    IUnknown *a = nullptr, *b = nullptr;
    ID3D11Device5 *fifth = nullptr;
    device->QueryInterface(&fifth), fifth->QueryInterface(&a), device->QueryInterface(&b);
    say("one identity %d", a == b);
    fifth->Release(), a->Release(), b->Release();

    // Deferred contexts.
    ID3D11DeviceContext *deferred = nullptr;
    result("a deferred context", device->CreateDeferredContext(0, &deferred));
    say("type %d flags %u, the immediate one's %d %u; device's count %lu", deferred->GetType(), deferred->GetContextFlags(), context->GetType(), context->GetContextFlags(), count(device));
    deferred->Release();
    deferred = (ID3D11DeviceContext *)1;
    result("with flags", device->CreateDeferredContext(1, &deferred));
    say("the place for it %d", !!deferred);
    result("to nowhere", device->CreateDeferredContext(0, nullptr));

    // The multithread protection is off, and one for both.
    ID3D11Multithread *guard = nullptr, *other = nullptr;
    device->QueryInterface(&guard), context->QueryInterface(&other);
    say("protected %d", guard->GetMultithreadProtected());
    say("before %d", guard->SetMultithreadProtected(TRUE));
    say("the context's %d", other->GetMultithreadProtected());
    say("before %d", other->SetMultithreadProtected(FALSE)), say("now %d", guard->GetMultithreadProtected());
    guard->Release(), other->Release();

    say("exceptions %u", device->GetExceptionMode());
    for (UINT mode : {1u, 2u, 3u, 0u}) say("mode %u: %08lx", mode, device->SetExceptionMode(mode)), say("now %u", device->GetExceptionMode());
    result("GetDeviceRemovedReason", device->GetDeviceRemovedReason());
    D3D11_COUNTER_INFO counters;
    memset(&counters, 0xff, sizeof counters);
    device->CheckCounterInfo(&counters);
    say("counters %u %u %u", counters.LastDeviceDependentCounter, counters.NumSimultaneousCounters, counters.NumDetectableParallelUnits);
    for (int kind : {-1, 0, 1, 0x40000000}) {
        const D3D11_COUNTER_DESC desc = {(D3D11_COUNTER)kind};
        ID3D11Counter *counter = (ID3D11Counter *)1;
        const HRESULT code = device->CreateCounter(&desc, &counter);
        say("counter %x: %08lx %d", kind, code, !!counter);
    }

    // The last count of the program ends the device, whichever came last.
    const ULONG left = device->Release();
    say("the context still has it %d", left > 0);
    device = nullptr;
    context->GetDevice(&device);
    say("and gives it %d", !!device);
    device->Release();
    say("the end %lu", context->Release());
}
