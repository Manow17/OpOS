// Direct3D 11: compute shaders and storage: groups, atomics, counters, buffers
// of arguments, pixel shaders that write, and chains of it all.
// waits: 114, 115
// shader: quad vs_5_0
// shader: flat ps_5_0
// shader: show ps_5_0
// shader: paint cs_5_0
// shader: add cs_5_0
// shader: append cs_5_0
// shader: consume cs_5_0
// shader: blur cs_5_0
// shader: writes ps_5_0
// shader: only ps_5_0
#include "drawing.h"

static Start start;

const UINT ZERO[4] = {};

static void numbers(UINT x) {
    static ID3D11Buffer *all = buffer(16, D3D11_BIND_CONSTANT_BUFFER);
    const UINT values[4] = {x};
    context->UpdateSubresource(all, 0, nullptr, values, 0, 0);
    context->CSSetConstantBuffers(1, 1, &all);
}

int main() {
    const UINT BOTH = D3D11_BIND_UNORDERED_ACCESS | D3D11_BIND_SHADER_RESOURCE;
    ID3D11Buffer *raw = buffer(512, BOTH | D3D11_BIND_VERTEX_BUFFER, nullptr, D3D11_USAGE_DEFAULT, D3D11_RESOURCE_MISC_BUFFER_ALLOW_RAW_VIEWS | D3D11_RESOURCE_MISC_DRAWINDIRECT_ARGS);
    ID3D11Buffer *items = buffer(512, BOTH, nullptr, D3D11_USAGE_DEFAULT, D3D11_RESOURCE_MISC_BUFFER_STRUCTURED, 8), *list = buffer(256, BOTH, nullptr, D3D11_USAGE_DEFAULT, D3D11_RESOURCE_MISC_BUFFER_STRUCTURED, 4), *typed = buffer(256, BOTH);
    ID3D11Texture2D *picture = texture(64, 64, {DXGI_FORMAT_R8G8B8A8_UNORM, BOTH | D3D11_BIND_RENDER_TARGET}), *second = texture(64, 64, {DXGI_FORMAT_R8G8B8A8_UNORM, BOTH});
    const auto r = CD3D11_UNORDERED_ACCESS_VIEW_DESC(raw, DXGI_FORMAT_R32_TYPELESS, 0, 128, D3D11_BUFFER_UAV_FLAG_RAW), i = CD3D11_UNORDERED_ACCESS_VIEW_DESC(items, DXGI_FORMAT_UNKNOWN, 0, 64, D3D11_BUFFER_UAV_FLAG_COUNTER), l = CD3D11_UNORDERED_ACCESS_VIEW_DESC(list, DXGI_FORMAT_UNKNOWN, 0, 64, D3D11_BUFFER_UAV_FLAG_APPEND), t = CD3D11_UNORDERED_ACCESS_VIEW_DESC(typed, DXGI_FORMAT_R32_UINT, 0, 64);
    ID3D11UnorderedAccessView *views[6] = {storage(raw, &r), storage(items, &i), storage(list, &l), nullptr, storage(picture), storage(typed, &t)}, *none[8] = {};
    for (int k : {0, 1, 2, 5}) context->ClearUnorderedAccessViewUint(views[k], ZERO);
    ID3D11PixelShader *seen = pixel(show), *plain = pixel(flat);

    context->CSSetUnorderedAccessViews(0, 6, views, nullptr), context->CSSetShader(compute(paint), nullptr, 0);
    numbers(5), context->Dispatch(8, 8, 1);
    context->CSSetUnorderedAccessViews(4, 1, none, nullptr);
    reveal("painted", shown(picture), seen);
    words("groups", raw, 64);
    context->CSSetShader(compute(add), nullptr, 0);
    context->Dispatch(4, 1, 1), context->Dispatch(4, 1, 1), context->Dispatch(0, 1, 1);
    words("atomics", raw, 72), words("typed", typed, 64);

    // Counters: kept, set, copied, and taken away again.
    const UINT zeros[16] = {};
    ID3D11Buffer *count = buffer(zeros, 0, D3D11_USAGE_DEFAULT, D3D11_RESOURCE_MISC_DRAWINDIRECT_ARGS);
    context->CSSetShader(compute(append), nullptr, 0);
    UINT initial[6] = {~0u, 3, 8, ~0u, ~0u, ~0u};
    context->CSSetUnorderedAccessViews(0, 6, views, initial);
    numbers(100), context->Dispatch(2, 1, 1), numbers(200), context->Dispatch(1, 1, 1);
    context->CopyStructureCount(count, 0, views[1]), context->CopyStructureCount(count, 4, views[2]);
    initial[1] = initial[2] = ~0u;
    context->CSSetUnorderedAccessViews(0, 6, views, initial), context->Dispatch(1, 1, 1);
    context->CopyStructureCount(count, 8, views[1]), context->CopyStructureCount(count, 12, views[2]), context->CopyStructureCount(count, 16, views[0]), context->CopyStructureCount(count, 62, views[1]);
    words("counts", count, 8);
    // Which thread is first is nobody's word: only how many there are.
    ID3D11UnorderedAccessView *taking[] = {nullptr, nullptr, nullptr, views[2]};
    context->CSSetUnorderedAccessViews(0, 4, taking, nullptr), context->CSSetShader(compute(consume), nullptr, 0), context->Dispatch(6, 1, 1);
    context->CopyStructureCount(count, 20, views[2]);
    words("taken", count, 8);

    // Arguments from a buffer; those that say nothing do nothing.
    const UINT groups[] = {0, 2, 1, 1, 3, 1, 1, 0};
    ID3D11Buffer *args = buffer(groups, D3D11_BIND_UNORDERED_ACCESS, D3D11_USAGE_DEFAULT, D3D11_RESOURCE_MISC_DRAWINDIRECT_ARGS);
    context->CSSetUnorderedAccessViews(0, 6, views, nullptr), context->CSSetShader(compute(add), nullptr, 0);
    context->DispatchIndirect(args, 4), context->DispatchIndirect(args, 16), context->DispatchIndirect(args, 0);
    words("indirect", raw, 72);

    // A chain between two textures.
    context->CSSetShader(compute(blur), nullptr, 0);
    ID3D11ShaderResourceView *from[] = {shown(picture), shown(second)}, *nothing = nullptr;
    ID3D11UnorderedAccessView *to[] = {storage(second), views[4]};
    for (int step = 0; step < 7; step++) {
        context->CSSetShaderResources(0, 1, &nothing), context->CSSetUnorderedAccessViews(4, 1, to + step % 2, nullptr);
        context->CSSetShaderResources(0, 1, from + step % 2), context->Dispatch(8, 8, 1);
    }
    context->CSSetUnorderedAccessViews(0, 6, none, nullptr);
    reveal("chain", from[1], seen);

    // Pixel shaders: beside a target, and with nothing else at all.
    Canvas canvas;
    context->ClearUnorderedAccessViewUint(views[0], ZERO), context->ClearUnorderedAccessViewUint(views[4], ZERO);
    ID3D11UnorderedAccessView *outputs[] = {views[4], views[0]};
    canvas.begin(), context->RSSetState(raster(D3D11_CULL_NONE)), quads(pixel(writes));
    context->OMSetRenderTargetsAndUnorderedAccessViews(1, &canvas.view, nullptr, 1, 2, outputs, nullptr);
    draw({0.8f, 0.5f, 0.1f, 0.2f}), draw({0.3f, 0.9f, -0.5f, 0});
    canvas.keep("beside"), context->OMSetRenderTargets(0, nullptr, nullptr), reveal("written", from[0], seen);
    context->ClearUnorderedAccessViewUint(views[4], ZERO);
    quads(pixel(only)), viewport(40, 30, 10, 10);
    context->OMSetRenderTargetsAndUnorderedAccessViews(0, nullptr, nullptr, 1, 2, outputs, nullptr);
    draw({0.8f, 0.9f}), context->OMSetRenderTargets(0, nullptr, nullptr);
    reveal("no_target", from[0], seen);
    words("tally", raw, 24);

    // What one draw writes the next one reads: ten in a row.
    Canvas other;
    ID3D11ShaderResourceView *sides[] = {shown(canvas.texture), shown(other.texture)};
    canvas.begin(), quads(plain), draw({0.7f, 0.6f});
    for (int step = 0; step < 10; step++) {
        Canvas &now = step % 2 ? canvas : other;
        now.begin(), quads(seen), context->PSSetShaderResources(0, 1, sides + step % 2);
        draw({0.95f, 0.95f, 0.02f, -0.02f, 0.96f, 0.96f});
        context->PSSetShaderResources(0, 1, &nothing);
    }
    canvas.keep("back_and_forth");
    result("GetDeviceRemovedReason", device->GetDeviceRemovedReason());
}
