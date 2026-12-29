// Direct3D 11: counts, devices and private data of what a device makes.
// waits: 114
// Not here: handles and mutexes to share with, which we refuse by design.
#include "grid.h"

static ULONG count(IUnknown *object) {
    object->AddRef();
    return object->Release();
}

// An object of the program's, to be kept with another one.
struct Kept : IUnknown {
    ULONG refs = 1;
    HRESULT WINAPI QueryInterface(REFIID iid, void **out) override {
        *out = iid == __uuidof(IUnknown) ? this : nullptr;
        return *out ? AddRef(), S_OK : E_NOINTERFACE;
    }
    ULONG WINAPI AddRef() override { return ++refs; }
    ULONG WINAPI Release() override { return --refs; }
};

static const GUID A = {0x6e8d1c3a, 0x51f2, 0x4b0e, {1, 2, 3, 4, 5, 6, 7, 8}}, B = {0x6e8d1c3b, 0x51f2, 0x4b0e, {1, 2, 3, 4, 5, 6, 7, 8}};

// The same questions to everything that keeps something. (Each answer has a line
// of its own to be made in: arguments are worked out in any order.)
template <class Object> static void data(const char *what, Object *object) {
    HRESULT code;
    BYTE bytes[16] = {};
    UINT size = 16;
    code = object->GetPrivateData(A, &size, bytes);
    say("%s: missing %08lx size %u", what, code, size);
    code = object->SetPrivateData(A, 5, "abcd");
    say("  set %08lx", code);
    size = 0;
    code = object->GetPrivateData(A, &size, nullptr);
    say("  its size %08lx %u", code, size);
    size = 3;
    code = object->GetPrivateData(A, &size, bytes);
    say("  too small %08lx %u", code, size);
    size = 16;
    code = object->GetPrivateData(A, &size, bytes);
    say("  all %08lx %u %s", code, size, bytes);
    code = object->GetPrivateData(A, nullptr, bytes);
    say("  no size %08lx", code);
    code = object->SetPrivateData(A, 0, "x");
    say("  empty %08lx", code);
    size = 16;
    code = object->GetPrivateData(A, &size, bytes);
    say("  then %08lx %u", code, size);
    code = object->SetPrivateData(A, 0, nullptr);
    say("  nothing %08lx", code);
    code = object->SetPrivateData(A, 0, nullptr);
    say("  again %08lx", code);
    size = 16;
    code = object->GetPrivateData(A, &size, bytes);
    say("  then %08lx %u", code, size);
    Kept kept;
    code = object->SetPrivateDataInterface(B, &kept);
    say("  an interface %08lx refs %lu", code, kept.refs);
    IUnknown *out = nullptr;
    size = sizeof out;
    code = object->GetPrivateData(B, &size, &out);
    say("  given %08lx %u the same %d refs %lu", code, size, out == &kept, kept.refs);
    if (out) out->Release();
    size = 4;
    code = object->GetPrivateData(B, &size, bytes);
    say("  too small %08lx %u refs %lu", code, size, kept.refs);
    code = object->SetPrivateData(B, 4, "abc");
    say("  bytes in its place %08lx refs %lu", code, kept.refs);
    code = object->SetPrivateDataInterface(B, &kept);
    say("  and back %08lx refs %lu", code, kept.refs);
    code = object->SetPrivateDataInterface(B, nullptr);
    say("  taken out %08lx refs %lu", code, kept.refs);
    code = object->SetPrivateDataInterface(B, &kept);
    say("  and the end %08lx refs %lu", code, kept.refs);
    code = object->SetPrivateData(B, 0, nullptr);
    say("  none %08lx refs %lu", code, kept.refs);
}

int main() {
    HRESULT code;
    ID3D11DeviceContext *context = nullptr;
    ID3D11Device *device = judge::eleven(&context);
    data("device", device);
    data("context", context);

    // Each child of a program counts once in its device.
    const ULONG before = count(device);
    const D3D11_BUFFER_DESC desc = {256, D3D11_USAGE_DEFAULT, D3D11_BIND_SHADER_RESOURCE | D3D11_BIND_VERTEX_BUFFER};
    ID3D11Buffer *buffer = nullptr;
    need("CreateBuffer", device->CreateBuffer(&desc, nullptr, &buffer));
    say("a buffer: count %lu, device +%lu", count(buffer), count(device) - before);
    buffer->AddRef();
    say("taken twice: count %lu, device +%lu", count(buffer), count(device) - before);
    buffer->Release();
    data("buffer", buffer);
    ID3D11Device *owner = nullptr;
    buffer->GetDevice(&owner);
    say("its device %d, +%lu", owner == device, count(device) - before);
    owner->Release();

    // DXGI's side of an object keeps the same things, in the same count.
    IDXGIResource *dxgi = nullptr;
    need("IDXGIResource", buffer->QueryInterface(&dxgi));
    say("one count %lu %lu", count(buffer), count(dxgi));
    buffer->SetPrivateData(A, 3, "ab");
    BYTE bytes[8];
    UINT size = 8;
    code = dxgi->GetPrivateData(A, &size, bytes);
    say("one store %08lx %u", code, size);
    DXGI_USAGE usage = 99;
    code = dxgi->GetUsage(&usage);
    say("usage %08lx %x", code, usage);
    UINT priority = 0;
    code = dxgi->GetEvictionPriority(&priority);
    say("priority %08lx %x", code, priority);
    code = dxgi->SetEvictionPriority(DXGI_RESOURCE_PRIORITY_HIGH);
    say("set %08lx, the buffer's %x", code, buffer->GetEvictionPriority());
    code = dxgi->SetEvictionPriority(12345);
    say("set to nothing %08lx", code);
    say("now %x", buffer->GetEvictionPriority());
    IDXGIDevice *parent = nullptr;
    ID3D11Device *back = nullptr;
    code = dxgi->GetDevice(IID_PPV_ARGS(&back));
    say("its device %08lx", code);
    say("the same %d", back == device);
    code = dxgi->GetParent(IID_PPV_ARGS(&parent));
    say("its parent %08lx", code);
    grid::drop(back), grid::drop(parent);
    IDXGISurface *surface = nullptr;
    code = buffer->QueryInterface(&surface);
    say("as a surface %08lx", code);
    if (surface) {
        DXGI_SURFACE_DESC about = {};
        code = surface->GetDesc(&about);
        say("a buffer's surface %08lx %u %u %u %u %u", code, about.Width, about.Height, about.Format, about.SampleDesc.Count, about.SampleDesc.Quality);
        surface->Release();
    }
    dxgi->Release();

    // A view keeps its resource, and a program that lets go of it can ask for it.
    ID3D11ShaderResourceView *view = nullptr;
    const D3D11_SHADER_RESOURCE_VIEW_DESC look = {DXGI_FORMAT_R32_FLOAT, D3D11_SRV_DIMENSION_BUFFER, {{0, 4}}};
    need("CreateShaderResourceView", device->CreateShaderResourceView(buffer, &look, &view));
    say("a view: counts %lu %lu, device +%lu", count(view), count(buffer), count(device) - before);
    ULONG left = buffer->Release();
    say("the buffer's last %lu, device +%lu", left, count(device) - before);
    ID3D11Resource *again = nullptr;
    view->GetResource(&again);
    say("asked for: count %lu, the same %d, device +%lu", count(again), again == buffer, count(device) - before);
    size = 8;
    say("its data %08lx %u", again->GetPrivateData(A, &size, bytes), size);
    again->Release();
    left = view->Release();
    say("released %lu, device +%lu", left, count(device) - before);

    // Textures: what they answer to, with one mip and with more, one layer and more.
    struct { const char *name; D3D11_TEXTURE2D_DESC desc; } kinds[] = {
        {"2D", {16, 8, 1, 1, DXGI_FORMAT_R8G8B8A8_UNORM, {1, 0}, D3D11_USAGE_DEFAULT, 0x28}},
        {"2D with mips", {16, 8, 2, 1, DXGI_FORMAT_R8G8B8A8_UNORM, {1, 0}, D3D11_USAGE_DEFAULT, 0x28}},
        {"2D of 3", {16, 8, 1, 3, DXGI_FORMAT_R8G8B8A8_UNORM, {1, 0}, D3D11_USAGE_DEFAULT, 0x28}},
        {"2D with samples", {16, 8, 1, 1, DXGI_FORMAT_R8G8B8A8_UNORM, {4, 0}, D3D11_USAGE_DEFAULT, 0x20}},
        {"2D typeless", {16, 8, 1, 1, DXGI_FORMAT_R8G8B8A8_TYPELESS, {1, 0}, D3D11_USAGE_DEFAULT, 0x88}},
        {"2D depth", {16, 8, 1, 1, DXGI_FORMAT_D32_FLOAT, {1, 0}, D3D11_USAGE_DEFAULT, 0x40}},
        {"2D staging", {16, 8, 1, 1, DXGI_FORMAT_R8G8B8A8_UNORM, {1, 0}, D3D11_USAGE_STAGING, 0, 0x30000}},
        {"2D dynamic", {16, 8, 1, 1, DXGI_FORMAT_R8G8B8A8_UNORM, {1, 0}, D3D11_USAGE_DYNAMIC, 8, 0x10000}},
        {"2D shared", {16, 8, 1, 1, DXGI_FORMAT_R8G8B8A8_UNORM, {1, 0}, D3D11_USAGE_DEFAULT, 0x28, 0, D3D11_RESOURCE_MISC_SHARED}},
    };
    auto surfaces = [](const char *name, ID3D11Resource *texture) {
        IDXGISurface *s = nullptr;
        IDXGISurface1 *s1 = nullptr;
        IDXGISurface2 *s2 = nullptr;
        IDXGIResource1 *r = nullptr;
        ID3D11Texture1D *one = nullptr;
        ID3D11Texture2D1 *two = nullptr;
        ID3D11Texture3D1 *three = nullptr;
        texture->QueryInterface(&s), texture->QueryInterface(&s1), texture->QueryInterface(&s2), texture->QueryInterface(&r);
        texture->QueryInterface(&one), texture->QueryInterface(&two), texture->QueryInterface(&three);
        DXGI_USAGE usage = 99;
        if (r) r->GetUsage(&usage);
        DXGI_SURFACE_DESC about = {};
        if (s) s->GetDesc(&about);
        say("%s: surface %d %d %d resource %d, 1D %d 2D %d 3D %d; usage %x; %u %u %u %u %u", name, !!s, !!s1, !!s2, !!r, !!one, !!two, !!three, usage, about.Width, about.Height, about.Format, about.SampleDesc.Count, about.SampleDesc.Quality);
        for (IUnknown *o : std::initializer_list<IUnknown *>{s, s1, s2, r, one, two, three}) grid::drop(o);
    };
    for (auto &k : kinds) {
        ID3D11Texture2D *texture = nullptr;
        need(k.name, device->CreateTexture2D(&k.desc, nullptr, &texture));
        surfaces(k.name, texture);
        if (&k == kinds) data("texture", texture);
        texture->Release();
    }
    const D3D11_TEXTURE1D_DESC flat = {16, 1, 1, DXGI_FORMAT_R8G8B8A8_UNORM, D3D11_USAGE_DEFAULT, 8};
    const D3D11_TEXTURE3D_DESC deep = {16, 8, 4, 1, DXGI_FORMAT_R8G8B8A8_UNORM, D3D11_USAGE_DEFAULT, 8};
    ID3D11Texture1D *one = nullptr;
    ID3D11Texture3D *three = nullptr;
    need("CreateTexture1D", device->CreateTexture1D(&flat, nullptr, &one));
    need("CreateTexture3D", device->CreateTexture3D(&deep, nullptr, &three));
    surfaces("1D", one), surfaces("3D", three);
    one->Release(), three->Release();

    // The rest of what a device makes keeps data too.
    const D3D11_SAMPLER_DESC plain = {D3D11_FILTER_MIN_MAG_MIP_LINEAR, D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_TEXTURE_ADDRESS_CLAMP, 0, 1, D3D11_COMPARISON_NEVER, {}, 0, 100};
    ID3D11SamplerState *sampler = nullptr, *equal = nullptr;
    device->CreateSamplerState(&plain, &sampler), device->CreateSamplerState(&plain, &equal);
    say("equal samplers: one %d count %lu, device +%lu", sampler == equal, count(sampler), count(device) - before);
    data("sampler", sampler);
    sampler->Release(), equal->Release();
    const D3D11_QUERY_DESC event = {D3D11_QUERY_EVENT, 0};
    ID3D11Query *query = nullptr;
    device->CreateQuery(&event, &query);
    data("query", query);
    query->Release();
    ID3D11ClassLinkage *linkage = nullptr;
    result("CreateClassLinkage", device->CreateClassLinkage(&linkage));
    say("count %lu, device +%lu", count(linkage), count(device) - before);
    ID3D11ClassInstance *instance = (ID3D11ClassInstance *)1;
    result("an instance there is not", linkage->GetClassInstance("nobody", 0, &instance));
    say("the place for it %d", !!instance);
    grid::drop(instance), instance = nullptr;
    // Nobody's class, made and asked for.
    for (int made = 0; made < 2; made++) {
        result("an instance", made ? linkage->CreateClassInstance("Nobody", 1, 2, 3, 4, &instance) : linkage->GetClassInstance("nobody", 5, &instance));
        if (!instance) continue;
        D3D11_CLASS_INSTANCE_DESC desc = {};
        char text[64] = "untouched";
        SIZE_T size = sizeof text;
        instance->GetDesc(&desc);
        say("desc %u %u %u %u %u %u %u %d", desc.InstanceId, desc.InstanceIndex, desc.TypeId, desc.ConstantBuffer, desc.BaseConstantBufferOffset, desc.BaseTexture, desc.BaseSampler, desc.Created);
        instance->GetInstanceName(text, &size);
        say("name %s %zu", text, size);
        size = sizeof text, instance->GetTypeName(text, &size);
        say("type %s %zu", text, size);
        size = 3, instance->GetTypeName(text, &size);
        say("in three %s %zu", text, size);
        instance->GetTypeName(nullptr, &size);
        say("its size %zu", size);
        say("count %lu, linkage %lu", count(instance), count(linkage));
        instance->Release(), instance = nullptr;
    }
    result("without a name", linkage->GetClassInstance(nullptr, 0, &instance));
    result("without a place", linkage->GetClassInstance("nobody", 0, nullptr));
    linkage->Release();
    say("device +%lu", count(device) - before);
    context->Release(), device->Release();
}
