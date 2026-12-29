// Direct3D 11: deferred contexts and command lists: what they keep, what they
// take along, what is left behind them, and Map inside them.
// waits: 114, 115
// shader: quad vs_5_0
// shader: flat ps_5_0
// shader: bump cs_5_0
#include "drawing.h"

static Start start;
static ID3D11DeviceContext *immediate;

static ID3D11DeviceContext *deferred() {
    ID3D11DeviceContext *made = nullptr;
    need("CreateDeferredContext", device->CreateDeferredContext(0, &made));
    return made;
}

static ID3D11CommandList *finish(ID3D11DeviceContext *from, BOOL keep = FALSE) {
    ID3D11CommandList *list = nullptr;
    need("FinishCommandList", from->FinishCommandList(keep, &list));
    return list;
}

// Which few things are bound.
static void bound(const char *name, ID3D11DeviceContext *of) {
    ID3D11RenderTargetView *view = nullptr;
    ID3D11VertexShader *shader = nullptr;
    D3D11_PRIMITIVE_TOPOLOGY topology;
    UINT ports = 16;
    D3D11_VIEWPORT port[16];
    of->OMGetRenderTargets(1, &view, nullptr), of->VSGetShader(&shader, nullptr, nullptr), of->IAGetPrimitiveTopology(&topology), of->RSGetViewports(&ports, port);
    say("%s: target %d, shader %d, topology %d, viewports %u", name, view != nullptr, shader != nullptr, topology, ports);
}

// The helpers draw with whatever `context` is.
static void show(Canvas &canvas, float x, float shade) {
    canvas.begin(), quads(pixel(flat)), context->RSSetState(raster(D3D11_CULL_NONE));
    draw({0.4f, 0.6f, x, 0, 0.5f, 0.5f, 1, 1, shade, 1, 1, 1}), draw({0.2f, 0.9f, -x, 0.05f, 0.5f, 0.5f, 1, 1, 1, shade, 0.5f, 1});
}

static void maps(ID3D11DeviceContext *with) {
    ID3D11Buffer *dynamic = buffer(256, D3D11_BIND_VERTEX_BUFFER, nullptr, D3D11_USAGE_DYNAMIC), *seen = buffer(1024, D3D11_BIND_VERTEX_BUFFER), *staging = buffer(256, 0, nullptr, D3D11_USAGE_STAGING);
    D3D11_MAPPED_SUBRESOURCE m;
    need("Map", immediate->Map(dynamic, 0, D3D11_MAP_WRITE_DISCARD, 0, &m));
    for (UINT i = 0; i < 64; i++) ((UINT *)m.pData)[i] = 0xaaaa0000 + i;
    immediate->Unmap(dynamic, 0);
    result("no overwrite first", with->Map(dynamic, 0, D3D11_MAP_WRITE_NO_OVERWRITE, 0, &m));
    result("read", with->Map(staging, 0, D3D11_MAP_READ, 0, &m)), result("write staging", with->Map(staging, 0, D3D11_MAP_WRITE, 0, &m));
    // The buffer changes three times in one list.
    for (UINT round = 0; round < 3; round++) {
        need("Map", with->Map(dynamic, 0, round == 1 ? D3D11_MAP_WRITE_NO_OVERWRITE : D3D11_MAP_WRITE_DISCARD, 0, &m));
        for (UINT i = round == 1 ? 32 : 0; i < 64; i++) ((UINT *)m.pData)[i] = round * 0x1000 + i;
        with->Unmap(dynamic, 0);
        with->CopySubresourceRegion(seen, 0, round * 256, 0, 0, dynamic, 0, nullptr);
    }
    ID3D11CommandList *list = finish(with);
    immediate->CopySubresourceRegion(seen, 0, 768, 0, 0, dynamic, 0, nullptr);
    immediate->ExecuteCommandList(list, FALSE);
    words("inside the list", seen, 256, immediate);
    immediate->CopyResource(buffer(256, D3D11_BIND_VERTEX_BUFFER), dynamic), immediate->CopySubresourceRegion(seen, 0, 0, 0, 0, dynamic, 0, nullptr);
    words("after it", seen, 64, immediate);
}

int main() {
    immediate = context;
    Canvas canvas, second;
    ID3D11DeviceContext *later = deferred(), *other = deferred();
    say("types: %d %d, flags %u", immediate->GetType(), later->GetType(), later->GetContextFlags());
    ID3D11CommandList *list = nullptr;
    result("the immediate context finishes nothing", immediate->FinishCommandList(FALSE, &list));
    result("an empty list", later->FinishCommandList(FALSE, &list));
    say("flags %u", list->GetContextFlags());
    immediate->ExecuteCommandList(list, TRUE);
    result("a deferred context", immediate->QueryInterface(IID_PPV_ARGS(&other)));
    other = deferred();

    // Nothing is drawn before the list runs, and it runs again and again.
    clear(canvas.view, 1, 1, 0);
    context = later, show(canvas, 0.3f, 0.5f), context = immediate;
    canvas.keep("not_yet");
    bound("while it records", later);
    list = finish(later);
    bound("finished", later), bound("untouched", immediate);
    immediate->ExecuteCommandList(list, FALSE), canvas.keep("run");
    clear(canvas.view, 0, 0, 0), immediate->ExecuteCommandList(list, TRUE), canvas.keep("run_again");

    // What stays bound.
    context = later, show(canvas, -0.3f, 0.75f), context = immediate;
    list = finish(later, TRUE);
    bound("kept", later);
    context = later, draw({0.1f, 0.1f, 0, 0.8f}), context = immediate;
    ID3D11CommandList *rest = finish(later);
    immediate->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_LINELIST), viewport(10, 10);
    immediate->ExecuteCommandList(list, TRUE), bound("restored", immediate);
    immediate->ExecuteCommandList(rest, FALSE), bound("cleared", immediate);
    canvas.keep("rest");

    // A list inside a list, and a list from another context. It inherits nothing.
    context = later, show(second, 0.5f, 0.25f), context = immediate;
    ID3D11CommandList *inner = finish(later);
    other->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_LINELIST);
    other->ExecuteCommandList(inner, TRUE), bound("around it", other);
    context = other, clear(canvas.view, 0, 0.5f, 0), context = immediate;
    other->ExecuteCommandList(inner, FALSE), bound("behind it", other);
    immediate->ExecuteCommandList(finish(other), FALSE);
    second.keep("inner"), canvas.keep("outer");
    context = later, viewport(64, 64), draw({1, 1}), context = immediate;
    show(canvas, 0, 0), immediate->ExecuteCommandList(finish(later), TRUE), canvas.keep("inherits_nothing");

    // Constants, contents and queries of their own time.
    ID3D11Buffer *sum = buffer(16, D3D11_BIND_UNORDERED_ACCESS, nullptr, D3D11_USAGE_DEFAULT, D3D11_RESOURCE_MISC_BUFFER_ALLOW_RAW_VIEWS);
    const auto raw = CD3D11_UNORDERED_ACCESS_VIEW_DESC(sum, DXGI_FORMAT_R32_TYPELESS, 0, 4, D3D11_BUFFER_UAV_FLAG_RAW);
    ID3D11UnorderedAccessView *view = storage(sum, &raw);
    const UINT zero[4] = {};
    immediate->ClearUnorderedAccessViewUint(view, zero);
    later->CSSetShader(compute(bump), nullptr, 0), later->CSSetUnorderedAccessViews(0, 1, &view, nullptr);
    for (int i = 0; i < 5; i++) later->Dispatch(1, 1, 1);
    list = finish(later);
    immediate->ExecuteCommandList(list, FALSE), immediate->ExecuteCommandList(list, FALSE);
    words("ten steps", sum, 4);
    const D3D11_QUERY_DESC desc = {D3D11_QUERY_OCCLUSION};
    ID3D11Query *query = nullptr;
    UINT64 pixels = 0;
    need("CreateQuery", device->CreateQuery(&desc, &query));
    later->Begin(query), context = later, show(canvas, 0.3f, 1), context = immediate, later->End(query);
    result("GetData of a deferred context", later->GetData(query, &pixels, 8, 0));
    list = finish(later);
    result("before the list runs", immediate->GetData(query, &pixels, 8, 0));
    immediate->ExecuteCommandList(list, FALSE);
    while (immediate->GetData(query, &pixels, 8, 0) == S_FALSE) Sleep(0);
    say("pixels in the list: %llu", pixels);

    maps(later);
    // An update keeps the bytes of its time.
    UINT words_now[4] = {1, 2, 3, 4};
    later->UpdateSubresource(sum, 0, nullptr, words_now, 0, 0), words_now[0] = 99;
    immediate->ExecuteCommandList(finish(later), FALSE);
    words("updated", sum, 4);
    // What is thrown away is gone: ClearState, and a context without its list.
    context = later, show(canvas, 0.1f, 0), context = immediate, later->ClearState();
    bound("ClearState", later);
    later->Release(), other->Release();
    result("GetDeviceRemovedReason", device->GetDeviceRemovedReason());
}
