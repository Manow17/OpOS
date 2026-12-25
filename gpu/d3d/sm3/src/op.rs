//! The instructions of all shader models before 4: number, name, and which
//! models have them.

/// A model: 0x20 is 2.0. What Direct3D calls 2.x is 2.1.
pub type Model = u8;

/// First and last model that has it; `NO` for none.
type Span = (Model, Model);
const NO: Span = (1, 0);
const ALL: Span = (0x11, 0x3f);
const V2: Span = (0x20, 0x3f);
const X2: Span = (0x21, 0x3f);
const V3: Span = (0x30, 0x3f);
const OLD: Span = (0x11, 0x13);

macro_rules! operations {
    ($($name:ident = $code:literal $text:literal $vertex:ident $pixel:tt $form:ident $sources:literal,)*) => {
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
        pub enum Op { $($name = $code,)* }

        impl Op {
            pub const ALL: &[Op] = &[$(Op::$name,)*];

            pub fn from_code(code: u32) -> Option<Op> {
                match code { $($code => Some(Op::$name),)* _ => None }
            }

            pub fn name(self) -> &'static str {
                match self { $(Op::$name => $text,)* }
            }

            fn spans(self) -> [Span; 2] {
                match self { $(Op::$name => [$vertex, $pixel],)* }
            }

            /// Whether a register is written, and how many are read. Models
            /// differ in a few: [`Op::form`].
            fn usual(self) -> (bool, usize) {
                match self { $(Op::$name => (operations!(@ $form), $sources),)* }
            }
        }
    };
    (@ to) => { true };
    (@ go) => { false };
}

operations! {
    // name = number, text, vertex models, pixel models, writes, reads
    Nop = 0 "nop" ALL ALL go 0,
    Mov = 1 "mov" ALL ALL to 1,
    Add = 2 "add" ALL ALL to 2,
    Sub = 3 "sub" NO (0x11, 0x14) to 2,
    Mad = 4 "mad" ALL ALL to 3,
    Mul = 5 "mul" ALL ALL to 2,
    Rcp = 6 "rcp" ALL V2 to 1,
    Rsq = 7 "rsq" ALL V2 to 1,
    Dp3 = 8 "dp3" ALL ALL to 2,
    Dp4 = 9 "dp4" ALL (0x12, 0x3f) to 2,
    Min = 10 "min" ALL V2 to 2,
    Max = 11 "max" ALL V2 to 2,
    Slt = 12 "slt" ALL NO to 2,
    Sge = 13 "sge" ALL NO to 2,
    Exp = 14 "exp" ALL V2 to 1,
    Log = 15 "log" ALL V2 to 1,
    Lit = 16 "lit" ALL NO to 1,
    Dst = 17 "dst" ALL NO to 2,
    Lrp = 18 "lrp" V2 ALL to 3,
    Frc = 19 "frc" ALL V2 to 1,
    M4x4 = 20 "m4x4" ALL V2 to 2,
    M4x3 = 21 "m4x3" ALL V2 to 2,
    M3x4 = 22 "m3x4" ALL V2 to 2,
    M3x3 = 23 "m3x3" ALL V2 to 2,
    M3x2 = 24 "m3x2" ALL V2 to 2,
    Call = 25 "call" V2 X2 go 1,
    CallNz = 26 "callnz" V2 X2 go 2,
    Loop = 27 "loop" V2 V3 go 2,
    Ret = 28 "ret" V2 X2 go 0,
    EndLoop = 29 "endloop" V2 V3 go 0,
    Label = 30 "label" V2 X2 go 1,
    Dcl = 31 "dcl" ALL V2 to 0,
    Pow = 32 "pow" V2 V2 to 2,
    Crs = 33 "crs" V2 V2 to 2,
    Sgn = 34 "sgn" V2 NO to 3,
    Abs = 35 "abs" V2 V2 to 1,
    Nrm = 36 "nrm" V2 V2 to 1,
    SinCos = 37 "sincos" V2 V2 to 3,
    Rep = 38 "rep" V2 X2 go 1,
    EndRep = 39 "endrep" V2 X2 go 0,
    If = 40 "if" V2 X2 go 1,
    IfC = 41 "if" X2 X2 go 2,
    Else = 42 "else" V2 X2 go 0,
    EndIf = 43 "endif" V2 X2 go 0,
    Break = 44 "break" X2 X2 go 0,
    BreakC = 45 "break" X2 X2 go 2,
    MovA = 46 "mova" V2 NO to 1,
    DefB = 47 "defb" V2 X2 to 0,
    DefI = 48 "defi" V2 X2 to 0,
    TexCoord = 64 "texcoord" NO (0x11, 0x14) to 0,
    TexKill = 65 "texkill" NO ALL to 0,
    Tex = 66 "tex" NO ALL to 0,
    TexBem = 67 "texbem" NO OLD to 1,
    TexBemL = 68 "texbeml" NO OLD to 1,
    TexReg2Ar = 69 "texreg2ar" NO OLD to 1,
    TexReg2Gb = 70 "texreg2gb" NO OLD to 1,
    TexM3x2Pad = 71 "texm3x2pad" NO OLD to 1,
    TexM3x2Tex = 72 "texm3x2tex" NO OLD to 1,
    TexM3x3Pad = 73 "texm3x3pad" NO OLD to 1,
    TexM3x3Tex = 74 "texm3x3tex" NO OLD to 1,
    TexM3x3Spec = 76 "texm3x3spec" NO OLD to 2,
    TexM3x3VSpec = 77 "texm3x3vspec" NO OLD to 1,
    ExpP = 78 "expp" ALL NO to 1,
    LogP = 79 "logp" ALL NO to 1,
    Cnd = 80 "cnd" NO (0x11, 0x14) to 3,
    Def = 81 "def" ALL ALL to 0,
    TexReg2Rgb = 82 "texreg2rgb" NO (0x12, 0x13) to 1,
    TexDp3Tex = 83 "texdp3tex" NO (0x12, 0x13) to 1,
    TexM3x2Depth = 84 "texm3x2depth" NO (0x13, 0x13) to 1,
    TexDp3 = 85 "texdp3" NO (0x12, 0x13) to 1,
    TexM3x3 = 86 "texm3x3" NO (0x12, 0x13) to 1,
    TexDepth = 87 "texdepth" NO (0x14, 0x14) to 0,
    Cmp = 88 "cmp" NO (0x12, 0x3f) to 3,
    Bem = 89 "bem" NO (0x14, 0x14) to 2,
    Dp2Add = 90 "dp2add" NO V2 to 3,
    Dsx = 91 "dsx" NO X2 to 1,
    Dsy = 92 "dsy" NO X2 to 1,
    TexLdd = 93 "texldd" NO X2 to 4,
    SetP = 94 "setp" X2 X2 to 2,
    TexLdl = 95 "texldl" V3 V3 to 2,
    BreakP = 96 "break" X2 X2 go 1,
    Phase = 0xfffd "phase" NO (0x14, 0x14) go 0,
}

impl Op {
    pub fn exists(self, pixel: bool, model: Model) -> bool {
        let (first, last) = self.spans()[usize::from(pixel)];
        (first..=last).contains(&model)
    }

    /// Whether it writes a register, and how many it reads.
    pub fn form(self, model: Model) -> (bool, usize) {
        match self {
            Op::SinCos if model >= 0x30 => (true, 1),
            Op::TexCoord if model == 0x14 => (true, 1),
            Op::Tex if model == 0x14 => (true, 1),
            Op::Tex if model >= 0x20 => (true, 2),
            _ => self.usual(),
        }
    }

    /// Whether a block begins here.
    pub fn opens(self) -> bool {
        matches!(self, Op::If | Op::IfC | Op::Loop | Op::Rep)
    }

    /// Whether it reads the texture of its own stage, in pixel shaders 1.
    pub fn reads_stage(self) -> bool {
        use Op::*;
        matches!(self, TexBem | TexBemL | TexReg2Ar | TexReg2Gb | TexReg2Rgb | TexM3x2Tex | TexM3x3Tex | TexM3x3Spec | TexM3x3VSpec | TexDp3Tex)
    }

    /// Whether it looks at the texture coordinates of the register it names
    /// as its result, in pixel shaders before 1.4; `texkill` always does.
    pub fn reads_coordinates(self) -> bool {
        use Op::*;
        let matrix = matches!(self, TexM3x2Pad | TexM3x2Tex | TexM3x2Depth | TexM3x3Pad | TexM3x3 | TexM3x3Tex | TexM3x3Spec | TexM3x3VSpec);
        matrix || matches!(self, TexKill | Tex | TexCoord | TexBem | TexBemL | TexDp3 | TexDp3Tex)
    }
}
