// All that reflection and disassembly say of shaders of every stage.
// waits: 122
// shader: classes ps_5_0
// shader: pixels ps_5_0
// shader: compute cs_5_0
// shader: points gs_5_0
// shader: hull hs_5_0
// shader: domain ds_5_0
#include "reflect.h"
#include <shaders.h>

// What there is not, and what classes are to their bases and interfaces.
static void about(const char *what, ID3D11ShaderReflectionType *t) {
    D3D11_SHADER_TYPE_DESC d = {};
    HRESULT code = t->GetDesc(&d);
    say("%s: %08lx %s, without room %08lx", what, code, reflect::text(d.Name), t->GetDesc(nullptr));
    ID3D11ShaderReflectionType *none = t->GetMemberTypeByIndex(99), *base = t->GetBaseClass(), *face = t->GetInterfaceByIndex(0);
    say("  no member: %08lx, by name the same %d, without a name %d, its own %d, called %s", none->GetDesc(&d), none == t->GetMemberTypeByName("nobody"), none == t->GetMemberTypeByName(nullptr), none == none->GetMemberTypeByIndex(0), reflect::text(t->GetMemberTypeName(99)));
    say("  equal to it: %08lx %08lx %08lx", t->IsEqual(none), none->IsEqual(t), none->IsEqual(none));
    say("  of its own type %08lx, implements itself %08lx", t->IsOfType(t), t->ImplementsInterface(t));
    if (base) say("  of its base's %08lx, the base of its %08lx, implements it %08lx", t->IsOfType(base), base->IsOfType(t), t->ImplementsInterface(base));
    say("  interface: %08lx, implements it %08lx, is of it %08lx", face->GetDesc(&d), t->ImplementsInterface(face), t->IsOfType(face));
}

static void beyond() {
    say("== what there is not");
    ID3D11ShaderReflection *r = nullptr;
    need("D3DReflect", D3DReflect(classes, sizeof classes, IID_ID3D11ShaderReflection, (void **)&r));
    ID3D11ShaderReflectionConstantBuffer *none = r->GetConstantBufferByIndex(99);
    D3D11_SHADER_BUFFER_DESC b = {};
    D3D11_SHADER_VARIABLE_DESC v = {};
    say("buffer: %08lx, by name the same %d, without a name %d", none->GetDesc(&b), none == r->GetConstantBufferByName("nobody"), none == r->GetConstantBufferByName(nullptr));
    ID3D11ShaderReflectionVariable *nothing = r->GetVariableByName("nobody");
    say("variable: %08lx, the same %d %d %d, its buffer the same %d, slot %x", nothing->GetDesc(&v), nothing == none->GetVariableByIndex(0), nothing == none->GetVariableByName("a"), nothing == r->GetVariableByName(nullptr), nothing->GetBuffer() == none, nothing->GetInterfaceSlot(0));
    say("without room: %08lx %08lx %08lx", r->GetDesc(nullptr), r->GetConstantBufferByIndex(0)->GetDesc(nullptr), r->GetConstantBufferByIndex(0)->GetVariableByIndex(0)->GetDesc(nullptr));
    say("without room: %08lx %08lx %08lx %u", r->GetResourceBindingDesc(0, nullptr), r->GetInputParameterDesc(0, nullptr), r->GetMinFeatureLevel(nullptr), r->GetThreadGroupSize(nullptr, nullptr, nullptr));
    D3D11_SHADER_INPUT_BIND_DESC at = {};
    for (const char *name : {"plain", "mixed.map", "mixed.more", "mixed.more[1]", "mixed.more[0]", "$Globals"}) result(name, r->GetResourceBindingDescByName(name, &at));
    about("nobody", nothing->GetType());
    for (UINT i = 0; SUCCEEDED(r->GetConstantBufferByIndex(i)->GetDesc(&b)); i++)
        for (UINT n = 0; n < b.Variables; n++) {
            ID3D11ShaderReflectionVariable *one = r->GetConstantBufferByIndex(i)->GetVariableByIndex(n);
            one->GetDesc(&v);
            say("%s: slots %x %x %x", v.Name, one->GetInterfaceSlot(0), one->GetInterfaceSlot(1), one->GetInterfaceSlot(2));
            about(v.Name, one->GetType());
        }
    say("== its interfaces");
    void *other = nullptr;
    for (const IID *iid : {&IID_IUnknown, &IID_ID3D11ShaderReflection, &IID_ID3D12ShaderReflection, &IID_ID3D10ShaderReflection, &IID_ID3D11Device})
        if (SUCCEEDED(result("QueryInterface", r->QueryInterface(*iid, &other)))) say("left %lu", ((IUnknown *)other)->Release());
    say("left %lu", r->Release());
}

int main() {
    ALL(classes), ALL(pixels), ALL(compute), ALL(points), ALL(hull), ALL(domain);
    beyond();
    LISTING(pixels), LISTING(compute), LISTING(points), LISTING(hull), LISTING(domain);
}
