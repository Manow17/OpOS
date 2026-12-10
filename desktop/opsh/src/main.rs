//! opsh.exe: OpOS's command shell, a console program. It reads command
//! lines from its console (or from a file or pipe), runs its own commands
//! (`builtin.rs`: cd, dir, type, echo, set, cls, copy, del, md, rd,
//! title, help, exit) and starts programs, with pipes, redirections and
//! `%NAME%` variables (`line.rs`). It waits for the programs it starts,
//! except a Windows GUI program alone on its line (`notepad file.txt`),
//! which runs on by itself as at cmd.exe's prompt.
//!
//! * `opsh`: reads commands until `exit` or the end of its input;
//! * `opsh /c LINE`: runs LINE and ends with its exit code.
//!
//! It is OpOS's own shell, not a copy of cmd.exe: see the "Command shell"
//! section of ARCHITECTURE.md for where it deliberately differs.

#![no_std]
#![no_main]

extern crate alloc;

mod builtin;
mod line;
mod sys;

use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use line::{Command, Target};
use opos_dllmem as _;
use opos_dllrt as _;
use sys::Out;

/// The personality routine that the prebuilt `compiler_builtins` names in
/// the unwind data of its 128-bit division (it was built for unwinding).
/// opsh is built with panic=abort, so nothing ever unwinds and this is
/// never called (as in the compositor).
#[unsafe(no_mangle)]
pub extern "C" fn __CxxFrameHandler3() -> i32 {
    1 // ExceptionContinueSearch
}

/// The code a command that is not there gives (as in cmd).
const NOT_FOUND: u32 = 9009;
const ERROR_OPERATION_ABORTED: u32 = 995;

struct Shell {
    input: usize,
    output: usize,
    error: usize,
    errorlevel: u32,
    /// The console's title between commands (`title` changes it).
    title: String,
    exit: Option<u32>,
    /// `cls` cleared the console: no empty line before the next prompt.
    cleared: bool,
}

/// A handle a stage of a pipeline uses, and whether the shell opened it
/// for that stage (and closes it after).
#[derive(Clone, Copy)]
struct Handle {
    h: usize,
    own: bool,
}

impl Shell {
    fn variable(&self, name: &str) -> Option<String> {
        if let Some(v) = sys::get_env(name) {
            return Some(v);
        }
        match name.to_ascii_uppercase().as_str() {
            "ERRORLEVEL" => Some(format!("{}", self.errorlevel)),
            "CD" => Some(sys::current_dir()),
            _ => None,
        }
    }

    fn err(&self) -> Out {
        Out::new(self.error)
    }

    /// Runs one command line.
    fn run_line(&mut self, text: &str) {
        let text = line::expand(text, |n| self.variable(n));
        let cmds = match line::parse(&text) {
            Ok(c) => c,
            Err(e) => {
                self.err().write(&format!("opsh: {e}\r\n"));
                self.errorlevel = 1;
                return;
            }
        };
        if cmds.is_empty() {
            return;
        }
        sys::set_title(&format!("{} - {}", self.title, text.trim()));
        self.errorlevel = self.run_pipeline(&cmds);
    }

    /// The handles of stage `i` of `n`: from the redirections, the pipes
    /// around it, or the shell's own. None if a file cannot be opened.
    fn handles(&self, c: &Command, i: usize, pipes: &[(usize, usize)]) -> Option<[Handle; 3]> {
        let n = pipes.len() + 1;
        let shared = |h| Handle { h, own: false };
        let input = match &c.input {
            Some(path) => match sys::open_read(path) {
                Ok(h) => Handle { h, own: true },
                Err(e) => {
                    self.err().write(&format!("opsh: cannot read {path} (error {e})\r\n"));
                    return None;
                }
            },
            None if i > 0 => shared(pipes[i - 1].0),
            None => shared(self.input),
        };
        let open = |t: &Target| -> Option<Handle> {
            let Target::File { path, append } = t else { return None };
            match sys::open_write(path, *append) {
                Ok(h) => Some(Handle { h, own: true }),
                Err(e) => {
                    self.err().write(&format!("opsh: cannot write {path} (error {e})\r\n"));
                    None
                }
            }
        };
        let output = match &c.output {
            Some(t) => match open(t) {
                Some(h) => h,
                None => {
                    close_own(&[input]);
                    return None;
                }
            },
            None if i + 1 < n => shared(pipes[i].1),
            None => shared(self.output),
        };
        let error = match &c.error {
            Some(Target::Output) => shared(output.h),
            Some(t) => match open(t) {
                Some(h) => h,
                None => {
                    close_own(&[input, output]);
                    return None;
                }
            },
            None => shared(self.error),
        };
        Some([input, output, error])
    }

    /// Runs the commands of a pipeline: the programs started first, all at
    /// once, then the shell's own commands in order; the exit code of the
    /// last.
    fn run_pipeline(&mut self, cmds: &[Command]) -> u32 {
        let n = cmds.len();
        let mut pipes = Vec::new();
        for _ in 1..n {
            match sys::pipe() {
                Some(p) => pipes.push(p),
                None => {
                    self.err().write("opsh: cannot make a pipe\r\n");
                    for &(r, w) in &pipes {
                        sys::close(r);
                        sys::close(w);
                    }
                    return 1;
                }
            }
        }
        // Each pipe end still held: (read, write).
        let mut held: Vec<(bool, bool)> = vec![(true, true); pipes.len()];
        let release = |held: &mut Vec<(bool, bool)>, i: usize| {
            // Stage i is done with its ends: the read end of pipe i-1 and
            // the write end of pipe i.
            if i > 0 && held[i - 1].0 {
                sys::close(pipes[i - 1].0);
                held[i - 1].0 = false;
            }
            if i < pipes.len() && held[i].1 {
                sys::close(pipes[i].1);
                held[i].1 = false;
            }
        };
        let mut results: Vec<Option<u32>> = vec![None; n];
        let mut processes: Vec<(usize, usize)> = Vec::new();
        let mut later = Vec::new();
        for (i, c) in cmds.iter().enumerate() {
            let name = c.words[0].text.to_lowercase();
            if let Some(b) = builtin_name(&name) {
                later.push((i, b));
                continue;
            }
            let Some(hs) = self.handles(c, i, &pipes) else {
                results[i] = Some(1);
                release(&mut held, i);
                continue;
            };
            let mine = [self.input, self.output, self.error];
            let std = hs.iter().zip(mine).any(|(h, m)| h.h != m).then(|| hs.map(|h| h.h));
            match sys::start(&line::command_line(&c.words), std) {
                Ok(p) => processes.push((i, p)),
                Err(e) => {
                    let what = if matches!(e, sys::ERROR_FILE_NOT_FOUND | sys::ERROR_PATH_NOT_FOUND) {
                        String::from("no such program")
                    } else {
                        format!("cannot start it (error {e})")
                    };
                    self.err().write(&format!("opsh: {}: {what}\r\n", c.words[0].text));
                    results[i] = Some(NOT_FOUND);
                }
            }
            close_own(&hs);
            release(&mut held, i);
        }
        for (i, b) in later {
            let c = &cmds[i];
            let code = match self.handles(c, i, &pipes) {
                Some(hs) => {
                    let mut ctx = builtin::Context {
                        out: Out::new(hs[1].h),
                        err: Out::new(hs[2].h),
                        title: &mut self.title,
                        exit: &mut self.exit,
                        errorlevel: self.errorlevel,
                        cleared: &mut self.cleared,
                    };
                    let (name, args) = split_glued(b, c);
                    let code = builtin::run(name, &args, &mut ctx);
                    close_own(&hs);
                    code
                }
                None => 1,
            };
            results[i] = Some(code);
            release(&mut held, i);
        }
        for (i, &(r, w)) in pipes.iter().enumerate() {
            if held[i].0 {
                sys::close(r);
            }
            if held[i].1 {
                sys::close(w);
            }
        }
        for (i, p) in processes {
            // A GUI program alone on the line runs on by itself, as at
            // cmd.exe's prompt: the shell comes back at once, with 0.
            if n == 1 && sys::is_gui(p) {
                sys::close(p);
                results[i] = Some(0);
                continue;
            }
            results[i] = Some(sys::wait(p));
        }
        results[n - 1].unwrap_or(1)
    }
}

/// The built-in command `name` names: itself, or `cd` for `cd..` and
/// `cd\`, `echo` for `echo.`.
fn builtin_name(name: &str) -> Option<&'static str> {
    if let Some(&b) = builtin::NAMES.iter().find(|&&b| b == name) {
        return Some(b);
    }
    if name.starts_with("cd.") || name.starts_with("cd\\") {
        return Some("cd");
    }
    if name.starts_with("echo.") {
        return Some("echo");
    }
    None
}

/// The built-in's name and its arguments, with what was glued to the name
/// (`cd..`, `echo.text`) as the first argument.
fn split_glued(b: &'static str, c: &Command) -> (&'static str, Vec<line::Word>) {
    let first = &c.words[0];
    let mut args = Vec::new();
    if first.text.len() > b.len() {
        let mut rest = String::from(&first.text[b.len()..]);
        if b == "echo" {
            rest.remove(0); // the dot
        }
        if !rest.is_empty() || b == "cd" {
            args.push(line::Word { raw: rest.clone(), text: rest });
        }
    }
    args.extend(c.words[1..].iter().cloned());
    (b, args)
}

fn close_own(hs: &[Handle]) {
    for h in hs.iter().filter(|h| h.own) {
        sys::close(h.h);
    }
}

/// Lines from a file or pipe.
struct Lines {
    h: usize,
    pending: Vec<u8>,
    done: bool,
}

impl Lines {
    fn next(&mut self) -> Option<String> {
        loop {
            if let Some(i) = self.pending.iter().position(|&b| b == b'\n') {
                let rest = self.pending.split_off(i + 1);
                let l = core::mem::replace(&mut self.pending, rest);
                return Some(String::from_utf8_lossy(&l).into_owned());
            }
            if self.done {
                if self.pending.is_empty() {
                    return None;
                }
                return Some(String::from_utf8_lossy(&core::mem::take(&mut self.pending)).into_owned());
            }
            let mut buf = [0u8; 4096];
            match sys::read(self.h, &mut buf) {
                Some(n) if n > 0 => self.pending.extend_from_slice(&buf[..n]),
                _ => self.done = true,
            }
        }
    }
}

fn interactive(sh: &mut Shell) -> u32 {
    let console = sys::is_console(sh.input);
    let out = Out::new(sh.output);
    let mut lines = Lines { h: sh.input, pending: Vec::new(), done: false };
    if console {
        sys::keep_on_ctrl_c();
        out.write("opsh, the OpOS command shell. Type help for its commands.\r\n");
    }
    loop {
        if console {
            // The prompt first, then the title: whoever waits for the
            // title then sees the prompt too.
            let gap = if core::mem::take(&mut sh.cleared) { "" } else { "\r\n" };
            out.write(&format!("{gap}{}>", sys::current_dir()));
            sys::set_title(&sh.title);
        }
        let text = if console {
            match sys::read_console_line(sh.input) {
                Some(t) if !t.is_empty() => t,
                Some(_) => continue,
                None if sys::last_error() == ERROR_OPERATION_ABORTED => continue,
                None => return sh.errorlevel,
            }
        } else {
            match lines.next() {
                Some(t) => t,
                None => return sh.errorlevel,
            }
        };
        sh.run_line(&text);
        if let Some(code) = sh.exit {
            return code;
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let args = sys::arguments();
    let mut sh = Shell {
        input: sys::std_handle(sys::STD_INPUT),
        output: sys::std_handle(sys::STD_OUTPUT),
        error: sys::std_handle(sys::STD_ERROR),
        errorlevel: 0,
        title: String::from("opsh"),
        exit: None,
        cleared: false,
    };
    let lower = args.to_ascii_lowercase();
    let code = if lower.starts_with("/c ") || lower == "/c" {
        sh.run_line(&args[2..]);
        sh.exit.unwrap_or(sh.errorlevel)
    } else if args.is_empty() {
        interactive(&mut sh)
    } else {
        Out::new(sh.error).write("usage: opsh [/c COMMAND LINE]\r\n");
        1
    };
    sys::exit(code)
}
