//! Why a shader is not read. Every reason has a name, and a test shows a
//! shader for each.

use opos_gputypes::front::Refused;

macro_rules! reasons {
    ($($(#[$doc:meta])* $name:ident $kind:ident $text:literal,)*) => {
        #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
        pub enum Reason { $($(#[$doc])* $name,)* }

        impl Reason {
            pub const ALL: &[Reason] = &[$(Reason::$name,)*];

            pub fn text(self) -> &'static str {
                match self { $(Reason::$name => $text,)* }
            }
        }

        impl From<Reason> for Refused {
            fn from(r: Reason) -> Refused {
                match r { $(Reason::$name => Refused::$kind($text),)* }
            }
        }
    };
}

reasons! {
    // The words.
    NoVersion Broken "no version of a vertex or pixel shader comes first",
    Version Broken "no such shader model",
    NoEnd Broken "the shader ends without its end token",
    TooLong Large "the shader is too long",
    Operation Broken "no such instruction",
    NotHere Broken "this shader model lacks the instruction",
    Length Broken "an instruction has another length than its operands",
    Operand Broken "a word is no operand",
    File Broken "no such kind of register",
    Usage Broken "no such semantic",
    Shape Broken "no such kind of texture",
    Modifier Broken "no such modifier",
    // What they say.
    Register Broken "this shader model lacks the register",
    ReadOnly Broken "a register that is only read is written",
    WriteOnly Broken "a register that is only written is read",
    Mask Broken "nothing is written, or what the instruction does not make",
    Relative Broken "this register cannot be addressed relatively",
    Twice Broken "a register is declared twice",
    Undeclared Broken "a register is used that is not declared",
    Constant Broken "an instruction needs a constant of another kind",
    Matrix Broken "a matrix has too few registers",
    Pair Broken "two instructions do not run together",
    Phase Broken "a phase is no phase",
    Pads Broken "a row of a matrix has no other rows",
    // The flow.
    Nesting Broken "blocks do not nest",
    Deep Large "blocks nest too deep",
    Label Broken "no such label, or two of them",
    Recursion Broken "a subroutine calls itself, or calls nest too deep",
    Return Broken "a subroutine ends inside a block",
    Large Large "the shader grows too large once its subroutines are written out",
    // What Direct3D lets a processor do and a GPU not.
    Software Unsupported "a shader for software vertex processing only",
    // What the state says.
    Stage Broken "a vertex shader is wanted, or a pixel shader",
    Argument Broken "a texture stage has no such argument",
}
