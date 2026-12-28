// Factories and WARP's adapter: every answer to right and wrong questions.
// waits: 113
#include "chains.h"

const GUID NAME = {1, 2, 3, {4}};

#define ANSWERS(object, Interface)                                                       \
    {                                                                                    \
        IUnknown *face = nullptr;                                                        \
        result("  as " #Interface, (object)->QueryInterface(__uuidof(Interface), (void **)&face)); \
        drop(face);                                                                      \
    }

static void made() {
    say("-- factories");
    IUnknown *out = (IUnknown *)1;
    result("no place", CreateDXGIFactory1(__uuidof(IDXGIFactory), nullptr));
    result("not a factory", CreateDXGIFactory1(__uuidof(IDXGIAdapter), (void **)&out));
    say("left there: %d", out != nullptr);
    IDXGIFactory *first = nullptr;
    need("CreateDXGIFactory", CreateDXGIFactory(IID_PPV_ARGS(&first)));
    ANSWERS(first, IDXGIFactory1);
    ANSWERS(first, IDXGIFactory2);
    ANSWERS(first, IDXGIFactory7);
    drop(first);
    for (UINT flags : {0u, 1u, 2u, 0x80000000u}) {
        IDXGIFactory3 *third = nullptr;
        need("CreateDXGIFactory2", CreateDXGIFactory2(flags, IID_PPV_ARGS(&third)));
        say("flags %x: %x", flags, third->GetCreationFlags());
        drop(third);
    }
    IUnknown *parent = (IUnknown *)1;
    result("a factory's parent", factory()->GetParent(IID_PPV_ARGS(&parent)));
    say("left there: %d; current: %d; stereo: %d", parent != nullptr, factory()->IsCurrent(), factory()->IsWindowedStereoEnabled());
    result("removal support", DXGIDeclareAdapterRemovalSupport());
    result("and again", DXGIDeclareAdapterRemovalSupport());
}

static void adapters() {
    say("-- adapters");
    auto f = factory();
    result("no place", f->EnumAdapters(0, nullptr));
    result("no place", f->EnumAdapters1(0, nullptr));
    result("no place", f->EnumWarpAdapter(__uuidof(IDXGIAdapter), nullptr));
    IDXGIAdapter *none = (IDXGIAdapter *)1;
    result("far too many", f->EnumAdapters(99, &none));
    say("left there: %d", none != nullptr);
    result("far too many", f->EnumAdapterByGpuPreference(99, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE, IID_PPV_ARGS(&none)));
    IUnknown *wrong = nullptr;
    result("not an adapter", f->EnumWarpAdapter(__uuidof(IDXGIOutput), (void **)&wrong));
    result("no such adapter", f->EnumAdapterByLuid(LUID{0x7fffffff, 77}, IID_PPV_ARGS(&none)));
    result("no module", f->CreateSoftwareAdapter(nullptr, &none));
    result("no place", f->CreateSoftwareAdapter(GetModuleHandleW(nullptr), nullptr));

    IDXGIAdapter4 *warp = nullptr, *again = nullptr;
    need("EnumWarpAdapter", f->EnumWarpAdapter(IID_PPV_ARGS(&warp)));
    DXGI_ADAPTER_DESC a = {};
    DXGI_ADAPTER_DESC1 b = {};
    DXGI_ADAPTER_DESC2 c = {};
    DXGI_ADAPTER_DESC3 d = {};
    result("GetDesc", warp->GetDesc(&a)), result("GetDesc1", warp->GetDesc1(&b)), result("GetDesc2", warp->GetDesc2(&c)), result("GetDesc3", warp->GetDesc3(&d));
    result("GetDesc", warp->GetDesc(nullptr)), result("GetDesc1", warp->GetDesc1(nullptr)), result("GetDesc2", warp->GetDesc2(nullptr)), result("GetDesc3", warp->GetDesc3(nullptr));
    MEMORYSTATUSEX memory = {sizeof memory};
    GlobalMemoryStatusEx(&memory);
    say("%ls %04x:%04x %x %x, dedicated %llu %llu, shares half the memory: %d", a.Description, a.VendorId, a.DeviceId, a.SubSysId, a.Revision, (UINT64)a.DedicatedVideoMemory, (UINT64)a.DedicatedSystemMemory,
        a.SharedSystemMemory >> 20 == memory.ullTotalPhys >> 21);
    say("flags %x %x %x, preemption %u %u", b.Flags, c.Flags, d.Flags, c.GraphicsPreemptionGranularity, c.ComputePreemptionGranularity);
    need("EnumAdapterByLuid", f->EnumAdapterByLuid(a.AdapterLuid, IID_PPV_ARGS(&again)));
    DXGI_ADAPTER_DESC e = {};
    again->GetDesc(&e);
    say("by its number: the same description %d, another object %d", !memcmp(&a, &e, sizeof a), warp != again);
    drop(again);

    IDXGIFactory7 *parent = nullptr;
    result("GetParent", warp->GetParent(IID_PPV_ARGS(&parent)));
    say("the factory itself: %d", parent == f);
    drop(parent);
    IUnknown *not_parent = nullptr;
    result("not its parent", warp->GetParent(__uuidof(IDXGIAdapter), (void **)&not_parent));
    IDXGIOutput *output = (IDXGIOutput *)1;
    result("EnumOutputs", warp->EnumOutputs(0, nullptr));
    result("EnumOutputs", warp->EnumOutputs(0, &output));
    say("left there: %d", output != nullptr);

    LARGE_INTEGER version;
    result("no interface", warp->CheckInterfaceSupport(__uuidof(IUnknown), &version));
    result("Direct3D 11", warp->CheckInterfaceSupport(__uuidof(ID3D11Device), &version));
    result("Direct3D 10", warp->CheckInterfaceSupport(__uuidof(ID3D10Device), nullptr));
    result("Direct3D 10.1", warp->CheckInterfaceSupport(__uuidof(ID3D10Device1), &version));
    result("a device of DXGI", warp->CheckInterfaceSupport(__uuidof(IDXGIDevice), &version));

    DXGI_QUERY_VIDEO_MEMORY_INFO info = {};
    result("memory", warp->QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &info));
    say("a budget: %d, room to reserve: %d, reserved: %llu", info.Budget != 0, info.AvailableForReservation != 0, info.CurrentReservation);
    result("far memory", warp->QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL, &info));
    result("another node's", warp->QueryVideoMemoryInfo(1, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &info));
    result("of no group", warp->QueryVideoMemoryInfo(0, (DXGI_MEMORY_SEGMENT_GROUP)2, &info));
    result("reserving", warp->SetVideoMemoryReservation(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, 1 << 20));
    say("left: %lu", warp->Release());
}

static void kept() {
    say("-- private data");
    auto f = factory();
    UINT value = 5, size = 4;
    result("not there", f->GetPrivateData(NAME, &size, &value));
    say("size %u", size);
    result("set", f->SetPrivateData(NAME, 4, &value));
    size = 2;
    result("too little room", f->GetPrivateData(NAME, &size, &value));
    say("size %u", size);
    result("get", f->GetPrivateData(NAME, &size, &value));
    IUnknown *back = nullptr;
    size = sizeof back;
    result("an interface", f->SetPrivateDataInterface(NAME, f));
    result("get", f->GetPrivateData(NAME, &size, &back));
    say("itself: %d", back == static_cast<IUnknown *>(f));
    drop(back);
    result("gone", f->SetPrivateData(NAME, 0, nullptr));
    result("gone twice", f->SetPrivateData(NAME, 0, nullptr));
}

static void windows() {
    say("-- windows and events");
    auto f = factory();
    HWND window = judge::window(16, 16), told = (HWND)1;
    for (UINT flags = 0; flags < 10; flags++) result("MakeWindowAssociation", f->MakeWindowAssociation(window, flags));
    result("of a bad window", f->MakeWindowAssociation((HWND)5, 1));
    result("GetWindowAssociation", f->GetWindowAssociation(&told));
    say("a window: %d", told != nullptr);
    result("no place", f->GetWindowAssociation(nullptr));
    result("of none", f->MakeWindowAssociation(nullptr, 0));

    HANDLE event = CreateEventW(nullptr, TRUE, FALSE, nullptr);
    DWORD one = 77, two = 77, three = 77;
    result("no event", f->RegisterOcclusionStatusEvent(nullptr, &one));
    result("no cookie", f->RegisterOcclusionStatusEvent(event, nullptr));
    result("a bad window", f->RegisterOcclusionStatusWindow((HWND)5, WM_USER, &one));
    result("one", f->RegisterOcclusionStatusEvent(event, &one));
    result("two", f->RegisterOcclusionStatusWindow(window, WM_USER, &two));
    f->UnregisterOcclusionStatus(one);
    result("three", f->RegisterOcclusionStatusEvent(event, &three));
    say("cookies %lu %lu %lu", one, two, three);
    f->UnregisterOcclusionStatus(99);
    result("stereo", f->RegisterStereoStatusEvent(event, &one));
    f->UnregisterStereoStatus(one);
    result("adapters", f->RegisterAdaptersChangedEvent(event, &one));
    result("no event", f->RegisterAdaptersChangedEvent(nullptr, &one));
    result("no more", f->UnregisterAdaptersChangedEvent(one));
    result("twice", f->UnregisterAdaptersChangedEvent(one));
    CloseHandle(event);

    LUID luid;
    result("nothing shared", f->GetSharedResourceAdapterLuid(nullptr, &luid));
    BOOL tearing = FALSE;
    result("tearing", f->CheckFeatureSupport(DXGI_FEATURE_PRESENT_ALLOW_TEARING, &tearing, sizeof tearing));
    say("allowed: %d", tearing);
    result("of a wrong size", f->CheckFeatureSupport(DXGI_FEATURE_PRESENT_ALLOW_TEARING, &tearing, 2));
    result("no such feature", f->CheckFeatureSupport((DXGI_FEATURE)1, &tearing, sizeof tearing));
}

int main() {
    made(), adapters(), kept(), windows();
    say("left: %lu", factory()->Release());
}
