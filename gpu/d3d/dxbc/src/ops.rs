//! The instructions of models 4.0 to 5.1 (`D3D10_SB_OPCODE_TYPE`).

/// What the numbers an instruction reads are, for literals in the listing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reads {
    Float,
    Int,
    Double,
}

macro_rules! ops {
    ($($name:ident = $n:literal, $text:literal, $to:literal, $from:literal, $reads:ident;)*) => {
        #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
        #[repr(u16)]
        pub enum Opcode { $($name = $n,)* }

        impl Opcode {
            /// Every one, by number.
            pub const ALL: &[Opcode] = &[$(Opcode::$name,)*];

            pub fn from_number(n: u32) -> Option<Opcode> {
                match n { $($n => Some(Opcode::$name),)* _ => None }
            }

            /// As Microsoft's listings call it.
            pub fn name(self) -> &'static str {
                match self { $(Opcode::$name => $text,)* }
            }

            /// Operands written and operands read.
            pub fn operands(self) -> (usize, usize) {
                match self { $(Opcode::$name => ($to, $from),)* }
            }

            pub fn reads(self) -> Reads {
                match self { $(Opcode::$name => Reads::$reads,)* }
            }

            /// Whether it reads unsigned numbers. A minus sign before one means
            /// nothing: Microsoft's compiler never writes it, WARP ignores it.
            pub fn reads_unsigned(self) -> bool {
                use Opcode::*;
                matches!(self, UShr | UGe | ULt | UMax | UMin | UDiv | UMul | UMad | UAddC | USubB | UtoF | Ubfe | Bfi | BfRev | CountBits | FirstBitHi | FirstBitShi | F16toF32)
            }
        }
    };
}

// Declarations (88 to 106 and others) are no instructions here: `Declare` has them.
ops! {
    Add = 0, "add", 1, 2, Float;
    And = 1, "and", 1, 2, Int;
    Break = 2, "break", 0, 0, Int;
    BreakC = 3, "breakc", 0, 1, Int;
    Call = 4, "call", 0, 1, Int;
    CallC = 5, "callc", 0, 2, Int;
    Case = 6, "case", 0, 1, Int;
    Continue = 7, "continue", 0, 0, Int;
    ContinueC = 8, "continuec", 0, 1, Int;
    Cut = 9, "cut", 0, 0, Int;
    Default = 10, "default", 0, 0, Int;
    DerivRtx = 11, "deriv_rtx", 1, 1, Float;
    DerivRty = 12, "deriv_rty", 1, 1, Float;
    Discard = 13, "discard", 0, 1, Int;
    Div = 14, "div", 1, 2, Float;
    Dp2 = 15, "dp2", 1, 2, Float;
    Dp3 = 16, "dp3", 1, 2, Float;
    Dp4 = 17, "dp4", 1, 2, Float;
    Else = 18, "else", 0, 0, Int;
    Emit = 19, "emit", 0, 0, Int;
    EmitThenCut = 20, "emitthencut", 0, 0, Int;
    EndIf = 21, "endif", 0, 0, Int;
    EndLoop = 22, "endloop", 0, 0, Int;
    EndSwitch = 23, "endswitch", 0, 0, Int;
    Eq = 24, "eq", 1, 2, Float;
    Exp = 25, "exp", 1, 1, Float;
    Frc = 26, "frc", 1, 1, Float;
    FtoI = 27, "ftoi", 1, 1, Float;
    FtoU = 28, "ftou", 1, 1, Float;
    Ge = 29, "ge", 1, 2, Float;
    IAdd = 30, "iadd", 1, 2, Int;
    If = 31, "if", 0, 1, Int;
    IEq = 32, "ieq", 1, 2, Int;
    IGe = 33, "ige", 1, 2, Int;
    ILt = 34, "ilt", 1, 2, Int;
    IMad = 35, "imad", 1, 3, Int;
    IMax = 36, "imax", 1, 2, Int;
    IMin = 37, "imin", 1, 2, Int;
    IMul = 38, "imul", 2, 2, Int;
    INe = 39, "ine", 1, 2, Int;
    INeg = 40, "ineg", 1, 1, Int;
    IShl = 41, "ishl", 1, 2, Int;
    IShr = 42, "ishr", 1, 2, Int;
    ItoF = 43, "itof", 1, 1, Int;
    Label = 44, "label", 0, 1, Int;
    Ld = 45, "ld", 1, 2, Int;
    LdMs = 46, "ldms", 1, 3, Int;
    Log = 47, "log", 1, 1, Float;
    Loop = 48, "loop", 0, 0, Int;
    Lt = 49, "lt", 1, 2, Float;
    Mad = 50, "mad", 1, 3, Float;
    Min = 51, "min", 1, 2, Float;
    Max = 52, "max", 1, 2, Float;
    Mov = 54, "mov", 1, 1, Float;
    MovC = 55, "movc", 1, 3, Float;
    Mul = 56, "mul", 1, 2, Float;
    Ne = 57, "ne", 1, 2, Float;
    Nop = 58, "nop", 0, 0, Int;
    Not = 59, "not", 1, 1, Int;
    Or = 60, "or", 1, 2, Int;
    ResInfo = 61, "resinfo", 1, 2, Int;
    Ret = 62, "ret", 0, 0, Int;
    RetC = 63, "retc", 0, 1, Int;
    RoundNe = 64, "round_ne", 1, 1, Float;
    RoundNi = 65, "round_ni", 1, 1, Float;
    RoundPi = 66, "round_pi", 1, 1, Float;
    RoundZ = 67, "round_z", 1, 1, Float;
    Rsq = 68, "rsq", 1, 1, Float;
    Sample = 69, "sample", 1, 3, Float;
    SampleC = 70, "sample_c", 1, 4, Float;
    SampleCLz = 71, "sample_c_lz", 1, 4, Float;
    SampleL = 72, "sample_l", 1, 4, Float;
    SampleD = 73, "sample_d", 1, 5, Float;
    SampleB = 74, "sample_b", 1, 4, Float;
    Sqrt = 75, "sqrt", 1, 1, Float;
    Switch = 76, "switch", 0, 1, Int;
    SinCos = 77, "sincos", 2, 1, Float;
    UDiv = 78, "udiv", 2, 2, Int;
    ULt = 79, "ult", 1, 2, Int;
    UGe = 80, "uge", 1, 2, Int;
    UMul = 81, "umul", 2, 2, Int;
    UMad = 82, "umad", 1, 3, Int;
    UMax = 83, "umax", 1, 2, Int;
    UMin = 84, "umin", 1, 2, Int;
    UShr = 85, "ushr", 1, 2, Int;
    UtoF = 86, "utof", 1, 1, Int;
    Xor = 87, "xor", 1, 2, Int;
    Lod = 108, "lod", 1, 3, Float;
    Gather4 = 109, "gather4", 1, 3, Float;
    SamplePos = 110, "samplepos", 1, 2, Int;
    SampleInfo = 111, "sampleinfo", 1, 1, Int;
    HsDecls = 113, "hs_decls", 0, 0, Int;
    HsControlPointPhase = 114, "hs_control_point_phase", 0, 0, Int;
    HsForkPhase = 115, "hs_fork_phase", 0, 0, Int;
    HsJoinPhase = 116, "hs_join_phase", 0, 0, Int;
    EmitStream = 117, "emit_stream", 0, 1, Int;
    CutStream = 118, "cut_stream", 0, 1, Int;
    EmitThenCutStream = 119, "emitthencut_stream", 0, 1, Int;
    InterfaceCall = 120, "fcall", 0, 1, Int;
    BufInfo = 121, "bufinfo", 1, 1, Int;
    DerivRtxCoarse = 122, "deriv_rtx_coarse", 1, 1, Float;
    DerivRtxFine = 123, "deriv_rtx_fine", 1, 1, Float;
    DerivRtyCoarse = 124, "deriv_rty_coarse", 1, 1, Float;
    DerivRtyFine = 125, "deriv_rty_fine", 1, 1, Float;
    Gather4C = 126, "gather4_c", 1, 4, Float;
    Gather4Po = 127, "gather4_po", 1, 4, Float;
    Gather4PoC = 128, "gather4_po_c", 1, 5, Float;
    Rcp = 129, "rcp", 1, 1, Float;
    F32toF16 = 130, "f32tof16", 1, 1, Float;
    F16toF32 = 131, "f16tof32", 1, 1, Int;
    UAddC = 132, "uaddc", 2, 2, Int;
    USubB = 133, "usubb", 2, 2, Int;
    CountBits = 134, "countbits", 1, 1, Int;
    FirstBitHi = 135, "firstbit_hi", 1, 1, Int;
    FirstBitLo = 136, "firstbit_lo", 1, 1, Int;
    FirstBitShi = 137, "firstbit_shi", 1, 1, Int;
    Ubfe = 138, "ubfe", 1, 3, Int;
    Ibfe = 139, "ibfe", 1, 3, Int;
    Bfi = 140, "bfi", 1, 4, Int;
    BfRev = 141, "bfrev", 1, 1, Int;
    SwapC = 142, "swapc", 2, 3, Float;
    LdUavTyped = 163, "ld_uav_typed", 1, 2, Int;
    StoreUavTyped = 164, "store_uav_typed", 1, 2, Int;
    LdRaw = 165, "ld_raw", 1, 2, Int;
    StoreRaw = 166, "store_raw", 1, 2, Int;
    LdStructured = 167, "ld_structured", 1, 3, Int;
    StoreStructured = 168, "store_structured", 1, 3, Int;
    AtomicAnd = 169, "atomic_and", 1, 2, Int;
    AtomicOr = 170, "atomic_or", 1, 2, Int;
    AtomicXor = 171, "atomic_xor", 1, 2, Int;
    AtomicCmpStore = 172, "atomic_cmp_store", 1, 3, Int;
    AtomicIAdd = 173, "atomic_iadd", 1, 2, Int;
    AtomicIMax = 174, "atomic_imax", 1, 2, Int;
    AtomicIMin = 175, "atomic_imin", 1, 2, Int;
    AtomicUMax = 176, "atomic_umax", 1, 2, Int;
    AtomicUMin = 177, "atomic_umin", 1, 2, Int;
    ImmAtomicAlloc = 178, "imm_atomic_alloc", 2, 0, Int;
    ImmAtomicConsume = 179, "imm_atomic_consume", 2, 0, Int;
    ImmAtomicIAdd = 180, "imm_atomic_iadd", 2, 2, Int;
    ImmAtomicAnd = 181, "imm_atomic_and", 2, 2, Int;
    ImmAtomicOr = 182, "imm_atomic_or", 2, 2, Int;
    ImmAtomicXor = 183, "imm_atomic_xor", 2, 2, Int;
    ImmAtomicExch = 184, "imm_atomic_exch", 2, 2, Int;
    ImmAtomicCmpExch = 185, "imm_atomic_cmp_exch", 2, 3, Int;
    ImmAtomicIMax = 186, "imm_atomic_imax", 2, 2, Int;
    ImmAtomicIMin = 187, "imm_atomic_imin", 2, 2, Int;
    ImmAtomicUMax = 188, "imm_atomic_umax", 2, 2, Int;
    ImmAtomicUMin = 189, "imm_atomic_umin", 2, 2, Int;
    Sync = 190, "sync", 0, 0, Int;
    DAdd = 191, "dadd", 1, 2, Double;
    DMax = 192, "dmax", 1, 2, Double;
    DMin = 193, "dmin", 1, 2, Double;
    DMul = 194, "dmul", 1, 2, Double;
    DEq = 195, "deq", 1, 2, Double;
    DGe = 196, "dge", 1, 2, Double;
    DLt = 197, "dlt", 1, 2, Double;
    DNe = 198, "dne", 1, 2, Double;
    DMov = 199, "dmov", 1, 1, Double;
    DMovC = 200, "dmovc", 1, 3, Double;
    DtoF = 201, "dtof", 1, 1, Double;
    FtoD = 202, "ftod", 1, 1, Float;
    EvalSnapped = 203, "eval_snapped", 1, 2, Int;
    EvalSampleIndex = 204, "eval_sample_index", 1, 2, Int;
    EvalCentroid = 205, "eval_centroid", 1, 1, Int;
    Abort = 207, "abort", 0, 0, Int;
    DebugBreak = 208, "debugBreak", 0, 0, Int;
    DDiv = 210, "ddiv", 1, 2, Double;
    DFma = 211, "dfma", 1, 3, Double;
    DRcp = 212, "drcp", 1, 1, Double;
    Msad = 213, "msad", 1, 3, Int;
    DtoI = 214, "dtoi", 1, 1, Double;
    DtoU = 215, "dtou", 1, 1, Double;
    ItoD = 216, "itod", 1, 1, Int;
    UtoD = 217, "utod", 1, 1, Int;
    Gather4S = 219, "gather4_s", 2, 3, Float;
    Gather4CS = 220, "gather4_c_s", 2, 4, Float;
    Gather4PoS = 221, "gather4_po_s", 2, 4, Float;
    Gather4PoCS = 222, "gather4_po_c_s", 2, 5, Float;
    LdS = 223, "ld_s", 2, 2, Int;
    LdMsS = 224, "ldms_s", 2, 3, Int;
    LdUavTypedS = 225, "ld_uav_typed_s", 2, 2, Int;
    LdRawS = 226, "ld_raw_s", 2, 2, Int;
    LdStructuredS = 227, "ld_structured_s", 2, 3, Int;
    SampleLS = 228, "sample_l_s", 2, 4, Float;
    SampleCLzS = 229, "sample_c_lz_s", 2, 4, Float;
    SampleClS = 230, "sample_cl_s", 2, 4, Float;
    SampleBClS = 231, "sample_b_cl_s", 2, 5, Float;
    SampleDClS = 232, "sample_d_cl_s", 2, 6, Float;
    SampleCClS = 233, "sample_c_cl_s", 2, 5, Float;
    CheckAccessFullyMapped = 234, "check_access_fully_mapped", 1, 1, Int;
}
