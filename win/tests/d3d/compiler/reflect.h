// Everything a shader's reflection says, through every method of the
// interfaces of Direct3D 11 and 12.
#pragma once
#include "compiler.h"

namespace reflect {

inline const char *text(const char *s) { return s ? s : "(null)"; }

// ---- Types ----------------------------------------------------------------

template <class Desc, class Type> void type(Type *t, const char *name, int depth, vector<Type *> &seen) {
    Desc d = {};
    HRESULT code = t->GetDesc(&d);
    say("%*s%s: %08lx class %d type %d %ux%u [%u] {%u} at %u, %s", 2 * depth, "", name, code, d.Class, d.Type, d.Rows, d.Columns, d.Elements, d.Members, d.Offset, text(d.Name));
    Type *sub = t->GetSubType(), *base = t->GetBaseClass();
    say("%*s sub %d base %d interfaces %u, itself %08lx", 2 * depth, "", sub != nullptr, base != nullptr, t->GetNumInterfaces(), t->IsEqual(t));
    if (seen.size() < 12) seen.push_back(t);
    if (sub) {
        Desc of = {};
        HRESULT there = sub->GetDesc(&of);
        say("%*s sub: %08lx class %d type %d, %s", 2 * depth, "", there, of.Class, of.Type, text(of.Name));
    }
    for (UINT i = 0; SUCCEEDED(code) && i < d.Members; i++) {
        const char *member = t->GetMemberTypeName(i);
        type<Desc>(t->GetMemberTypeByIndex(i), text(member), depth + 1, seen);
        say("%*sby name the same: %d", 2 * depth, "", member && t->GetMemberTypeByName(member) == t->GetMemberTypeByIndex(i));
    }
}

// ---- Variables and buffers --------------------------------------------------

inline void default_value(const void *bytes, UINT size) {
    if (bytes) say("    starts as %08x", sum(bytes, size));
}

template <class Desc, class TypeDesc, class Variable, class Type> void variable(Variable *v, vector<Type *> &seen) {
    Desc d = {};
    HRESULT code = v->GetDesc(&d);
    say("  %s: %08lx at %u, %u bytes, flags %x, textures %u %u samplers %u %u, slot %u", text(d.Name), code, d.StartOffset, d.Size, d.uFlags, d.StartTexture, d.TextureSize, d.StartSampler, d.SamplerSize, v->GetInterfaceSlot(0));
    default_value(d.DefaultValue, d.Size);
    if (v->GetType()) type<TypeDesc>(v->GetType(), "type", 2, seen);
    else say("    no type");
}

template <class Desc> void buffer(HRESULT code, const Desc &d) {
    say(" buffer %s: %08lx type %d, %u variables, %u bytes, flags %x", text(d.Name), code, d.Type, d.Variables, d.Size, d.uFlags);
}

// ---- What is bound, and signatures ------------------------------------------

inline void bound(HRESULT code, const D3D11_SHADER_INPUT_BIND_DESC &d) {
    say(" bound %s: %08lx type %d at %u, %u, flags %x returns %d dimension %d samples %u", text(d.Name), code, d.Type, d.BindPoint, d.BindCount, d.uFlags, d.ReturnType, d.Dimension, d.NumSamples);
}
inline void bound(HRESULT code, const D3D12_SHADER_INPUT_BIND_DESC &d) {
    say(" bound %s: %08lx type %d at %u, %u, flags %x returns %d dimension %d samples %u, space %u id %u", text(d.Name), code, d.Type, d.BindPoint, d.BindCount, d.uFlags, d.ReturnType, d.Dimension, d.NumSamples, d.Space, d.uID);
}

template <class Desc> void parameter(const char *what, HRESULT code, const Desc &d) {
    say(" %s %s%u: %08lx register %d system %d type %d masks %x %x stream %u precision %d", what, text(d.SemanticName), d.SemanticIndex, code, int(d.Register), d.SystemValueType, d.ComponentType, d.Mask, d.ReadWriteMask, d.Stream, d.MinPrecision);
}

// ---- Whole shaders ----------------------------------------------------------

template <class Desc> void counts(const Desc &d) {
    say(" version %x flags %x buffers %u bound %u in %u out %u", d.Version, d.Flags, d.ConstantBuffers, d.BoundResources, d.InputParameters, d.OutputParameters);
    say(" instructions %u temps %u arrays %u defs %u dcls %u", d.InstructionCount, d.TempRegisterCount, d.TempArrayCount, d.DefCount, d.DclCount);
    say(" textures %u %u %u %u %u", d.TextureNormalInstructions, d.TextureLoadInstructions, d.TextureCompInstructions, d.TextureBiasInstructions, d.TextureGradientInstructions);
    say(" float %u int %u uint %u flow %u %u macros %u arrays %u cuts %u emits %u", d.FloatInstructionCount, d.IntInstructionCount, d.UintInstructionCount, d.StaticFlowControlCount, d.DynamicFlowControlCount, d.MacroInstructionCount, d.ArrayInstructionCount, d.CutInstructionCount, d.EmitInstructionCount);
    say(" gs %d %u", d.GSOutputTopology, d.GSMaxOutputVertexCount);
}

template <class R> struct Of;
template <> struct Of<ID3D11ShaderReflection> {
    using Shader = D3D11_SHADER_DESC;
    using Buffer = D3D11_SHADER_BUFFER_DESC;
    using Variable = D3D11_SHADER_VARIABLE_DESC;
    using Type = D3D11_SHADER_TYPE_DESC;
    using Bound = D3D11_SHADER_INPUT_BIND_DESC;
    using Parameter = D3D11_SIGNATURE_PARAMETER_DESC;
    using ConstantBuffer = ID3D11ShaderReflectionConstantBuffer;
    using Types = ID3D11ShaderReflectionType;
};
template <> struct Of<ID3D12ShaderReflection> {
    using Shader = D3D12_SHADER_DESC;
    using Buffer = D3D12_SHADER_BUFFER_DESC;
    using Variable = D3D12_SHADER_VARIABLE_DESC;
    using Type = D3D12_SHADER_TYPE_DESC;
    using Bound = D3D12_SHADER_INPUT_BIND_DESC;
    using Parameter = D3D12_SIGNATURE_PARAMETER_DESC;
    using ConstantBuffer = ID3D12ShaderReflectionConstantBuffer;
    using Types = ID3D12ShaderReflectionType;
};

template <class R> void shader(R *r, bool creator) {
    typename Of<R>::Shader d = {};
    result(" GetDesc", r->GetDesc(&d));
    counts(d);
    if (creator) say(" by %s", text(d.Creator));
    say(" primitive %d patch %u instances %u points %u hs %d %d %d", d.InputPrimitive, d.PatchConstantParameters, d.cGSInstanceCount, d.cControlPoints, d.HSOutputPrimitive, d.HSPartitioning, d.TessellatorDomain);
    say(" barriers %u interlocked %u stores %u", d.cBarrierInstructions, d.cInterlockedInstructions, d.cTextureStoreInstructions);
    vector<typename Of<R>::Types *> seen;
    for (UINT b = 0; b <= d.ConstantBuffers; b++) {
        auto *c = r->GetConstantBufferByIndex(b);
        typename Of<R>::Buffer of = {};
        HRESULT code = c->GetDesc(&of);
        buffer(code, of);
        for (UINT i = 0; i < of.Variables; i++) {
            auto *v = c->GetVariableByIndex(i);
            variable<typename Of<R>::Variable, typename Of<R>::Type>(v, seen);
            typename Of<R>::Variable what = {};
            v->GetDesc(&what);
            if (what.Name) say("   by name the same: %d %d, its buffer: %d", v == c->GetVariableByName(what.Name), v == r->GetVariableByName(what.Name), v->GetBuffer() == c);
        }
        if (of.Name) say("  by name the same: %d", c == r->GetConstantBufferByName(of.Name));
    }
    string equal;
    for (auto *a : seen) {
        for (auto *b : seen) equal += a->IsEqual(b) == S_OK ? '1' : '0';
        equal += ' ';
    }
    say(" equal: %s", equal.c_str());
    for (UINT i = 0; i <= d.BoundResources; i++) {
        typename Of<R>::Bound of = {}, named = {};
        HRESULT code = r->GetResourceBindingDesc(i, &of);
        bound(code, of);
        if (of.Name) {
            code = r->GetResourceBindingDescByName(of.Name, &named);
            say("  by name: %08lx the same %d", code, of.Type == named.Type && of.BindPoint == named.BindPoint);
        }
    }
    for (UINT i = 0; i <= d.InputParameters; i++) {
        typename Of<R>::Parameter of = {};
        HRESULT code = r->GetInputParameterDesc(i, &of);
        parameter("in", code, of);
    }
    for (UINT i = 0; i <= d.OutputParameters; i++) {
        typename Of<R>::Parameter of = {};
        HRESULT code = r->GetOutputParameterDesc(i, &of);
        parameter("out", code, of);
    }
    for (UINT i = 0; i <= d.PatchConstantParameters; i++) {
        typename Of<R>::Parameter of = {};
        HRESULT code = r->GetPatchConstantParameterDesc(i, &of);
        parameter("patch", code, of);
    }
    UINT x = 7, y = 7, z = 7;
    D3D_FEATURE_LEVEL level = {};
    HRESULT code = r->GetMinFeatureLevel(&level);
    UINT threads = r->GetThreadGroupSize(&x, &y, &z);
    say(" mov %u movc %u conversions %u bitwise %u primitive %d samples %d", r->GetMovInstructionCount(), r->GetMovcInstructionCount(), r->GetConversionInstructionCount(), r->GetBitwiseInstructionCount(), r->GetGSInputPrimitive(), r->IsSampleFrequencyShader());
    say(" slots %u level %08lx %x threads %u: %u %u %u needs %llx", r->GetNumInterfaceSlots(), code, level, threads, x, y, z, (unsigned long long)r->GetRequiresFlags());
}

// `creator`: whether to say who made it. This DLL knows Direct3D 10's
// interfaces no more.
inline void all(const void *code, size_t size, bool creator) {
    ID3D11ShaderReflection *eleven = nullptr;
    ID3D12ShaderReflection *twelve = nullptr;
    void *ten = nullptr;
    if (SUCCEEDED(result("11", D3DReflect(code, size, IID_ID3D11ShaderReflection, (void **)&eleven)))) shader(eleven, creator), say(" left %lu", eleven->Release());
    if (SUCCEEDED(result("12", D3DReflect(code, size, IID_ID3D12ShaderReflection, (void **)&twelve)))) shader(twelve, creator), say(" left %lu", twelve->Release());
    result("10", D3DReflect(code, size, IID_ID3D10ShaderReflection, &ten));
    result("10.1", D3DReflect(code, size, IID_ID3D10ShaderReflection1, &ten));
}

} // namespace reflect

// All of one of the program's shaders.
#define ALL(name) say("== %s", #name), reflect::all(name, sizeof name, true)
