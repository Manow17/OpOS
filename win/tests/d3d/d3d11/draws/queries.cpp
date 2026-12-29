// Direct3D 11: queries of every kind, and what predication leaves out.
// waits: 114, 115
// shader: quad vs_5_0
// shader: flat ps_5_0
// shader: holes ps_5_0
#include "drawing.h"

static Start start;

static ID3D11Query *query(D3D11_QUERY kind, UINT misc = 0) {
    const D3D11_QUERY_DESC desc = {kind, misc};
    ID3D11Query *made = nullptr;
    if (kind == D3D11_QUERY_OCCLUSION_PREDICATE) need("CreatePredicate", device->CreatePredicate(&desc, (ID3D11Predicate **)&made));
    else need("CreateQuery", device->CreateQuery(&desc, &made));
    return made;
}

template <class T> static T data(ID3D11Query *of) {
    T value = {};
    HRESULT code;
    while ((code = context->GetData(of, &value, sizeof value, 0)) == S_FALSE) Sleep(0);
    if (code) result("GetData", code);
    return value;
}

static void statistics(const char *name, ID3D11Query *of) {
    const auto s = data<D3D11_QUERY_DATA_PIPELINE_STATISTICS>(of);
    say("%s: vertices %llu, primitives %llu, vs %llu, gs %llu/%llu, clipper %llu/%llu, hs %llu, ds %llu, cs %llu", name, s.IAVertices, s.IAPrimitives, s.VSInvocations, s.GSInvocations, s.GSPrimitives, s.CInvocations, s.CPrimitives, s.HSInvocations, s.DSInvocations, s.CSInvocations);
}

int main() {
    Canvas canvas;
    context->RSSetState(raster(D3D11_CULL_NONE));
    ID3D11PixelShader *plain = pixel(flat), *some = pixel(holes);
    ID3D11Query *occlusion = query(D3D11_QUERY_OCCLUSION), *outer = query(D3D11_QUERY_OCCLUSION), *numbers = query(D3D11_QUERY_PIPELINE_STATISTICS), *event = query(D3D11_QUERY_EVENT);
    ID3D11Query *disjoint = query(D3D11_QUERY_TIMESTAMP_DISJOINT), *first = query(D3D11_QUERY_TIMESTAMP), *last = query(D3D11_QUERY_TIMESTAMP);
    UINT64 pixels = 77;
    result("never begun", context->GetData(occlusion, &pixels, 8, 0));
    say("left as it was: %llu", pixels);

    context->Begin(disjoint), context->End(first);
    canvas.begin(), quads(plain);
    context->Begin(outer), context->Begin(numbers);
    draw({0.5f, 0.5f});
    context->Begin(occlusion);
    result("open", context->GetData(occlusion, &pixels, 8, 0));
    draw({0.25f, 0.5f}), draw({2, 2, 0, 0, 3, 3});
    context->PSSetShader(some, nullptr, 0), draw({0.5f, 0.5f});
    context->End(occlusion);
    // An update between two draws does not end what is open.
    context->UpdateSubresource(canvas.texture, 0, nullptr, std::vector<UINT>(4096, 0xff00ff00).data(), 256, 0);
    context->PSSetShader(plain, nullptr, 0), draw({0.125f, 0.125f});
    context->End(numbers), context->End(outer);
    context->End(last), context->End(disjoint), context->End(event);
    say("pixels: %llu inside, %llu outside", data<UINT64>(occlusion), data<UINT64>(outer));
    statistics("statistics", numbers);
    say("event: %d", data<BOOL>(event));
    const auto clock = data<D3D11_QUERY_DATA_TIMESTAMP_DISJOINT>(disjoint);
    const UINT64 from = data<UINT64>(first), to = data<UINT64>(last);
    say("time: disjoint %d, runs %d, forward %d", clock.Disjoint, clock.Frequency > 0, to >= from);
    result("wrong size", context->GetData(occlusion, &pixels, 4, 0));
    result("no data", context->GetData(occlusion, nullptr, 0, 0));
    result("size without data", context->GetData(occlusion, nullptr, 8, 0));
    result("again", context->GetData(occlusion, &pixels, 8, D3D11_ASYNC_GETDATA_DONOTFLUSH));
    // Once more: the old answer goes.
    context->Begin(occlusion), context->End(occlusion), say("empty: %llu", data<UINT64>(occlusion));
    context->End(occlusion), say("ended without a beginning: %llu", data<UINT64>(occlusion));
    context->Begin(occlusion), draw({0.5f, 0.5f}), context->Begin(occlusion), draw({0.25f, 0.25f}), context->End(occlusion), say("begun twice: %llu", data<UINT64>(occlusion));
    context->Begin(event), context->End(event), say("event: %d", data<BOOL>(event));
    // Samples count each.
    Canvas many(64, 64, DXGI_FORMAT_R8G8B8A8_UNORM, 4);
    many.begin(), context->Begin(occlusion), draw({0.5f, 0.5f}), context->End(occlusion), say("samples: %llu", data<UINT64>(occlusion));

    // Predicates: true is something drawn, and they skip what equals the value.
    ID3D11Query *seen = query(D3D11_QUERY_OCCLUSION_PREDICATE), *unseen = query(D3D11_QUERY_OCCLUSION_PREDICATE, D3D11_QUERY_MISC_PREDICATEHINT);
    canvas.begin(), context->Begin(seen), draw({0.1f, 0.1f}), context->End(seen);
    context->Begin(unseen), draw({0.1f, 0.1f, 0, 0, 3, 3}), context->End(unseen);
    say("predicates: %d %d", data<BOOL>(seen), data<BOOL>(unseen));
    ID3D11Buffer *marks = buffer(64, D3D11_BIND_VERTEX_BUFFER);
    const UINT ones[16] = {1, 1, 1, 1};
    ID3D11Texture2D *copied = texture(64, 64);
    ID3D11RenderTargetView *cleared = target(texture(64, 64));
    for (int i = 0; i < 4; i++) {
        canvas.begin();
        context->SetPredication((ID3D11Predicate *)(i / 2 ? unseen : seen), i % 2);
        draw({0.6f, 0.6f, 0, 0, 0.5f, 0.5f, 1, 1, 0.5f, 1, 1, 1});
        const D3D11_BOX box = {(UINT)i * 16, 0, 0, (UINT)i * 16 + 16, 1, 1};
        context->UpdateSubresource(marks, 0, &box, ones, 0, 0);
        clear(cleared, 1, 0, 0);
        context->CopyResource(copied, canvas.texture);
        context->SetPredication(nullptr, FALSE);
        char name[32];
        sprintf_s(name, "predicated%d", i), canvas.keep(name);
        sprintf_s(name, "predicated_copy%d", i), judge::picture(name, context, copied);
    }
    words("marks", marks, 16);
    // Many at the same time, asked for late and out of order.
    ID3D11Query *all[100];
    for (int i = 0; i < 100; i++) all[i] = query(D3D11_QUERY_OCCLUSION), context->Begin(all[i]), draw({(i % 10 + 1) / 32.0f, (i / 10 + 1) / 32.0f}), context->End(all[i]);
    UINT64 sum = 0;
    for (int i = 0; i < 100; i++) sum = sum * 31 + data<UINT64>(all[i * 37 % 100]);
    say("a hundred: %llu", sum);
    result("GetDeviceRemovedReason", device->GetDeviceRemovedReason());
}
