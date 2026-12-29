// Direct3D 11: one dynamic buffer that both kinds of contexts Map while the
// other still draws from it. Each draw has to see the bytes of its own time.
// (Not of constants: in lists Windows loses what NO_OVERWRITE wrote to them.)
// waits: 114, 115
// shader: quad vs_5_0
// shader: streamed vs_5_0
// shader: flat ps_5_0
#include "drawing.h"
#include <thread>

static Start start;

// Sixteen quads, each in a window of 256 bytes.
const UINT WINDOWS = 16;
static ID3D11Buffer *shared;
static ID3D11VertexShader *corners;
static ID3D11PixelShader *plain;
static ID3D11InputLayout *fields;
static ID3D11RasterizerState *all;

// The cell `at` of 8x8, in a colour that says who drew it when.
static Quad cell(UINT at, float r, float g) {
    Quad q = {0.11f, 0.11f, at % 8 / 4.0f - 0.875f, 0.875f - at / 8 % 8 / 4.0f};
    q.r = r, q.g = g, q.b = (at % 5 + 1) / 5.0f;
    return q;
}

static void write(ID3D11DeviceContext *with, UINT window, const Quad &q, bool discards) {
    D3D11_MAPPED_SUBRESOURCE m;
    need("Map", with->Map(shared, 0, discards ? D3D11_MAP_WRITE_DISCARD : D3D11_MAP_WRITE_NO_OVERWRITE, 0, &m));
    memcpy((BYTE *)m.pData + window * 256, &q, sizeof q);
    with->Unmap(shared, 0);
}

static void show(ID3D11DeviceContext *with, UINT window, UINT instances = 1) {
    const UINT stride = 256, offset = window * 256;
    with->IASetVertexBuffers(0, 1, &shared, &stride, &offset), with->DrawInstanced(4, instances, 0, 0);
}

static void begin(ID3D11DeviceContext *with, Canvas &canvas) {
    const D3D11_VIEWPORT port = {0, 0, 64, 64, 0, 1};
    const float back[] = {0.125f, 0.125f, 0.25f, 1};
    with->ClearRenderTargetView(canvas.view, back), with->OMSetRenderTargets(1, &canvas.view, nullptr), with->RSSetViewports(1, &port), with->RSSetState(all);
    with->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP), with->IASetInputLayout(fields), with->VSSetShader(corners, nullptr, 0), with->PSSetShader(plain, nullptr, 0);
}

static ID3D11DeviceContext *deferred() {
    ID3D11DeviceContext *made = nullptr;
    need("CreateDeferredContext", device->CreateDeferredContext(0, &made));
    return made;
}

static ID3D11CommandList *finish(ID3D11DeviceContext *from) {
    ID3D11CommandList *list = nullptr;
    need("FinishCommandList", from->FinishCommandList(FALSE, &list));
    return list;
}

// Every cell by a Map of its own, a DISCARD for each sixteenth.
static void fill(ID3D11DeviceContext *with, float r, float g, UINT instances) {
    for (UINT i = 0; i < 64; i++) write(with, i % WINDOWS, cell(i, r, g), i % WINDOWS == 0), show(with, i % WINDOWS, instances);
}

int main() {
    corners = vertex(streamed), plain = pixel(flat), all = raster(D3D11_CULL_NONE);
    // One window for all instances of a draw.
    fields = layout({{"PLACE", 0, DXGI_FORMAT_R32G32B32A32_FLOAT, 0, 0, D3D11_INPUT_PER_INSTANCE_DATA, 1000}, {"TINT", 0, DXGI_FORMAT_R32G32B32A32_FLOAT, 0, offsetof(Quad, r), D3D11_INPUT_PER_INSTANCE_DATA, 1000}}, streamed);
    shared = buffer(WINDOWS * 256, D3D11_BIND_VERTEX_BUFFER, nullptr, D3D11_USAGE_DYNAMIC);
    Canvas now, later, third;
    ID3D11DeviceContext *with = deferred();

    // In turns: a Map here, a Map there, and the GPU has much to do meanwhile.
    begin(context, now), begin(with, later);
    for (UINT i = 0; i < 64; i++) {
        const UINT window = i % WINDOWS;
        write(context, window, cell(i, 1, 0), window == 0), show(context, window, 200);
        write(with, window, cell(i, 0, 1), window == 0), show(with, window);
    }
    ID3D11CommandList *list = finish(with);
    // The immediate one draws from the buffer until the list takes its place.
    show(context, 3, 200), context->ExecuteCommandList(list, TRUE);
    now.keep("turns_now"), later.keep("turns_later");

    // The buffer now holds what the list wrote last, which stays the list's.
    begin(context, now), show(context, 2);
    write(context, 15, cell(1, 1, 1), false), show(context, 15), show(context, 4);
    now.keep("after_the_list");
    begin(context, later), context->ExecuteCommandList(list, FALSE), later.keep("list_again");

    // The GPU writes the first half, on its way when a Map adds one behind it.
    BYTE bytes[WINDOWS * 256] = {};
    for (UINT i = 0; i < WINDOWS; i++) {
        const Quad q = cell(i * 3, 0, 0.5f);
        memcpy(bytes + i * 256, &q, sizeof q);
    }
    ID3D11Buffer *copied = buffer(sizeof bytes, D3D11_BIND_VERTEX_BUFFER, bytes);
    begin(context, now);
    const D3D11_BOX half = {0, 0, 0, WINDOWS * 128, 1, 1};
    context->CopySubresourceRegion(shared, 0, 0, 0, 0, copied, 0, &half);
    write(context, 9, cell(63, 1, 0), false);
    for (UINT i = 0; i < WINDOWS; i++) show(context, i);
    now.keep("copied");
    begin(context, later), context->ExecuteCommandList(list, FALSE), later.keep("list_after_the_copy");

    // Two threads with it at the same time, and lists that run in between.
    for (int round = 0; round < 8; round++) {
        ID3D11CommandList *made[4] = {};
        std::thread records([&] {
            for (auto &one : made) begin(with, later), fill(with, 0, 1, 1), one = finish(with);
        });
        begin(context, third), fill(context, 1, 0.5f, 20), fill(context, 1, 1, 20);
        records.join();
        begin(context, now), write(context, 0, cell(9, 1, 0), true), show(context, 0, 200);
        for (auto one : made) context->ExecuteCommandList(one, TRUE), one->Release();
        write(context, 1, cell(10, 1, 0), true), show(context, 1);
    }
    now.keep("threads_now"), later.keep("threads_later"), third.keep("threads_meanwhile");
    result("GetDeviceRemovedReason", device->GetDeviceRemovedReason());
}
