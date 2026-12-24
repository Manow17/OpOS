//! Every form against Intel's own assembler, `iga64.dll`, which its Windows
//! driver brings: `cargo xtask xe-check` runs this. Both ways: what it makes
//! of [`show`]'s text must be [`encode`]'s bytes, what it writes for those
//! bytes must be [`show`]'s text, and [`decode`] must give the form back.
//!
//! `iga -` assembles the lines of its input instead and shows what each
//! became: bytes, Intel's text, and what this crate reads.

use opos_xe_isa::{Instr, decode, encode, forms, show};
use std::collections::BTreeMap;
use std::ffi::{CStr, CString, c_char, c_void};
use std::path::PathBuf;
use std::process::ExitCode;

/// Instructions in one program: jumps need instructions to lead to.
const PROGRAM: usize = 500;
/// `nop`s before and after them.
const AROUND: usize = 8;
/// Differences written out for each opcode.
const SHOWN: usize = 6;

fn main() -> ExitCode {
    let Some(path) = library() else {
        println!("not compared: this computer has no iga64.dll");
        return ExitCode::SUCCESS;
    };
    let Some(iga) = Iga::open(&path) else {
        println!("iga64.dll does not open, or has no Xe-LP");
        return ExitCode::FAILURE;
    };
    if std::env::args().nth(1).as_deref() == Some("-") {
        for line in std::io::stdin().lines().map_while(Result::ok).filter(|l| !l.trim().is_empty()) {
            explain(&iga, &line);
        }
        return ExitCode::SUCCESS;
    }
    let forms = forms();
    let mut wrong = Wrong::default();
    for part in forms.chunks(PROGRAM) {
        compare(&iga, part, &mut wrong);
    }
    let mut each = BTreeMap::<String, usize>::new();
    for form in &forms {
        *each.entry(format!("{:?}", form.op).to_lowercase()).or_default() += 1;
    }
    println!("{}", each.iter().map(|(op, n)| format!("{op} {n}")).collect::<Vec<_>>().join(", "));
    println!("{} forms of {} opcodes compared with iga64.dll, {} differ", forms.len(), each.len(), wrong.count);
    if wrong.count == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

#[derive(Default)]
struct Wrong {
    count: usize,
    shown: BTreeMap<String, usize>,
}

impl Wrong {
    fn note(&mut self, form: &Instr, what: &str) {
        self.count += 1;
        let shown = self.shown.entry(format!("{:?}", form.op)).or_default();
        *shown += 1;
        if *shown <= SHOWN {
            println!("{}\n    {what}", show(form));
        }
    }
}

fn compare(iga: &Iga, forms: &[Instr], wrong: &mut Wrong) {
    // What does not assemble is taken out, so that the others are compared.
    let mut forms = forms.to_vec();
    let bytes = loop {
        let lines: Vec<String> = forms.iter().map(show).collect();
        match iga.assemble(&around(&lines)) {
            Ok(bytes) => break bytes,
            Err(errors) => {
                let mut bad: Vec<(usize, String)> = errors.into_iter().filter_map(|(line, e)| Some((line.checked_sub(AROUND + 1)?, e))).filter(|(n, _)| *n < forms.len()).collect();
                bad.sort();
                bad.dedup_by_key(|b| b.0);
                if bad.is_empty() {
                    return forms.iter().for_each(|f| wrong.note(f, "a program with it does not assemble"));
                }
                for (n, why) in bad.into_iter().rev() {
                    wrong.note(&forms.remove(n), &format!("iga64 does not take it: {why}"));
                }
            }
        }
    };
    let theirs: Vec<[u8; 16]> = bytes.as_chunks().0.iter().skip(AROUND).take(forms.len()).copied().collect();
    let mut ours = nops(AROUND);
    ours.extend(forms.iter().map(|f| encode(f).unwrap_or_default()));
    ours.extend(nops(AROUND));
    let texts = match iga.disassemble(&ours.concat()) {
        Ok(text) => lines(&text),
        Err(why) => return forms.iter().for_each(|f| wrong.note(f, &format!("a program with it is not read: {why}"))),
    };
    if theirs.len() != forms.len() || texts.len() != ours.len() {
        return forms.iter().for_each(|f| wrong.note(f, "a program with it has another length"));
    }
    for (n, form) in forms.iter().enumerate() {
        let mine = ours[AROUND + n];
        if theirs[n] != mine {
            wrong.note(form, &format!("ours   {}\n    iga64's {}", hex(&mine), hex(&theirs[n])));
        } else if texts[AROUND + n] != show(form) {
            wrong.note(form, &format!("iga64 reads {}", texts[AROUND + n]));
        } else if decode(&theirs[n]) != Ok(*form) {
            wrong.note(form, &format!("we read {:?}", decode(&theirs[n])));
        }
    }
}

fn explain(iga: &Iga, line: &str) {
    println!("{line}");
    match iga.assemble(&around(&[line.into()])) {
        Err(errors) => println!("    refused: {}", errors.into_iter().map(|e| e.1).collect::<Vec<_>>().join("; ")),
        Ok(bytes) => {
            let bytes: [u8; 16] = bytes.as_chunks().0.get(AROUND).copied().unwrap_or_default();
            let program = [nops(AROUND), vec![bytes], nops(AROUND)].concat().concat();
            let text = iga.disassemble(&program).map(|t| lines(&t).into_iter().nth(AROUND).unwrap_or_default());
            println!("    {}\n    {}\n    {:?}", hex(&bytes), text.unwrap_or_else(|e| e), decode(&bytes));
        }
    }
}

fn nops(count: usize) -> Vec<[u8; 16]> {
    let mut nop = [0; 16];
    nop[0] = 0x60;
    vec![nop; count]
}

fn around(lines: &[String]) -> String {
    let nops = "nop\n".repeat(AROUND);
    format!("{nops}{}\n{nops}", lines.join("\n"))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// One line for each instruction, without columns and comments, and with
/// distances instead of labels.
fn lines(text: &str) -> Vec<String> {
    let code = text.lines().map(|l| l.split("//").next().unwrap_or("").split_whitespace().collect::<Vec<_>>());
    let code = code.filter(|words| words.last().is_some_and(|w| !w.ends_with(':')));
    let distance = |word: &str, here: i64| match word.strip_prefix('L').and_then(|l| l.parse::<i64>().ok()) {
        Some(label) => (label - here).to_string(),
        None => word.into(),
    };
    code.enumerate().map(|(n, words)| words.into_iter().map(|w| distance(w, n as i64 * 16)).collect::<Vec<_>>().join(" ")).collect()
}

/// Where Intel's display driver put it.
fn library() -> Option<PathBuf> {
    let store = PathBuf::from(std::env::var_os("SystemRoot")?).join(r"System32\DriverStore\FileRepository");
    let drivers = std::fs::read_dir(store).ok()?.flatten().filter(|d| d.file_name().to_string_lossy().starts_with("iigd_dch"));
    drivers.map(|d| d.path().join("iga64.dll")).find(|p| p.is_file())
}

/// Its functions, as measured: each option block begins with its size.
struct Iga {
    context: *mut c_void,
    assemble: unsafe extern "C" fn(*mut c_void, *const u32, *const c_char, *mut *const u8, *mut u32) -> i32,
    disassemble: unsafe extern "C" fn(*mut c_void, *const u32, *const u8, u32, *const c_void, *const c_void, *mut *const c_char) -> i32,
    errors: unsafe extern "C" fn(*mut c_void, *mut *const Diagnostic, *mut u32) -> i32,
}

#[repr(C)]
struct Diagnostic {
    line: u32,
    column: u32,
    offset: u32,
    extent: u32,
    message: *const c_char,
}

const XE_LP: u32 = 0x0100_0000;

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryW(name: *const u16) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
}

impl Iga {
    #[cfg(not(windows))]
    fn open(_path: &std::path::Path) -> Option<Iga> {
        None
    }

    #[cfg(windows)]
    fn open(path: &std::path::Path) -> Option<Iga> {
        use std::mem::transmute;
        use std::os::windows::ffi::OsStrExt;
        let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: the name ends in zero; the functions have these types (see
        // `Iga`), checked by every comparison this program makes.
        unsafe {
            let module = LoadLibraryW(name.as_ptr());
            if module.is_null() {
                return None;
            }
            let find = |name: &CStr| Some(GetProcAddress(module, name.as_ptr())).filter(|f| !f.is_null());
            let create: unsafe extern "C" fn(*const u32, *mut *mut c_void) -> i32 = transmute(find(c"iga_context_create")?);
            let mut context = std::ptr::null_mut();
            let mut options = [0u32; 64];
            (options[0], options[2]) = (16, XE_LP);
            if create(options.as_ptr(), &mut context) != 0 {
                return None;
            }
            Some(Iga {
                context,
                assemble: transmute::<*mut c_void, _>(find(c"iga_context_assemble")?),
                disassemble: transmute::<*mut c_void, _>(find(c"iga_context_disassemble")?),
                errors: transmute::<*mut c_void, _>(find(c"iga_context_get_errors")?),
            })
        }
    }

    /// The program's bytes, or the lines it does not take.
    fn assemble(&self, text: &str) -> Result<Vec<u8>, Vec<(usize, String)>> {
        let text = CString::new(text).map_err(|_| vec![])?;
        let (mut bytes, mut size) = (std::ptr::null(), 0);
        // SAFETY: the bytes stay until the context's next program; copied here.
        unsafe {
            if (self.assemble)(self.context, OPTIONS.as_ptr(), text.as_ptr(), &mut bytes, &mut size) != 0 {
                return Err(self.errors());
            }
            Ok(std::slice::from_raw_parts(bytes, size as usize).to_vec())
        }
    }

    fn disassemble(&self, bytes: &[u8]) -> Result<String, String> {
        let mut text = std::ptr::null();
        // SAFETY: as in `assemble`; the text ends in zero.
        unsafe {
            if (self.disassemble)(self.context, OPTIONS.as_ptr(), bytes.as_ptr(), bytes.len() as u32, std::ptr::null(), std::ptr::null(), &mut text) != 0 {
                return Err(self.errors().into_iter().map(|e| e.1).collect::<Vec<_>>().join("; "));
            }
            Ok(CStr::from_ptr(text).to_string_lossy().into_owned())
        }
    }

    fn errors(&self) -> Vec<(usize, String)> {
        let (mut all, mut count) = (std::ptr::null(), 0);
        // SAFETY: `count` diagnostics that stay until the next program.
        unsafe {
            (self.errors)(self.context, &mut all, &mut count);
            let all = if count == 0 { &[] } else { std::slice::from_raw_parts(all, count as usize) };
            all.iter().map(|d| (d.line as usize, format!("{} (column {}, {} at {})", CStr::from_ptr(d.message).to_string_lossy(), d.column, d.extent, d.offset))).collect()
        }
    }
}

const OPTIONS: [u32; 64] = {
    let mut o = [0; 64];
    o[0] = 8;
    o
};
