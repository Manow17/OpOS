// Direct3D 11: which queries, predicates and counters there are.
// waits: 114
#include "grid.h"

int main() {
    ID3D11DeviceContext *context = nullptr;
    ID3D11Device *device = judge::eleven(&context);
    ID3D11Device3 *third = nullptr;
    need("ID3D11Device3", device->QueryInterface(&third));
    for (UINT flags = 0; flags < 4; flags++) {
        Line line("flags %u, queries 0 to 19, -1; then as predicates: ", flags);
        for (int predicate = 0; predicate < 2; predicate++) {
            for (int kind = 0; kind < 21; kind++) {
                const D3D11_QUERY_DESC desc = {(D3D11_QUERY)(kind < 20 ? kind : -1), flags};
                line.add(predicate ? device->CreatePredicate(&desc, nullptr) : device->CreateQuery(&desc, nullptr));
            }
            line.add(' ');
        }
    }
    for (UINT flags = 0; flags < 2; flags++) {
        Line line("query1 flags %u, contexts 0 to 7: ", flags);
        for (UINT type = 0; type < 8; type++) {
            for (UINT kind = 0; kind < 6; kind++) {
                const D3D11_QUERY_DESC1 desc = {(D3D11_QUERY)kind, flags, (D3D11_CONTEXT_TYPE)type};
                line.add(third->CreateQuery1(&desc, nullptr));
            }
            line.add(' ');
        }
    }
    for (UINT kind = 0; kind < 16; kind++) {
        const D3D11_QUERY_DESC desc = {(D3D11_QUERY)kind, 0};
        ID3D11Query *query = nullptr;
        ID3D11Predicate *predicate = nullptr;
        ID3D11Query1 *newer = nullptr;
        ID3D11Counter *counter = nullptr;
        const HRESULT code = device->CreateQuery(&desc, &query);
        if (FAILED(code)) { say("query %u: %08lx", kind, code); continue; }
        D3D11_QUERY_DESC back;
        query->GetDesc(&back);
        const HRESULT as = query->QueryInterface(&predicate), one = query->QueryInterface(&newer);
        D3D11_QUERY_DESC1 back1 = {};
        if (newer) newer->GetDesc1(&back1);
        say("query %u: %u bytes, says %u %u; as predicate %08lx, as query1 %08lx %u %u %u, as counter %08lx", kind, query->GetDataSize(), back.Query, back.MiscFlags, as, one, back1.Query, back1.MiscFlags, back1.ContextType, query->QueryInterface(&counter));
        grid::drop(predicate), grid::drop(newer), grid::drop(counter), query->Release();
    }
    const D3D11_QUERY_DESC hint = {D3D11_QUERY_OCCLUSION_PREDICATE, D3D11_QUERY_MISC_PREDICATEHINT};
    ID3D11Predicate *predicate = nullptr;
    result("a hint", device->CreatePredicate(&hint, &predicate));
    say("%u bytes", predicate->GetDataSize());
    ID3D11Query *same = nullptr;
    predicate->QueryInterface(&same);
    say("a query and a predicate at one place %d", (void *)same == (void *)predicate);
    same->Release(), predicate->Release();
    predicate = (ID3D11Predicate *)1;
    const D3D11_QUERY_DESC bad = {D3D11_QUERY_OCCLUSION, 0};
    result("no predicate", device->CreatePredicate(&bad, &predicate));
    say("the place for it %d", !!predicate);
    result("no description", device->CreateQuery(nullptr, nullptr));
    result("no description", device->CreatePredicate(nullptr, nullptr));
    third->Release(), context->Release(), device->Release();
}
