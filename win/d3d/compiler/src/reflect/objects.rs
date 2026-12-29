//! The interfaces of reflection. The parts of a shader have no counts and live
//! as long as it does. What a program asks for in vain is an object too, whose
//! every method fails: the last one of each list.
//!
//! Direct3D 12's interfaces of the parts have the methods and structures of
//! Direct3D 11's, so one face serves both (a test holds them together).

use super::read::{Name, Parameter, Reflection, stat};
use alloc::vec::Vec;
use core::ffi::{CStr, c_void};
use core::ptr::null;
use opos_com::{E_FAIL, E_INVALIDARG, Guid, S_OK};
use opos_d3d_abi::d3d11::{D3D11_SHADER_BUFFER_DESC, D3D11_SHADER_DESC, D3D11_SHADER_INPUT_BIND_DESC, D3D11_SHADER_TYPE_DESC, D3D11_SHADER_VARIABLE_DESC, D3D11_SIGNATURE_PARAMETER_DESC};
use opos_d3d_abi::d3d11::{ID3D11ShaderReflection, ID3D11ShaderReflectionConstantBuffer, ID3D11ShaderReflectionType, ID3D11ShaderReflectionVariable};
use opos_d3d_abi::d3d12::{D3D12_SHADER_DESC, D3D12_SHADER_INPUT_BIND_DESC, D3D12_SIGNATURE_PARAMETER_DESC, ID3D12ShaderReflection};
use opos_d3d_abi::{BOOL, Counts, Face, Held, Object, object};

const S_FALSE: i32 = 1;
/// The name of a member there is not.
const INVALID: &CStr = c"$Invalid";
/// D3D_SVF_INTERFACE_POINTER.
const IS_INTERFACE: u32 = 4;

pub(super) struct Shader {
    eleven: Face<ID3D11ShaderReflection::Table>,
    twelve: Face<ID3D12ShaderReflection::Table>,
    counts: Counts,
    said: Reflection,
    buffers: Vec<Part<Buffer>>,
    variables: Vec<Part<Variable>>,
    /// [`Reflection::kinds`], then [`Reflection::members`].
    types: Vec<Part<Type>>,
}

/// A part of a shader: which one of its list.
struct Part<K: Of> {
    face: Face<K::Table>,
    shader: *const Shader,
    n: usize,
}

/// Which list, and the table of its parts.
trait Of: Sized + 'static {
    type Table: 'static;
    const TABLE: &'static Self::Table;
}

struct Buffer;
struct Variable;
struct Type;

impl Of for Buffer {
    type Table = ID3D11ShaderReflectionConstantBuffer::Table;
    const TABLE: &'static Self::Table = &ID3D11ShaderReflectionConstantBuffer::Of::<Part<Buffer>>::TABLE;
}
impl Of for Variable {
    type Table = ID3D11ShaderReflectionVariable::Table;
    const TABLE: &'static Self::Table = &ID3D11ShaderReflectionVariable::Of::<Part<Variable>>::TABLE;
}
impl Of for Type {
    type Table = ID3D11ShaderReflectionType::Table;
    const TABLE: &'static Self::Table = &ID3D11ShaderReflectionType::Of::<Part<Type>>::TABLE;
}

impl<K: Of> Part<K> {
    /// `count` parts, and the one that stands for all others.
    fn list(shader: *const Shader, count: usize) -> Vec<Part<K>> {
        let mut all = Vec::with_capacity(count + 1);
        let first: *const Part<K> = all.as_ptr();
        // Their addresses stay: the list never grows beyond its room.
        all.extend((0..=count).map(|n| Part { face: Face::new(K::TABLE, first.wrapping_add(n).cast()), shader, n }));
        all
    }

    fn shader(&self) -> &Shader {
        // SAFETY: a part goes with its shader.
        unsafe { &*self.shader }
    }
}

impl<K: Of> Object for Part<K> {
    fn counts(&self) -> &Counts {
        &self.shader().counts
    }

    fn query(&self, _: &Guid) -> Option<*mut c_void> {
        None
    }
}

/// The face of part `n`, or of the one that stands for all others.
fn face<K: Of>(list: &[Part<K>], n: Option<usize>) -> *mut c_void {
    (&raw const list[n.unwrap_or(usize::MAX).min(list.len() - 1)].face).cast_mut().cast()
}

/// Fills in a structure; `missing` where there is nothing to say or nowhere
/// to say it.
unsafe fn tell<T>(out: *mut T, what: Option<T>, missing: i32) -> i32 {
    match what {
        Some(what) if !out.is_null() => {
            // SAFETY: the caller's word: null, or room for it.
            unsafe { out.write(what) };
            S_OK
        }
        _ => missing,
    }
}

/// A program's text.
unsafe fn text<'a>(name: *const u8) -> Option<&'a CStr> {
    // SAFETY: the caller's word: null, or a text that ends in zero.
    (!name.is_null()).then(|| unsafe { CStr::from_ptr(name.cast()) })
}

impl Shader {
    pub(super) fn new(said: Reflection) -> Held<Shader> {
        Held::new(|at| Shader {
            eleven: Face::new(&ID3D11ShaderReflection::Of::<Shader>::TABLE, at),
            twelve: Face::new(&ID3D12ShaderReflection::Of::<Shader>::TABLE, at),
            counts: Counts::new(),
            buffers: Part::list(at.cast(), said.buffers.len()),
            variables: Part::list(at.cast(), said.variables.len()),
            types: Part::list(at.cast(), said.kinds.len() + said.members.len()),
            said,
        })
    }

    fn name(&self, name: Option<Name>) -> *const u8 {
        name.map_or(null(), |n| self.said.text(n).as_ptr().cast())
    }

    fn is(&self, name: Option<Name>, asked: &CStr) -> bool {
        name.is_some_and(|n| self.said.text(n) == asked)
    }

    /// The first variable of this name, from `within`.
    fn variable(&self, within: core::ops::Range<usize>, name: *const u8) -> *mut c_void {
        // SAFETY: a program's text.
        let asked = unsafe { text(name) };
        face(&self.variables, asked.and_then(|asked| within.into_iter().find(|&v| self.is(self.said.variables[v].name, asked))))
    }

    fn desc(&self) -> D3D11_SHADER_DESC {
        let (s, c) = (&self.said, &self.said.counts);
        D3D11_SHADER_DESC {
            Version: s.version,
            Creator: self.name(s.creator),
            Flags: s.flags,
            ConstantBuffers: s.buffers.len() as u32,
            BoundResources: s.bindings.len() as u32,
            InputParameters: s.inputs.len() as u32,
            OutputParameters: s.outputs.len() as u32,
            InstructionCount: c[stat::INSTRUCTIONS],
            TempRegisterCount: c[stat::TEMPS],
            TempArrayCount: c[stat::TEMP_ARRAYS],
            DefCount: c[stat::DEFS],
            DclCount: c[stat::DCLS],
            TextureNormalInstructions: c[stat::SAMPLES],
            TextureLoadInstructions: c[stat::LOADS],
            TextureCompInstructions: c[stat::COMPARES],
            TextureBiasInstructions: c[stat::BIASES],
            TextureGradientInstructions: c[stat::GRADIENTS],
            FloatInstructionCount: c[stat::FLOATS],
            IntInstructionCount: c[stat::INTS],
            UintInstructionCount: c[stat::UINTS],
            StaticFlowControlCount: c[stat::STATIC_FLOW],
            DynamicFlowControlCount: c[stat::DYNAMIC_FLOW],
            MacroInstructionCount: c[stat::MACROS],
            ArrayInstructionCount: c[stat::ARRAYS],
            CutInstructionCount: c[stat::CUTS],
            EmitInstructionCount: c[stat::EMITS],
            GSOutputTopology: c[stat::TOPOLOGY],
            GSMaxOutputVertexCount: c[stat::MOST_VERTICES],
            InputPrimitive: c[stat::INPUT_PRIMITIVE],
            PatchConstantParameters: s.patch.len() as u32,
            cGSInstanceCount: c[stat::INSTANCES],
            cControlPoints: c[stat::CONTROL_POINTS],
            HSOutputPrimitive: c[stat::HULL_OUTPUT],
            HSPartitioning: c[stat::PARTITIONING],
            TessellatorDomain: c[stat::DOMAIN],
            cBarrierInstructions: c[stat::BARRIERS],
            cInterlockedInstructions: c[stat::INTERLOCKED],
            cTextureStoreInstructions: c[stat::STORES],
        }
    }

    fn parameter(&self, p: &Parameter) -> D3D11_SIGNATURE_PARAMETER_DESC {
        D3D11_SIGNATURE_PARAMETER_DESC {
            SemanticName: self.name(Some(p.name)),
            SemanticIndex: p.index,
            Register: p.register,
            SystemValueType: p.system,
            ComponentType: p.component,
            Mask: p.mask,
            ReadWriteMask: p.used,
            Stream: p.stream,
            MinPrecision: p.precision,
        }
    }

    /// What is bound, in the older structure and what the newer one adds.
    fn bound(&self, n: usize) -> Option<(D3D11_SHADER_INPUT_BIND_DESC, [u32; 2])> {
        let b = self.said.bindings.get(n)?;
        let desc = D3D11_SHADER_INPUT_BIND_DESC { Name: self.name(b.name), Type: b.kind, BindPoint: b.at, BindCount: b.count, uFlags: b.flags, ReturnType: b.returns, Dimension: b.dimension, NumSamples: b.samples };
        Some((desc, [b.space, b.id]))
    }

    fn bound_as(&self, name: *const u8) -> usize {
        // SAFETY: a program's text.
        let asked = unsafe { text(name) };
        self.said.bindings.iter().position(|b| asked.is_some_and(|asked| self.is(b.name, asked))).unwrap_or(usize::MAX)
    }
}

impl Object for Shader {
    fn counts(&self) -> &Counts {
        &self.counts
    }

    fn query(&self, iid: &Guid) -> Option<*mut c_void> {
        self.eleven.answers(iid, ID3D11ShaderReflection::IIDS).or_else(|| self.twelve.answers(iid, ID3D12ShaderReflection::IIDS))
    }
}

macro_rules! shader {
    ($interface:ident, $shader:ident, $bound:ident, $parameter:ident, $binding:expr) => {
        impl $interface::Methods for Shader {
            unsafe fn GetDesc(&self, desc: *mut $shader) -> i32 {
                // SAFETY: the program's pointer; the structures are the same.
                unsafe { tell(desc.cast(), Some(self.desc()), E_FAIL) }
            }

            unsafe fn GetConstantBufferByIndex(&self, index: u32) -> *mut c_void {
                face(&self.buffers, Some(index as usize))
            }

            unsafe fn GetConstantBufferByName(&self, name: *const u8) -> *mut c_void {
                // SAFETY: a program's text.
                let asked = unsafe { text(name) };
                face(&self.buffers, asked.and_then(|asked| self.said.buffers.iter().position(|b| self.is(b.name, asked))))
            }

            unsafe fn GetResourceBindingDesc(&self, index: u32, desc: *mut $bound) -> i32 {
                // SAFETY: the program's pointer.
                unsafe { tell(desc, self.bound(index as usize).map($binding), E_INVALIDARG) }
            }

            unsafe fn GetInputParameterDesc(&self, index: u32, desc: *mut $parameter) -> i32 {
                // SAFETY: the program's pointer; the structures are the same.
                unsafe { tell(desc.cast(), self.said.inputs.get(index as usize).map(|p| self.parameter(p)), E_INVALIDARG) }
            }

            unsafe fn GetOutputParameterDesc(&self, index: u32, desc: *mut $parameter) -> i32 {
                // SAFETY: as above.
                unsafe { tell(desc.cast(), self.said.outputs.get(index as usize).map(|p| self.parameter(p)), E_INVALIDARG) }
            }

            unsafe fn GetPatchConstantParameterDesc(&self, index: u32, desc: *mut $parameter) -> i32 {
                // SAFETY: as above.
                unsafe { tell(desc.cast(), self.said.patch.get(index as usize).map(|p| self.parameter(p)), E_INVALIDARG) }
            }

            unsafe fn GetVariableByName(&self, name: *const u8) -> *mut c_void {
                self.variable(0..self.said.variables.len(), name)
            }

            unsafe fn GetResourceBindingDescByName(&self, name: *const u8, desc: *mut $bound) -> i32 {
                // SAFETY: the program's pointer.
                unsafe { tell(desc, self.bound(self.bound_as(name)).map($binding), E_INVALIDARG) }
            }

            unsafe fn GetMovInstructionCount(&self) -> u32 {
                self.said.counts[stat::MOVS]
            }

            unsafe fn GetMovcInstructionCount(&self) -> u32 {
                self.said.counts[stat::MOVCS]
            }

            unsafe fn GetConversionInstructionCount(&self) -> u32 {
                self.said.counts[stat::CONVERSIONS]
            }

            unsafe fn GetBitwiseInstructionCount(&self) -> u32 {
                self.said.counts[stat::BITWISE]
            }

            unsafe fn GetGSInputPrimitive(&self) -> u32 {
                self.said.counts[stat::INPUT_PRIMITIVE]
            }

            unsafe fn IsSampleFrequencyShader(&self) -> BOOL {
                BOOL(self.said.counts[stat::EACH_SAMPLE] as i32)
            }

            unsafe fn GetNumInterfaceSlots(&self) -> u32 {
                self.said.interface_slots
            }

            unsafe fn GetMinFeatureLevel(&self, level: *mut u32) -> i32 {
                // SAFETY: the program's pointer.
                unsafe { tell(level, Some(self.said.level), E_INVALIDARG) }
            }

            unsafe fn GetThreadGroupSize(&self, x: *mut u32, y: *mut u32, z: *mut u32) -> u32 {
                for (to, size) in [x, y, z].into_iter().zip(self.said.threads) {
                    // SAFETY: the program's pointers.
                    unsafe { tell(to, Some(size), S_OK) };
                }
                self.said.threads.iter().fold(1, |all, n| all.wrapping_mul(*n))
            }

            unsafe fn GetRequiresFlags(&self) -> u64 {
                self.said.needs
            }
        }
    };
}

shader!(ID3D11ShaderReflection, D3D11_SHADER_DESC, D3D11_SHADER_INPUT_BIND_DESC, D3D11_SIGNATURE_PARAMETER_DESC, |(b, _)| b);
shader!(ID3D12ShaderReflection, D3D12_SHADER_DESC, D3D12_SHADER_INPUT_BIND_DESC, D3D12_SIGNATURE_PARAMETER_DESC, |(b, [Space, uID])| D3D12_SHADER_INPUT_BIND_DESC {
    Name: b.Name,
    Type: b.Type,
    BindPoint: b.BindPoint,
    BindCount: b.BindCount,
    uFlags: b.uFlags,
    ReturnType: b.ReturnType,
    Dimension: b.Dimension,
    NumSamples: b.NumSamples,
    Space,
    uID,
});

impl ID3D11ShaderReflectionConstantBuffer::Methods for Part<Buffer> {
    unsafe fn GetDesc(&self, desc: *mut D3D11_SHADER_BUFFER_DESC) -> i32 {
        let s = self.shader();
        let what = s.said.buffers.get(self.n).map(|b| D3D11_SHADER_BUFFER_DESC { Name: s.name(b.name), Type: b.kind, Variables: b.variables.len() as u32, Size: b.size, uFlags: b.flags });
        // SAFETY: the program's pointer.
        unsafe { tell(desc, what, E_FAIL) }
    }

    unsafe fn GetVariableByIndex(&self, index: u32) -> *mut c_void {
        let s = self.shader();
        face(&s.variables, s.said.buffers.get(self.n).and_then(|b| b.variables.clone().nth(index as usize)))
    }

    unsafe fn GetVariableByName(&self, name: *const u8) -> *mut c_void {
        let s = self.shader();
        s.variable(s.said.buffers.get(self.n).map_or(0..0, |b| b.variables.clone()), name)
    }
}

impl ID3D11ShaderReflectionVariable::Methods for Part<Variable> {
    unsafe fn GetDesc(&self, desc: *mut D3D11_SHADER_VARIABLE_DESC) -> i32 {
        let s = self.shader();
        let what = s.said.variables.get(self.n).map(|v| D3D11_SHADER_VARIABLE_DESC {
            Name: s.name(v.name),
            StartOffset: v.offset,
            Size: v.size,
            uFlags: v.flags,
            DefaultValue: v.default.map_or(null(), |at| s.said.bytes()[at..].as_ptr()).cast_mut().cast(),
            StartTexture: v.resources[0],
            TextureSize: v.resources[1],
            StartSampler: v.resources[2],
            SamplerSize: v.resources[3],
        });
        // SAFETY: the program's pointer.
        unsafe { tell(desc, what, E_FAIL) }
    }

    unsafe fn GetType(&self) -> *mut c_void {
        let s = self.shader();
        face(&s.types, s.said.variables.get(self.n).map(|v| v.kind))
    }

    unsafe fn GetBuffer(&self) -> *mut c_void {
        let s = self.shader();
        face(&s.buffers, s.said.variables.get(self.n).map(|v| v.buffer))
    }

    unsafe fn GetInterfaceSlot(&self, index: u32) -> u32 {
        let said = &self.shader().said;
        let v = said.variables.get(self.n).filter(|v| v.flags & IS_INTERFACE != 0 && index < said.kinds[v.kind].elements.max(1));
        v.map_or(u32::MAX, |v| v.offset.wrapping_add(index))
    }
}

impl Part<Type> {
    /// Which of [`Reflection::kinds`], and its place in a structure.
    fn kind(&self) -> Option<(usize, u32)> {
        let said = &self.shader().said;
        match self.n.checked_sub(said.kinds.len()) {
            None => Some((self.n, 0)),
            Some(member) => said.members.get(member).map(|m| (m.kind, m.offset)),
        }
    }

    fn said(&self) -> Option<&super::Kind> {
        self.kind().map(|(k, _)| &self.shader().said.kinds[k])
    }

    /// The one it has, or none at all; the one that fails has itself.
    fn other(&self, which: impl Fn(&super::Kind) -> Option<usize>) -> *mut c_void {
        let types = &self.shader().types;
        match self.said().map(which) {
            None => face(types, None),
            Some(None) => core::ptr::null_mut(),
            other => face(types, other.flatten()),
        }
    }

    /// Asks something about this one and another.
    unsafe fn with(&self, other: *mut c_void, is: impl Fn(&Reflection, usize, usize) -> bool) -> i32 {
        let Some((own, _)) = self.kind() else { return E_FAIL };
        if other.is_null() {
            return E_FAIL;
        }
        // SAFETY: the program's pointer to another type of a shader; ours,
        // since nobody else makes such.
        let other = unsafe { object::<Part<Type>>(other) };
        let theirs = other.kind().filter(|_| core::ptr::eq(self.shader, other.shader));
        if theirs.is_some_and(|(theirs, _)| is(&self.shader().said, own, theirs)) { S_OK } else { S_FALSE }
    }
}

impl ID3D11ShaderReflectionType::Methods for Part<Type> {
    unsafe fn GetDesc(&self, desc: *mut D3D11_SHADER_TYPE_DESC) -> i32 {
        let s = self.shader();
        let what = self.kind().map(|(kind, offset)| {
            let k = &s.said.kinds[kind];
            D3D11_SHADER_TYPE_DESC { Class: k.class, Type: k.number, Rows: k.rows, Columns: k.columns, Elements: k.elements, Members: k.members.len() as u32, Offset: offset, Name: s.name(k.name) }
        });
        // SAFETY: the program's pointer.
        unsafe { tell(desc, what, E_FAIL) }
    }

    unsafe fn GetMemberTypeByIndex(&self, index: u32) -> *mut c_void {
        let s = self.shader();
        face(&s.types, self.said().and_then(|k| k.members.clone().nth(index as usize)).map(|m| s.said.kinds.len() + m))
    }

    unsafe fn GetMemberTypeByName(&self, name: *const u8) -> *mut c_void {
        let s = self.shader();
        // SAFETY: a program's text.
        let asked = unsafe { text(name) };
        let found = asked.and_then(|asked| self.said()?.members.clone().find(|&m| s.is(s.said.members[m].name, asked)));
        face(&s.types, found.map(|m| s.said.kinds.len() + m))
    }

    unsafe fn GetMemberTypeName(&self, index: u32) -> *const u8 {
        let s = self.shader();
        self.said().map_or(INVALID.as_ptr().cast(), |k| k.members.clone().nth(index as usize).map_or(null(), |m| s.name(s.said.members[m].name)))
    }

    unsafe fn IsEqual(&self, kind: *mut c_void) -> i32 {
        // SAFETY: the program's pointer.
        unsafe { self.with(kind, |_, a, b| a == b) }
    }

    unsafe fn GetSubType(&self) -> *mut c_void {
        self.other(|k| k.sub)
    }

    unsafe fn GetBaseClass(&self) -> *mut c_void {
        self.other(|k| k.base)
    }

    unsafe fn GetNumInterfaces(&self) -> u32 {
        self.said().map_or(0, |k| k.interfaces.len() as u32)
    }

    unsafe fn GetInterfaceByIndex(&self, index: u32) -> *mut c_void {
        face(&self.shader().types, self.said().and_then(|k| k.interfaces.get(index as usize).copied()))
    }

    unsafe fn IsOfType(&self, kind: *mut c_void) -> i32 {
        // SAFETY: the program's pointer. No type is its own base.
        unsafe { self.with(kind, |said, a, b| core::iter::successors(Some(a), |&k| said.kinds[k].base).any(|k| k == b)) }
    }

    unsafe fn ImplementsInterface(&self, base: *mut c_void) -> i32 {
        // SAFETY: the program's pointer.
        unsafe { self.with(base, |said, a, b| said.kinds[a].interfaces.contains(&b)) }
    }
}

#[cfg(test)]
mod tests {
    use opos_d3d_abi::d3d11::{ID3D11ShaderReflectionConstantBuffer, ID3D11ShaderReflectionType, ID3D11ShaderReflectionVariable};
    use opos_d3d_abi::d3d12::{ID3D12ShaderReflectionConstantBuffer, ID3D12ShaderReflectionType, ID3D12ShaderReflectionVariable};
    use opos_d3d_abi::{Passed, Slot};

    /// One face serves both, so both must be the same.
    #[test]
    fn the_parts_have_the_same_methods_in_both() {
        fn methods(slots: &[Slot], passed: &[&[Passed]]) -> std::vec::Vec<(std::string::String, usize, std::vec::Vec<(usize, bool)>)> {
            slots.iter().zip(passed).map(|(s, p)| (s.name.into(), s.slot, p.iter().map(|p| (p.bytes, p.float)).collect())).collect()
        }
        assert_eq!(methods(ID3D11ShaderReflectionType::SLOTS, ID3D11ShaderReflectionType::PASSED), methods(ID3D12ShaderReflectionType::SLOTS, ID3D12ShaderReflectionType::PASSED));
        assert_eq!(methods(ID3D11ShaderReflectionVariable::SLOTS, ID3D11ShaderReflectionVariable::PASSED), methods(ID3D12ShaderReflectionVariable::SLOTS, ID3D12ShaderReflectionVariable::PASSED));
        assert_eq!(methods(ID3D11ShaderReflectionConstantBuffer::SLOTS, ID3D11ShaderReflectionConstantBuffer::PASSED), methods(ID3D12ShaderReflectionConstantBuffer::SLOTS, ID3D12ShaderReflectionConstantBuffer::PASSED));
    }
}
