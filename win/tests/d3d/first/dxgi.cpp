// DXGI alone: the software adapter, and what a factory says of it.
// waits: 113
#include "../helpers/judge.h"
#pragma comment(lib, "dxgi.lib")

int main() {
    IDXGIFactory4 *factory = nullptr, *parent = nullptr;
    need("CreateDXGIFactory1", CreateDXGIFactory1(IID_PPV_ARGS(&factory)));
    say("current: %d", factory->IsCurrent());

    IDXGIAdapter1 *first = nullptr, *second = nullptr;
    need("EnumWarpAdapter", factory->EnumWarpAdapter(IID_PPV_ARGS(&first)));
    need("EnumWarpAdapter", factory->EnumWarpAdapter(IID_PPV_ARGS(&second)));
    DXGI_ADAPTER_DESC1 one, two;
    result("GetDesc1", first->GetDesc1(&one));
    result("GetDesc1", second->GetDesc1(&two));
    say("software: %d", one.Flags == DXGI_ADAPTER_FLAG_SOFTWARE);
    say("the same twice: %d", !memcmp(&one.AdapterLuid, &two.AdapterLuid, sizeof(LUID)));

    IDXGIOutput *output = nullptr;
    result("EnumOutputs", first->EnumOutputs(0, &output));
    result("GetParent", first->GetParent(IID_PPV_ARGS(&parent)));
    result("a wrong interface", first->QueryInterface(__uuidof(ID3D11Device), (void **)&output));
    parent->Release(), second->Release(), first->Release();
    say("left: %lu", factory->Release());
}
