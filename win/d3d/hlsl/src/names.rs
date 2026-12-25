//! Words of the source, each once: a [`Name`] is a number. The words the
//! compiler itself asks for have the first numbers, so that they can be
//! compared as constants (`kw::IF`).

use alloc::collections::BTreeMap;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Name(pub u32);

macro_rules! words {
    ($($id:ident $text:literal)*) => {
        #[allow(non_camel_case_types, clippy::upper_case_acronyms)]
        enum Number { $($id),* }
        /// The words the compiler knows.
        pub mod kw {
            use super::{Name, Number};
            $(pub const $id: Name = Name(Number::$id as u32);)*
        }
        const WORDS: &[&str] = &[$($text),*];
    };
}

words! {
    EMPTY "" IF "if" ELSE "else" FOR "for" WHILE "while" DO "do" SWITCH "switch" CASE "case" DEFAULT "default"
    BREAK "break" CONTINUE "continue" RETURN "return" DISCARD "discard" TRUE "true" FALSE "false"
    STRUCT "struct" CLASS "class" INTERFACE "interface" TYPEDEF "typedef" CBUFFER "cbuffer" TBUFFER "tbuffer" NAMESPACE "namespace"
    REGISTER "register" PACKOFFSET "packoffset" IN "in" OUT "out" INOUT "inout" UNIFORM "uniform" EXTERN "extern" STATIC "static"
    CONST "const" VOLATILE "volatile" SHARED "shared" GROUPSHARED "groupshared" PRECISE "precise" INLINE "inline" EXPORT "export"
    ROW_MAJOR "row_major" COLUMN_MAJOR "column_major" SNORM "snorm" UNORM "unorm" UNSIGNED "unsigned" GLOBALLYCOHERENT "globallycoherent"
    LINEAR "linear" CENTROID "centroid" NOINTERPOLATION "nointerpolation" NOPERSPECTIVE "noperspective" SAMPLE "sample"
    POINT "point" LINE "line" TRIANGLE "triangle" LINEADJ "lineadj" TRIANGLEADJ "triangleadj"
    VOID "void" THIS "this"
    FXGROUP "fxgroup" SAMPLER_STATE "sampler_state" ASM "asm" ASM_FRAGMENT "asm_fragment"
    DEFINE "define" UNDEF "undef" INCLUDE "include" IFDEF "ifdef" IFNDEF "ifndef" ELIF "elif" ENDIF "endif" ERROR "error" PRAGMA "pragma"
    DEFINED "defined" FILE_ "__FILE__" LINE_ "__LINE__" WARNING "warning" PACK_MATRIX "pack_matrix" DISABLE "disable" ONCE "once" DEF "def"
    MESSAGE "message" RULEDISABLE "ruledisable" STATEBLOCK_STATE "stateblock_state"
    BRANCH "branch" FLATTEN "flatten" LOOP "loop" FASTOPT "fastopt" UNROLL "unroll" FORCECASE "forcecase" CALL "call" ALLOW_UAV_CONDITION "allow_uav_condition"
}

pub struct Names {
    list: Vec<Rc<str>>,
    map: BTreeMap<Rc<str>, Name>,
}

impl Names {
    pub fn new() -> Names {
        let mut n = Names { list: Vec::new(), map: BTreeMap::new() };
        WORDS.iter().for_each(|w| {
            n.of(w);
        });
        n
    }

    pub fn of(&mut self, text: &str) -> Name {
        if let Some(&n) = self.map.get(text) {
            return n;
        }
        let (n, text) = (Name(self.list.len() as u32), Rc::<str>::from(text));
        self.list.push(text.clone());
        self.map.insert(text, n);
        n
    }

    /// The text, to keep.
    pub fn text(&self, n: Name) -> Rc<str> {
        self.list[n.0 as usize].clone()
    }

    pub fn str(&self, n: Name) -> &str {
        &self.list[n.0 as usize]
    }

    pub fn string(&self, n: Name) -> String {
        String::from(self.str(n))
    }
}
