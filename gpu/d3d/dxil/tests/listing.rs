//! The listing of modules. `dxc` prints one as well, from its own reader, so
//! it judges ours: every shader of `tests/shaders`, at every variant.

use opos_dxil::list::list;
use opos_dxil::module::Module;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;

/// The bitcode in a container: what comes before may hold a copy of it for
/// reflection, without instructions.
fn bitcode(container: &[u8]) -> &[u8] {
    let start = container.windows(4).rposition(|w| w == b"BC\xC0\xDE").expect("a container without bitcode");
    &container[start..]
}

/// `listing.dxil` was made by `dxc -T cs_6_2 -enable-16bit-types -Qstrip_reflect` from
///
/// ```hlsl
/// static const float table[3] = { 0.1, 1.25, -1e30 };
/// groupshared uint shared_sum;
/// RWByteAddressBuffer O : register(u0);
///
/// [numthreads(4, 1, 1)]
/// void main(uint i : SV_DispatchThreadID) {
///     uint old, n = 0;
///     InterlockedAdd(shared_sum, i, old);
///     switch (i) { case 1: n = O.Load(4); break; case 7: n = old; break; }
///     precise float f = table[i % 3] * n + 0.5;
///     half h = half(f) + 1.5h;
///     O.Store(i * 8 + 16, f);
///     O.Store<half>(i * 8 + 20, h);
/// }
/// ```
#[test]
fn small() {
    let code = bitcode(include_bytes!("listing.dxil"));
    let text = list(&Module::read(code).unwrap());
    let expected = include_str!("listing.txt");
    if let Some((ours, theirs)) = text.lines().zip(expected.lines()).find(|(a, b)| a != b) {
        panic!("is      {ours}\nshould be {theirs}");
    }
    assert_eq!(text.lines().count(), expected.lines().count());
    // Whatever can be read can be printed.
    let mut broken = code.to_vec();
    for i in 0..code.len() {
        broken[i] ^= 1 << (i % 8);
        if let Ok(module) = Module::read(&broken) {
            list(&module);
        }
        broken[i] = code[i];
    }
}

#[test]
#[ignore = "needs the Windows SDK: the variable DXC names its dxc.exe"]
fn as_dxc_prints() {
    let dxc = std::env::var("DXC").expect("the variable DXC should name dxc.exe");
    let shaders = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/shaders");
    let mut files = Vec::new();
    find(&shaders, &mut files);
    files.sort();
    let mut jobs = Vec::new(); // file, model, entry point, flags
    for file in &files {
        let text = std::fs::read_to_string(file).unwrap();
        let run = text.lines().find_map(|l| l.trim_start().strip_prefix("// run ")).unwrap_or_else(|| panic!("{}: no `// run`", file.display()));
        for variant in run.split('|') {
            let mut words = variant.split_whitespace().map(String::from);
            let model = words.next().expect("a variant without a model");
            let flags: Vec<_> = words.collect();
            if model.starts_with(|c: char| c.is_ascii_digit()) {
                jobs.extend(["vs", "ps"].map(|stage| (file, format!("{stage}_{model}"), stage, flags.clone())));
            } else {
                jobs.push((file, model, "main", flags));
            }
        }
    }
    let (next, results) = (Mutex::new(jobs.iter().enumerate()), Mutex::new((0, String::new())));
    std::thread::scope(|s| {
        for _ in 0..6 {
            s.spawn(|| {
                loop {
                    let Some((i, (file, model, entry, flags))) = next.lock().unwrap().next() else { break };
                    let result = judge(&dxc, i, file, model, entry, flags);
                    let mut all = results.lock().unwrap();
                    match result {
                        Ok(instructions) => all.0 += instructions,
                        Err(e) => writeln!(all.1, "{} {model} {}: {e}", file.strip_prefix(&shaders).unwrap().display(), flags.join(" ")).unwrap(),
                    }
                }
            });
        }
    });
    let (instructions, wrong) = results.into_inner().unwrap();
    println!("{} shaders, {} modules, {instructions} instructions", files.len(), jobs.len());
    assert!(wrong.is_empty(), "\n{wrong}");
}

fn find(folder: &Path, files: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            find(&path, files);
        } else if path.extension().is_some_and(|e| e == "hlsl") {
            files.push(path);
        }
    }
}

/// Compiles a shader, compares the listings, counts its instructions.
fn judge(dxc: &str, number: usize, file: &Path, model: &str, entry: &str, flags: &[String]) -> Result<usize, String> {
    let out = |kind: &str| Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{number}.{kind}"));
    let run = Command::new(dxc).args(["-T", model, "-E", entry]).args(flags).arg("-Fo").arg(out("dxil")).arg("-Fc").arg(out("txt")).arg(file).stdin(Stdio::null()).output().map_err(|e| e.to_string())?;
    if !run.status.success() {
        return Err(String::from_utf8_lossy(&run.stderr).into_owned());
    }
    let theirs = std::fs::read(out("txt")).map_err(|e| e.to_string())?;
    let container = std::fs::read(out("dxil")).map_err(|e| e.to_string())?;
    let module = Module::read(bitcode(&container))?;
    compare(&Listing::new(&list(&module)), &Listing::new(&String::from_utf8_lossy(&theirs)))
}

/// A listing without what our reader does not keep, line by line in words.
#[derive(Default)]
struct Listing {
    layout: Line,
    types: BTreeMap<String, Line>,
    globals: BTreeMap<String, Line>,
    functions: BTreeMap<String, Function>,
    /// By name, with what they name written out.
    meta: BTreeMap<String, Line>,
}

type Line = Vec<String>;

#[derive(Default)]
struct Function {
    head: Line,
    attributes: BTreeSet<String>,
    lines: Vec<Line>,
}

/// Compares and counts the instructions.
fn compare(ours: &Listing, theirs: &Listing) -> Result<usize, String> {
    let same = |what: &str, a: Option<&Line>, b: Option<&Line>| if a == b { Ok(()) } else { Err(format!("{what}\n  is        {}\n  should be {}", show(a), show(b))) };
    same("layout", Some(&ours.layout), Some(&theirs.layout))?;
    // dxc prints only the types that something uses.
    theirs.types.iter().try_for_each(|(n, t)| same(n, ours.types.get(n), Some(t)))?;
    for (a, b) in [(&ours.globals, &theirs.globals), (&ours.meta, &theirs.meta)] {
        a.keys().chain(b.keys()).try_for_each(|n| same(n, a.get(n), b.get(n)))?;
    }
    if !ours.functions.keys().eq(theirs.functions.keys()) {
        return Err(format!("functions\n  is        {:?}\n  should be {:?}", ours.functions.keys(), theirs.functions.keys()));
    }
    let mut count = 0;
    for (n, b) in &theirs.functions {
        let a = &ours.functions[n];
        same(n, Some(&a.head), Some(&b.head))?;
        if a.attributes != b.attributes {
            return Err(format!("{n}\n  is        {:?}\n  should be {:?}", a.attributes, b.attributes));
        }
        (0..a.lines.len().max(b.lines.len())).try_for_each(|i| same(&format!("{n}, line {i}"), a.lines.get(i), b.lines.get(i)))?;
        count += b.lines.iter().filter(|l| l[0] != "label").count();
    }
    Ok(count)
}

fn show(line: Option<&Line>) -> String {
    line.map_or("nothing".into(), |l| l.join(" "))
}

impl Listing {
    fn new(text: &str) -> Listing {
        let mut all = Listing::default();
        let (mut attributes, mut nodes, mut named) = (HashMap::new(), HashMap::new(), Vec::new());
        let mut wanted = Vec::new(); // functions and the number of their attributes
        let mut lines = text.lines();
        while let Some(line) = lines.next() {
            let line = words(line);
            let Some(first) = line.first().cloned() else { continue };
            // What stands behind `name =`.
            let rest = || line.get(2..).unwrap_or(&[]).to_vec();
            match first.as_str() {
                "target" if line[1] == "datalayout" => all.layout = line,
                "attributes" => {
                    attributes.insert(line[1].clone(), line.join(" ").replace(" = ", "=").split(' ').filter(|w| w.starts_with('"')).map(String::from).collect::<BTreeSet<_>>());
                }
                "define" | "declare" => {
                    let name = line.iter().find(|w| w.starts_with('@')).unwrap().clone();
                    wanted.extend(line.iter().find(|w| w.starts_with('#')).map(|a| (name.clone(), a.clone())));
                    let body = if first == "define" { lines.by_ref().take_while(|l| *l != "}").map(String::from).collect() } else { Vec::new() };
                    all.functions.insert(name, Function::new(line, &body));
                }
                n if n.starts_with('%') => _ = all.types.insert(first, rest()),
                n if n.starts_with('@') => _ = all.globals.insert(first, rest()),
                n if n.starts_with('!') && n[1..].starts_with(|c: char| c.is_ascii_digit()) => _ = nodes.insert(first, rest()),
                // A debugger's nodes name each other in circles, and are not kept.
                n if n.starts_with("!llvm.dbg.") => {}
                n if n.starts_with('!') => named.push((first, rest())),
                _ => {}
            }
        }
        for (function, list) in wanted {
            all.functions.get_mut(&function).unwrap().attributes = attributes[&list].clone();
        }
        for (n, list) in named {
            let mut whole = Vec::new();
            expand(&list, &nodes, &mut whole);
            all.meta.insert(n, whole);
        }
        all
    }
}

/// Nodes have other numbers here than there: what they hold in their place.
fn expand(line: &Line, nodes: &HashMap<String, Line>, whole: &mut Line) {
    for word in line {
        match nodes.get(word) {
            Some(node) => expand(node, nodes, whole),
            None => whole.push(word.clone()),
        }
    }
}

impl Function {
    /// Names inside a function become the numbers that LLVM would give them;
    /// where all are numbers already, this changes nothing.
    fn new(mut head: Line, body: &[String]) -> Function {
        head.retain(|w| !w.starts_with('#') && w != "{");
        let mut names = HashMap::new(); // to numbers
        let mut next = 0;
        let mut number = || {
            next += 1;
            format!("%{}", next - 1)
        };
        let mut nameless = 0; // arguments
        if head[0] == "define" {
            let open = 1 + head.iter().position(|w| w.starts_with('@')).unwrap();
            let (mut plain, mut one, mut deep) = (head[..=open].to_vec(), Line::new(), 0);
            for word in &head[open + 1..] {
                if deep == 0 && (word == "," || word == ")") {
                    if one.len() > 1 && one[one.len() - 1].starts_with('%') {
                        names.insert(one.pop().unwrap(), number());
                    } else if !one.is_empty() {
                        names.insert(format!("%{nameless}"), number());
                        nameless += 1;
                    }
                    plain.append(&mut one);
                    plain.push(word.clone());
                    continue;
                }
                deep += i32::from("([{<".contains(word.as_str())) - i32::from(")]}>".contains(word.as_str()));
                one.push(word.clone());
            }
            head = plain;
        }
        let mut lines: Vec<Line> = Vec::new();
        let mut begun = false; // the first block
        for line in body {
            let label = line.strip_prefix("; <label>:").or_else(|| (!line.starts_with([' ', ';'])).then_some(line.split_once(':')?.0));
            if let Some(label) = label {
                let label = format!("%{}", label.split_whitespace().next().unwrap());
                let number = number();
                // Ours leaves the first one out, as dxc does if it has no name.
                if !lines.is_empty() {
                    lines.push(vec!["label".into(), number.clone()]);
                }
                begun = true;
                names.insert(label, number);
                continue;
            }
            let mut line = words(line);
            line.retain(|w| !w.starts_with('#'));
            if line.is_empty() {
                continue;
            }
            if !begun {
                begun = true;
                // The first block stands without its number.
                names.insert(format!("%{nameless}"), number());
            }
            if line.get(1).is_some_and(|w| w == "=") {
                names.insert(line[0].clone(), number());
            }
            lines.push(line);
        }
        for word in lines.iter_mut().filter(|l| l[0] != "label").flatten() {
            if let Some(number) = names.get(word) {
                word.clone_from(number);
            }
        }
        Function { head, attributes: BTreeSet::new(), lines }
    }
}

/// Words that say what our reader does not keep.
const UNKEPT: &str = " fast nnan ninf nsz arcp inbounds nuw nsw exact volatile tail musttail fastcc coldcc noalias nocapture readonly readnone nonnull byval sret signext zeroext noreturn \
    internal external private linkonce linkonce_odr weak weak_odr common available_externally appending unnamed_addr default hidden \
    monotonic acquire release acq_rel seq_cst singlethread ";

/// A line's words and signs, without what is not kept. Of comments only the
/// names of DXIL's operations stay.
fn words(line: &str) -> Line {
    let mut all = Line::new();
    let mut rest = line.trim_start();
    while let Some(c) = rest.chars().next() {
        let plain = |s: &str| s.find(|c: char| !c.is_ascii_alphanumeric() && !"._$-+".contains(c)).unwrap_or(s.len());
        if c == ';' {
            if line.contains(" @dx.op.") && line.contains("call ") {
                let name = rest[1..].trim_start();
                all.push(format!("; {}", &name[..plain(name)]));
            }
            break;
        }
        let sign = usize::from("@%!#".contains(c) || rest.starts_with("c\""));
        let end = match rest[sign..].strip_prefix('"') {
            Some(quoted) => sign + quoted.find('"').unwrap() + 2,
            None => (sign + plain(&rest[sign..])).max(1),
        };
        all.push(rest[..end].into());
        rest = rest[end..].trim_start();
    }
    let mut kept = Line::new();
    let mut i = 0;
    while let Some(word) = all.get(i) {
        let next = all.get(i + 1).map_or("", |w| w);
        i += match word.as_str() {
            "align" => 2,
            "dereferenceable" => 4,
            "," if next == "align" => 3,
            "," if next.starts_with('!') && next[1..].starts_with(|c: char| c.is_ascii_alphabetic()) => 3,
            w if UNKEPT.contains(&format!(" {w} ")) => 1,
            _ => {
                kept.push(word.clone());
                1
            }
        };
    }
    kept
}
