//! The desktop's headless tests: OpOS boots, the shell runs the compositor
//! in its test mode (`opcomp test`), and for each scene it shows the
//! harness takes a screenshot through QMP and compares it with the
//! reference image in `desktop/tests/golden/`.
//!
//! * The comparison is exact: the software compositor is integer
//!   arithmetic. On a mismatch the actual image and a difference image
//!   (changed pixels magenta, the rest dimmed) go to `build/gui/`.
//! * `damage-full` (the final state of the `damage` scene drawn whole)
//!   must equal `damage` (the same state reached by damage-limited
//!   updates) pixel for pixel, whatever the reference says.
//! * One scene is also saved by QEMU as a PNG (zlib's encoder); the
//!   harness's own PNG reader must read it as the same pixels as the PPM.
//! * After the compositor exits, the console must have the screen again.
//! * The cursor scenes are driven by input: the compositor asks for each
//!   step with an `OPOS-INJECT <spec>` line and the harness injects it with
//!   QMP `input-send-event`: into the USB mouse (xHCI) for the moves that
//!   lead to `cursor-moved` and `cursor-edge`, into QEMU's PS/2 devices
//!   for the rest (the same scenes and reference images either way). The
//!   harness keeps its own model of where the hot spot must be (one pixel
//!   per count, kept on the screen), checks the position the compositor
//!   reports, and finds the cursor in the screenshot: on the flat
//!   background, everything outside the `exclude` rectangle that is not
//!   the background must be the cursor's footprint (learned from the
//!   first cursor shot) at the modelled position, cut by the screen's
//!   edges.
//! * The `windows` scene is a Windows program's windows
//!   (`desktop/tests/programs/winpaint.c`, built with the first C
//!   toolchain present and put on an OpFS disk): the compositor starts it,
//!   shows its windows once it has drawn them, then measures composing
//!   while it animates; `windows-moved` is the end of the animation (a
//!   window over another), which the compositor also checks against a
//!   full redraw.
//! * The input scenes are another Windows program's window
//!   (`desktop/tests/programs/wininput.c`), driven by QMP input through
//!   the kernel's raw input thread and the program's own message loop:
//!   the compositor drags the window by its caption (`input-moved`),
//!   sizes it by its bottom-right corner (`input-sized`), clicks its pad
//!   and types "Hello1" (`input-typed`), and closes it with Alt+F4. The
//!   program prints the messages that tell what happened; the harness
//!   checks those lines against what the input must have done.
//! * The `text` scene is a third program's window of text
//!   (`desktop/tests/programs/wintext.c`): OpOS's fonts drawn through
//!   gdi32 and user32. The program also times glyph rasterization and
//!   TextOut (OPOS-METRIC text_glyphs, text_textout).
//! * The controls scenes are a sixth program's window
//!   (`desktop/tests/programs/winctl.c`): user32's standard controls in
//!   their main states (`controls`, with the focus in an edit control's
//!   selection), then with a drop-down list combo box's list dropped
//!   over them (`controls-dropped`).
//! * The shell scenes are the desktop shell (opshell.exe, from the
//!   initrd) with a fifth program (`desktop/tests/programs/winsnap.c`),
//!   which the harness registers in the registry as the program
//!   "SnapTest", pinned to the dock (`reg set` in the kernel shell): the
//!   launcher starts it by its typed name, it is snapped by dragging its
//!   caption to an edge and a corner and with Win and the arrow keys,
//!   minimized into the dock and restored from it; a toast comes and
//!   goes. The program prints the system commands it gets; the harness
//!   checks them.
//! * The menus and dialogs scenes are an eighth program's window
//!   (`desktop/tests/programs/windlg.c`, with a resource script): its
//!   menu bar's File menu open from the keyboard with the Recent submenu
//!   open from it (`menus`), its system menu (`menus-system`), a dialog
//!   from a resource template with the focus in an edit control
//!   (`dialog`), three message boxes (`msgbox-info`,
//!   `msgbox-question`, `msgbox-error`), and comdlg32's Color dialog
//!   fully open (`comdlg-color`), Font dialog (`comdlg-font`), Open
//!   dialog with several files chosen (`comdlg-open-several`) and the box
//!   PrintDlg shows with no printer (`comdlg-print`).
//! * The Terminal scenes (after the shell's) open the Terminal from the
//!   launcher and type commands into opsh: a pipe through a seventh
//!   program (`desktop/tests/programs/termtest.c`, put on the disk as
//!   `termtest.exe`) and redirections writing files, `dir`, the program's
//!   colours, cursor moves and scrolling, the network tools (`ping`,
//!   `ipconfig /all`, `netstat -rn` on the test network: the machine has
//!   a virtio-net adapter on QEMU's user-mode network, whose addresses
//!   are fixed, and `opos.ipv6secret` fixes its IPv6 addresses; the
//!   round-trip and lease times are masked), 300 lines scrolled.
//! * The Task Manager and Settings scenes (after the Terminal's) start a
//!   ninth program (`desktop/tests/programs/tmtest.c`, put on the disk as
//!   `tmtest.exe`), find it in Task Manager's list and end it there
//!   (answering Yes to the box that asks first);
//!   then choose a wallpaper, an accent and no animations in Settings,
//!   restart the shell and see them kept, see the Network page and set a
//!   static address there (then DHCP again), and restore the defaults. Task
//!   Manager and Settings log what they did; the harness checks it.
//!   What changes from run to run (Task Manager's graphs and numbers,
//!   Settings' version and up time) the compositor names in the shot
//!   line (`mask=x0,y0,x1,y1,...`, screen rectangles): the harness paints
//!   those rectangles grey before comparing or writing the reference.
//! * The Notepad scenes (after Settings') start Notepad from the
//!   launcher, type two lines, save them through comdlg32's Save As
//!   dialog into tmtest.exe's directory (the compositor checks the
//!   file's bytes), open the file again through Open, find a word through
//!   Find, cut and paste, see the question before unsaved changes are
//!   lost, save, choose a font through ChooseFont, see that Page Setup
//!   has no printer; then start Notepad through `opsh /c notepad PATH`, which
//!   must not wait for it, and for a missing file (Notepad offers to make
//!   it).
//! * The real programs' scenes (after the File Manager's, Image Viewer's
//!   and Calculator's) are three ordinary Win32 GUI programs
//!   (`desktop/tests/apps`, each built with another toolchain: Orbits
//!   with MSVC /MT, Swatches with MinGW-w64 UCRT, Order with MSVC /MD),
//!   registered for the launcher (Orbits, Swatches) or started through
//!   `opsh /c` (Order): Orbits paused at frame 0 (`orbits`), Swatches
//!   after its accelerators, with its About box and asking before it
//!   closes (`swatches`, `swatches-about`, `swatches-save`), Order
//!   refusing an order and filled in from its mnemonics
//!   (`order-invalid`, `order`). They also hold Phase 5's frame-time
//!   tests (OPOS-METRIC frame_time, see desktop/compositor/src/
//!   realscene.rs): the GDI animation, a window dragged and sized, the
//!   open, minimize, restore and close animations, Notepad scrolled.
//!   Their input comes paced (`OPOS-INJECT-PACED count gap_ms spec`: the
//!   harness injects `spec` `count` times, `gap_ms` apart), and Orbits
//!   measures itself: the harness reports its last measurement
//!   (gdi_program). The programs' logs are checked (`check_programs`).
//! * The sound scenes (the last) open the dock's volume panel, turn the
//!   volume with its slider, the volume keys and Settings' Sound page
//!   (soundscene.rs); the shell and Settings log each volume and the
//!   harness checks them.
//!   Without a toolchain the windows, input, text, controls, dialogs,
//!   theme, shell, Terminal, Task Manager, Settings, Notepad and real
//!   programs' scenes are skipped.
//! * `OPOS_GUI_BLESS=1` writes the reference images instead of comparing;
//!   look at them before committing them.
//! * **Both display back ends.** The scenes run twice, on QEMU's standard
//!   VGA (the firmware's linear framebuffer) and on `virtio-gpu-pci` alone
//!   (OpOS's virtio-gpu driver), and must match the same reference images.
//!   On virtio-gpu the compositor puts the pointer on the hardware cursor
//!   plane, which QEMU's screendump leaves out (its displays draw the
//!   cursor themselves): each shot line then says where the device has
//!   the plane and which image (`plane=x,y,hot x,hot y,hash`), the harness
//!   checks that the image is the compositor's arrow, and draws it there
//!   with the compositor's own arrow and blending before comparing. The
//!   cursor scenes must carry a plane on virtio-gpu and none on the VGA.
//!   The reference images are written (`OPOS_GUI_BLESS=1`) by the VGA run
//!   only.

use crate::ctests;
use crate::png::{self, Rgb};
use crate::qemu::{self, Qemu, Qmp, Session};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The scenes `opcomp test` shows, in order.
const SCENES: &[&str] =
    &["layers", "damage", "damage-full", "animation", "cursor-start", "cursor-moved", "cursor-corner", "cursor-edge", "cursor-press"];
/// The console's background colour (kernel/src/console.rs).
const CONSOLE_BG: [u8; 3] = [0x0D, 0x11, 0x17];

/// Whether the input asked for after the shot `last` goes to the USB mouse
/// (the moves to `cursor-moved` and to `cursor-edge`).
fn usb_segment(last: &str) -> bool {
    matches!(last, "cursor-start" | "cursor-corner")
}

/// How the compositor runs.
#[derive(Default)]
pub struct How {
    /// What the files' names of this run end with.
    pub name: &'static str,
    /// The compositor's option, before its words.
    pub option: &'static str,
    /// How far any channel may be from the reference's.
    pub near: u8,
    /// Without the scenes of programs.
    pub alone: bool,
}

impl How {
    fn opcomp(&self) -> String {
        format!("opcomp {}", self.option).trim_end().into()
    }
}

/// The serial lines a run left.
pub fn log(dir: &Path, display: qemu::Display, how: &How) -> PathBuf {
    dir.join(format!("gui{}-serial.log", tag(display, how)))
}

fn tag(display: qemu::Display, how: &How) -> String {
    let display = match display {
        qemu::Display::Vga => "",
        qemu::Display::VirtioGpu => "-virtio",
    };
    format!("{display}{}", how.name)
}

#[allow(clippy::too_many_arguments)]
pub fn run(q: &Qemu, iso: &Path, dir: &Path, golden: &Path, memory_mb: u32, cpus: u32, display: qemu::Display, how: &How) -> Result<String, String> {
    let tag = tag(display, how);
    let out = dir.join(format!("gui{tag}"));
    fs::create_dir_all(&out).map_err(|e| format!("creating {}: {e}", out.display()))?;
    let bless = std::env::var("OPOS_GUI_BLESS").is_ok_and(|v| v == "1") && makes_references(display, how);
    // The Windows programs of the `windows` and input scenes, on a disk of
    // their own.
    let src = crate::root().join("desktop/tests/programs");
    let program = if how.alone { None } else { ctests::build_program(&src, "winpaint", &out.join("programs"))? };
    let input = ctests::build_program(&src, "wininput", &out.join("programs"))?;
    let text = ctests::build_program(&src, "wintext", &out.join("programs"))?;
    let theme = ctests::build_program(&src, "wintheme", &out.join("programs"))?;
    let snap = ctests::build_program(&src, "winsnap", &out.join("programs"))?;
    let ctl = ctests::build_program(&src, "winctl", &out.join("programs"))?;
    // The Terminal scene's program goes on the disk as termtest.exe, the
    // name typed in the Terminal (and seen in its screenshots) whatever
    // toolchain built it.
    let term = ctests::build_program(&src, "termtest", &out.join("programs"))?.map(|(_, data)| (String::from("termtest.exe"), data));
    let dlg = ctests::build_program(&src, "windlg", &out.join("programs"))?;
    // So is the Task Manager scene's, as tmtest.exe (the name typed in
    // Task Manager's list).
    let tm = ctests::build_program(&src, "tmtest", &out.join("programs"))?.map(|(_, data)| (String::from("tmtest.exe"), data));
    // The File Manager and Image Viewer scenes' pictures, in
    // \ctests\pictures.
    let pictures = read_pictures()?;
    // The sound scene's player, as volplay.exe.
    let player = ctests::build_program(&crate::root().join("audio/tests/sound"), "volplay", &out.join("programs"))?.map(|(_, data)| (String::from("volplay.exe"), data));
    // The real programs' scene: three ordinary GUI programs, each built
    // with another toolchain where there is one, and a long text file.
    let apps = real_programs(&out.join("programs"))?;
    let mut disks = Vec::new();
    let mut disk_image = None;
    let programs = match (&program, &input, &text, &theme, &snap, &ctl, &term, &dlg, &tm) {
        (Some(p), Some(i), Some(t), Some(th), Some(sn), Some(c), Some(te), Some(dl), Some(tm)) => {
            Some([p.0.clone(), i.0.clone(), t.0.clone(), th.0.clone(), sn.0.clone(), c.0.clone(), te.0.clone(), dl.0.clone(), tm.0.clone()])
        }
        _ => None,
    };
    if let (Some(p), Some(i), Some(t), Some(th), Some(sn), Some(c), Some(te), Some(dl), Some(tm)) = (&program, &input, &text, &theme, &snap, &ctl, &term, &dlg, &tm) {
        let image = dir.join(format!("gui{tag}-nvme.img"));
        let mut files = vec![p.clone(), i.clone(), t.clone(), th.clone(), sn.clone(), c.clone(), te.clone(), dl.clone(), tm.clone()];
        files.extend(pictures.iter().map(|(n, d)| (format!("pictures\\{n}"), d.clone())));
        files.extend(apps.iter().cloned());
        files.extend(player);
        ctests::make_disk(&image, &files)?;
        disks.push(qemu::Disk { path: image.clone(), bus: qemu::Bus::Nvme });
        disk_image = Some(image);
    } else if !how.alone {
        println!("    windows scene: skipped (no MSVC or MinGW toolchain found)");
    }
    // The store's scenes: the test repositories over HTTP on the host
    // (127.0.0.1 only, while this run lasts), reached through slirp.
    let repo = match &disk_image {
        Some(_) => {
            let exe = crate::read(&crate::root().join("target").join(crate::USER_TARGET).join("release").join("helloapp.exe"))?;
            Some(crate::netsvc::HttpRepo::start(crate::store::test_repositories(&exe)?)?)
        }
        None => None,
    };
    let port = qemu::free_port()?;
    let mut cmd = q.command(&qemu::Machine {
        iso: Some(iso.to_path_buf()),
        disks,
        memory_mb,
        cpus,
        headless: true,
        scratch_disks: true,
        // The IPv6 addresses' secret, fixed: the network tools' and
        // Settings' screenshots show the addresses.
        cmdline: Some(String::from("opos.ipv6secret=opos-desktop-test")),
        debug_exit: false,
        monitor_port: None,
        qmp_port: Some(port),
        vars: dir.join(format!("gui{tag}-vars.fd")),
        ..Default::default()
    })?;
    cmd.args(qemu::usb_args_on(display));
    // A network adapter on QEMU's user-mode network, whose addresses are
    // fixed (10.0.2.15 by DHCP, the MAC chosen here).
    cmd.args(crate::netpeer::slirp_args(crate::netpeer::Model::VirtioNet));
    let base = repo.as_ref().map(|r| format!("http://10.0.2.2:{}/", r.port));
    let mut s = Session::start(cmd, None, false)?;
    let mut outcome = drive(&mut s, port, &out, golden, bless, programs.as_ref(), base.as_deref(), display, how);
    // OpOS shuts down (writing its volumes out) before the File Manager's
    // work is read from the disk.
    if outcome.is_ok() && disk_image.is_some() {
        let down = s.send_serial("reboot\n").is_ok() && s.wait_exit(Duration::from_secs(30)).is_some();
        if !down {
            outcome = Err("OpOS did not shut down after the desktop's test".into());
        }
    }
    let (lines, stderr) = s.finish();
    if let (Ok(_), Some(image)) = (&outcome, &disk_image) {
        if let Err(e) = check_pictures(image, &pictures).and_then(|()| check_program_files(image)) {
            outcome = Err(e);
        }
    }
    let served = repo.as_ref().map_or(0, |r| r.served.load(std::sync::atomic::Ordering::Relaxed));
    drop(repo);
    let log = log(dir, display, how);
    fs::write(&log, lines.join("\n")).map_err(|e| format!("writing {}: {e}", log.display()))?;
    let summary = outcome.map_err(|e| {
        let qemu = if stderr.trim().is_empty() { String::new() } else { format!("\nqemu stderr:\n{}", stderr.trim()) };
        format!("{e} (log: {}){qemu}", log.display())
    })?;
    let backend = display.backend();
    let mut report = format!("{summary}\n");
    if served > 0 {
        println!("    [{backend}] the store's test repository answered {served} HTTP requests");
    }
    for l in &lines {
        if let Some((_, m)) = l.split_once("OPOS-METRIC ") {
            println!("    [{backend}] {m}");
            report.push_str(&format!("  [{backend}] {m}\n"));
        }
    }
    if let Some(m) = orbits_metric(&lines) {
        println!("    [{backend}] {m}");
        report.push_str(&format!("  [{backend}] {m}\n"));
    }
    Ok(report)
}

/// FNV-1a (64 bits) of pixels as little-endian bytes (the kernel's
/// `PlaneInfo::image_hash`).
fn image_hash(pixels: &[u32]) -> u64 {
    let mut h: u64 = 0xCBF2_9CE4_8422_2325;
    for p in pixels {
        for b in p.to_le_bytes() {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01B3);
        }
    }
    h
}

/// Draws the hardware cursor plane a shot line reports (`plane=x,y,hot
/// x,hot y,hash`) into the screenshot, which QEMU takes without it: the
/// compositor's arrow, blended as the compositor blends its cursor layer.
/// Returns whether the line had a plane.
fn draw_plane(img: &mut Rgb, line: &str) -> Result<bool, String> {
    let Some(v) = line.split_whitespace().find_map(|w| w.strip_prefix("plane=")) else { return Ok(false) };
    let f: Vec<&str> = v.split(',').collect();
    let num = |i: usize| f.get(i).and_then(|n| n.parse::<i64>().ok()).ok_or(format!("bad plane= in {line:?}"));
    let (x, y, hx, hy) = (num(0)?, num(1)?, num(2)?, num(3)?);
    let hash = f.get(4).and_then(|h| u64::from_str_radix(h, 16).ok()).ok_or(format!("bad plane= in {line:?}"))?;
    let arrow = opos_gfx::cursor::arrow();
    if hash != image_hash(&arrow.pixels) || (hx, hy) != (i64::from(opos_gfx::cursor::HOT_X), i64::from(opos_gfx::cursor::HOT_Y)) {
        return Err(format!("the cursor plane shows an image other than the compositor's arrow ({v})"));
    }
    for ay in 0..arrow.height {
        for ax in 0..arrow.width {
            let (px, py) = (x - hx + i64::from(ax), y - hy + i64::from(ay));
            if px < 0 || py < 0 || px >= i64::from(img.width) || py >= i64::from(img.height) {
                continue;
            }
            let [r, g, b] = img.pixel(px as u32, py as u32);
            let d = 0xFF00_0000 | (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b);
            let o = opos_gfx::pixel::reference::over(arrow.get(ax, ay), d);
            img.set(px as u32, py as u32, [(o >> 16) as u8, (o >> 8) as u8, o as u8]);
        }
    }
    Ok(true)
}

fn read_ppm(path: &Path) -> Result<Rgb, String> {
    png::decode_ppm(&fs::read(path).map_err(|e| format!("reading {}: {e}", path.display()))?)
}

/// The value of `key=` in a shot line, as numbers separated by commas.
fn field(line: &str, key: &str) -> Option<Vec<i64>> {
    let v = line.split_whitespace().find_map(|w| w.strip_prefix(key)?.strip_prefix('='))?;
    v.split(',').map(|n| n.parse().ok()).collect()
}

/// The bounding box `[x0, y0, x1, y1)` of the pixels that differ from
/// `bg`, outside `exclude`.
fn bbox(img: &Rgb, bg: [u8; 3], exclude: &[i64]) -> Option<[i64; 4]> {
    let mut b: Option<[i64; 4]> = None;
    for y in 0..img.height {
        for x in 0..img.width {
            let (xi, yi) = (i64::from(x), i64::from(y));
            if xi >= exclude[0] && xi < exclude[2] && yi >= exclude[1] && yi < exclude[3] {
                continue;
            }
            if img.pixel(x, y) != bg {
                b = Some(match b {
                    None => [xi, yi, xi + 1, yi + 1],
                    Some(r) => [r[0].min(xi), r[1].min(yi), r[2].max(xi + 1), r[3].max(yi + 1)],
                });
            }
        }
    }
    b
}

/// The harness's model of the pointer: where the hot spot must be, and the
/// cursor's footprint relative to it.
struct PointerModel {
    size: (i64, i64),
    at: Option<(i64, i64)>,
    background: [u8; 3],
    /// Offset of the footprint from the hot spot, and its size.
    footprint: Option<[i64; 4]>,
}

impl PointerModel {
    /// Moves by the `rel:` tokens of an injection, one step at a time,
    /// kept on the screen.
    fn inject(&mut self, spec: &str) {
        let Some((mut x, mut y)) = self.at else { return };
        for t in spec.split_whitespace() {
            let parts: Vec<&str> = t.split(':').collect();
            if let ["rel", dx, dy] = parts.as_slice() {
                x = (x + dx.parse::<i64>().unwrap_or(0)).clamp(0, self.size.0 - 1);
                y = (y + dy.parse::<i64>().unwrap_or(0)).clamp(0, self.size.1 - 1);
            }
        }
        self.at = Some((x, y));
    }

    /// Checks a cursor shot: the position the compositor reports, and the
    /// cursor in the screenshot.
    fn check(&mut self, name: &str, line: &str, img: &Rgb) -> Result<(), String> {
        let cursor = field(line, "cursor").filter(|v| v.len() == 2).ok_or(format!("{name}: no cursor= in {line:?}"))?;
        let exclude = field(line, "exclude").filter(|v| v.len() == 4).ok_or(format!("{name}: no exclude= in {line:?}"))?;
        if name == "cursor-start" {
            self.size = (i64::from(img.width), i64::from(img.height));
            self.at = Some((self.size.0 / 2, self.size.1 / 2));
            self.background = img.pixel(0, 0);
        }
        let at = self.at.ok_or(format!("{name}: before cursor-start"))?;
        if (cursor[0], cursor[1]) != at {
            return Err(format!("{name}: the compositor has the hot spot at ({},{}), the injected moves put it at {at:?}", cursor[0], cursor[1]));
        }
        if !line.split_whitespace().any(|w| w == "bbox") {
            return Ok(());
        }
        let found = bbox(img, self.background, &exclude);
        if name == "cursor-start" {
            let b = found.ok_or("cursor-start: no cursor on the screen")?;
            let fp = [b[0] - at.0, b[1] - at.1, b[2] - b[0], b[3] - b[1]];
            if fp[2] < 8 || fp[3] < 8 || fp[2] > 64 || fp[3] > 64 || fp[0].abs() > 8 || fp[1].abs() > 8 {
                return Err(format!("cursor-start: the cursor's footprint {b:?} does not look like a cursor at {at:?}"));
            }
            self.footprint = Some(fp);
            return Ok(());
        }
        let fp = self.footprint.ok_or(format!("{name}: no footprint learned"))?;
        let (x0, y0) = (at.0 + fp[0], at.1 + fp[1]);
        let want = [x0.max(0), y0.max(0), (x0 + fp[2]).min(self.size.0), (y0 + fp[3]).min(self.size.1)];
        match found {
            Some(b) if b == want => Ok(()),
            other => Err(format!("{name}: the cursor's pixels span {other:?}, expected {want:?} (hot spot at {at:?})")),
        }
    }
}

/// Whether reference images may be written from such a run: only from the CPU
/// renderer's pictures on the plain screen.
fn makes_references(display: qemu::Display, how: &How) -> bool {
    display == qemu::Display::Vga && how.option.is_empty()
}

/// How far two pictures of the same size are apart.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Apart {
    /// The largest difference of a channel.
    worst: u8,
    /// Pixels that are not the same.
    pixels: usize,
}

/// None: they have different sizes.
fn apart(a: &Rgb, b: &Rgb) -> Option<Apart> {
    let far = |(a, b): (&[u8], &[u8])| a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0);
    let all = a.data.chunks(3).zip(b.data.chunks(3)).map(far);
    ((a.width, a.height) == (b.width, b.height)).then(|| all.fold(Apart { worst: 0, pixels: 0 }, |n, far| Apart { worst: n.worst.max(far), pixels: n.pixels + usize::from(far > 0) }))
}

/// The screenshot for a shot line. A picture that a GPU drew is on the screen
/// a moment after the compositor said so (the display's thread puts it
/// there), so its reference has up to 5 s to appear.
fn shown(qmp: &mut Qmp, ppm: &Path, name: &str, line: &str, golden: &Path, how: &How) -> Result<Rgb, String> {
    let want = if how.option.is_empty() { None } else { fs::read(golden.join(format!("{name}.png"))).ok() };
    let want = want.map(|b| png::decode(&b)).transpose()?;
    let end = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        qmp.screendump(ppm, "ppm")?;
        let img = read_ppm(ppm)?;
        let Some(want) = want.as_ref().filter(|_| std::time::Instant::now() < end) else { return Ok(img) };
        let mut seen = img.clone();
        // (What is wrong with the line is told by the caller.)
        let _ = draw_plane(&mut seen, line).map(|_| apply_masks(&mut seen, line));
        if apart(&seen, want).is_some_and(|a| a.worst <= how.near) {
            return Ok(img);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Compares `img` with the reference `name.png`, from which no channel may be
/// further than `near`, and tells how far it is; on a mismatch writes the
/// actual and difference images and returns the reason.
fn compare(img: &Rgb, name: &str, golden: &Path, out: &Path, near: u8) -> Result<Apart, String> {
    let path = golden.join(format!("{name}.png"));
    let want = match fs::read(&path) {
        Ok(b) => png::decode(&b).map_err(|e| format!("reading {}: {e}", path.display()))?,
        Err(_) => return Err(format!("no reference image {} (run with OPOS_GUI_BLESS=1 to make one, then look at it)", path.display())),
    };
    let Some(found) = apart(img, &want) else {
        return Err(format!("{name}: the screen is {}x{}, the reference {}x{}", img.width, img.height, want.width, want.height));
    };
    let Apart { worst, pixels } = found;
    if worst <= near {
        return Ok(found);
    }
    let mut diff = Rgb::new(img.width, img.height);
    let mut first = None;
    for y in 0..img.height {
        for x in 0..img.width {
            let (a, b) = (img.pixel(x, y), want.pixel(x, y));
            if a == b {
                diff.set(x, y, a.map(|c| c / 4));
            } else {
                first.get_or_insert((x, y, a, b));
                diff.set(x, y, [255, 0, 255]);
            }
        }
    }
    let actual = out.join(format!("{name}-actual.png"));
    let diffp = out.join(format!("{name}-diff.png"));
    let _ = fs::write(&actual, png::encode(img));
    let _ = fs::write(&diffp, png::encode(&diff));
    let (x, y, a, b) = first.unwrap();
    Err(format!(
        "{name}: {pixels} pixels differ from the reference (largest channel difference {worst}; first at ({x},{y}): {a:?} instead of {b:?}); see {} and {}",
        actual.display(),
        diffp.display()
    ))
}

/// The shell scenes, in order.
const SHELL_SCENES: &[&str] = &[
    "shell",
    "shell-launcher",
    "shell-launched",
    "shell-snap-preview",
    "shell-snap-left",
    "shell-snap-corner",
    "shell-key-down",
    "shell-key-left",
    "shell-key-right",
    "shell-key-up",
    "shell-toast",
    "shell-toast-gone",
    "shell-minimized",
    "shell-restored",
    "shell-light",
    "shell-light-launcher",
    "shell-light-toast",
    "shell-light-restarted",
];

/// The Terminal scene's screenshots (after the shell's).
const TERMINAL_SCENES: &[&str] =
    &["terminal-start", "terminal-files", "terminal-select", "terminal-mark", "terminal-colors", "terminal-ping", "terminal-ipconfig", "terminal-netstat", "terminal-scrolled"];
/// The menus and dialogs scenes, in order.
const DIALOG_SCENES: &[&str] = &[
    "menus",
    "menus-light",
    "menus-system",
    "dialog",
    "dialog-light",
    "msgbox-info",
    "msgbox-question",
    "msgbox-error",
    "comdlg-color",
    "comdlg-font",
    "comdlg-open-several",
    "comdlg-print",
];

/// The Task Manager and Settings scene's screenshots (after the
/// Terminal's).
const APP_SCENES: &[&str] = &[
    "taskmgr",
    "taskmgr-confirm",
    "taskmgr-ended",
    "taskmgr-gpu",
    "settings-wallpaper",
    "settings-accent",
    "settings-restarted",
    "settings-light",
    "settings-network",
    "settings-network-static",
    "notepad-start",
    "notepad-typed",
    "notepad-saveas",
    "notepad-open",
    "notepad-find",
    "notepad-edited",
    "notepad-prompt",
    "notepad-font",
    "notepad-font-chosen",
    "notepad-pagesetup",
    "notepad-create",
];

/// The File Manager, Image Viewer and Calculator scene's screenshots
/// (after Notepad's).
const FILE_SCENES: &[&str] = &[
    "files-drives",
    "files-pictures",
    "files-new-folder",
    "files-renamed",
    "files-pasted",
    "files-notepad",
    "files-delete",
    "viewer-fit",
    "viewer-actual",
    "viewer-next",
    "viewer-error",
    "viewer-alpha",
    "viewer-light",
    "viewer-open",
    "calc-result",
    "calc-functions",
];

/// The App Store's scene's screenshots (after the real programs').
const STORE_SCENES: &[&str] = &[
    "store-browse",
    "store-installed",
    "store-app",
    "store-update",
    "store-updated",
    "store-tampered",
    "store-badkey",
    "store-remove",
    "store-removed",
    "store-launcher-gone",
    "store-loading",
];

/// The sound scene's screenshots (the last ones).
const SOUND_SCENES: &[&str] = &[
    "sound-panel",
    "sound-panel-muted",
    "sound-panel-outputs",
    "sound-level",
    "sound-level-muted",
    "sound-panel-programs",
    "sound-light-level",
    "sound-light-panel",
    "settings-sound-light",
    "settings-sound",
    "settings-sound-muted",
];

/// What the sound scene did to the volume, in this order: the panel's
/// slider and the M key, the volume keys, Settings' slider and Mute box.
fn check_sound(lines: &[String]) -> Result<(), String> {
    let want = [
        "opshell: volume 40",
        "opshell: volume 40 muted",
        "opshell: volume 40",
        "opshell: volume 42",
        "opshell: volume 42 muted",
        "opshell: volume 44",
        "opshell: volume 42",
        "settings: volume 70",
        "settings: volume 70 muted",
        "settings: volume 70",
        "settings: volume 100",
    ];
    // (A program the scene did not start itself has its name before a line.)
    let said: Vec<&str> = lines.iter().filter_map(|l| ["opshell: volume ", "settings: volume "].iter().find_map(|w| l.find(w)).map(|at| l[at..].trim())).collect();
    if said == want { Ok(()) } else { Err(format!("the sound scene logged the volumes {said:?}, expected {want:?}")) }
}

/// Checks what the App Store's scene logged: the catalogue loaded, Hello
/// App 1.0 installed (with its install time measured) and started from
/// the launcher as 1.0, its update and removal refused while it runs,
/// updated to 1.1 and started as 1.1, the tampered package, the other
/// key's catalogue and the replayed one refused (by the store and by
/// oppkg), Hello App removed.
fn check_store(lines: &[String]) -> Result<(), String> {
    let has = |what: &str| lines.iter().any(|l| l.contains(what));
    let mut missing = Vec::new();
    for want in [
        "store: catalogue: 2 apps, 0 installed",
        "store: installed Hello 1.0",
        "OPOS-METRIC store_install",
        "storeapp: version 1.0 running from C:\\Program Files\\Hello",
        "oppkg: Hello App 1.1 could not be installed: Hello App is running",
        "oppkg: Hello App is running",
        "store: catalogue: 2 apps, 1 installed",
        "store: updated Hello 1.1",
        "storeapp: version 1.1 running from C:\\Program Files\\Hello",
        "store: refused: Tampered App 1.0 was refused: the package is not the one the signed catalogue lists",
        "store: refused: The catalogue was refused: it is signed by a key this system does not trust",
        "store: refused: The catalogue was refused: it is older (serial 1) than one this system has accepted before (serial 2)",
        "oppkg: The catalogue was refused: it is older (serial 1)",
        "store: remove Hello? yes",
        "store: removed Hello",
    ] {
        if !has(want) {
            missing.push(want);
        }
    }
    if has("store: installed Tampered") {
        return Err("the store installed the tampered package".into());
    }
    if missing.is_empty() { Ok(()) } else { Err(format!("the App Store's scene did not log: {missing:?}")) }
}

/// After the store's scene removed the app it installed, `\Program Files`
/// on the disk read back holds nothing: no app's folder, no staging or
/// leftover folder.
fn check_program_files(image: &Path) -> Result<(), String> {
    let got = ctests::read_root_tree(image, "Program Files")?;
    if got.is_empty() { Ok(()) } else { Err(format!("after the store removed its app \\Program Files still holds {:?}", got.keys().collect::<Vec<_>>())) }
}

/// The real programs' scene's files (desktop/tests/apps): Orbits built
/// with MSVC /MT, Swatches with MinGW-w64 UCRT, Order with MSVC /MD (each
/// with the first toolchain when its own is missing), under the names
/// the scene uses, and `long.txt`, 2000 lines for Notepad to scroll.
pub(crate) fn real_programs(out: &Path) -> Result<Vec<(String, Vec<u8>)>, String> {
    let src = ctests::apps_dir();
    let mut files = Vec::new();
    for (name, tool) in [("orbits", "mt"), ("swatches", "mingw-ucrt"), ("order", "md")] {
        if let Some((_, data)) = ctests::build_program_with(&src, name, out, tool)? {
            files.push((format!("{name}.exe"), data));
        }
    }
    let mut text = String::new();
    for i in 1..=2000 {
        text.push_str(&format!("Line {i:04}: the quick brown fox jumps over the lazy dog, {} times.\r\n", i % 97));
    }
    files.push(("long.txt".into(), text.into_bytes()));
    Ok(files)
}

/// The real programs' scene's screenshots (after the File Manager's).
const PROGRAM_SCENES: &[&str] = &["orbits", "swatches", "swatches-about", "swatches-save", "order-invalid", "order"];

/// The pictures of `desktop/tests/pictures` (see
/// tools/gen_app_images.py): names and contents.
fn read_pictures() -> Result<Vec<(String, Vec<u8>)>, String> {
    let dir = crate::root().join("desktop/tests/pictures");
    let mut out = Vec::new();
    for name in ["badge.png", "canyon.jpg", "mosaic.bmp", "notes.txt", "torn.png"] {
        out.push((name.to_string(), crate::read(&dir.join(name))?));
    }
    Ok(out)
}

/// Checks what the File Manager scene left in `\ctests\pictures` on the
/// disk, read after OpOS shut down: the folder made and renamed
/// (Holiday) with a copy of badge.png and notes.txt moved into it, the
/// folder deleted (Old) gone, the other pictures as they were.
fn check_pictures(image: &Path, pictures: &[(String, Vec<u8>)]) -> Result<(), String> {
    let got = ctests::read_tree(image, "pictures")?;
    let original = |n: &str| pictures.iter().find(|p| p.0 == n).map(|p| p.1.clone());
    let mut want: std::collections::BTreeMap<String, Option<Vec<u8>>> = std::collections::BTreeMap::new();
    for n in ["badge.png", "canyon.jpg", "mosaic.bmp", "torn.png"] {
        want.insert(n.into(), original(n));
    }
    want.insert("Holiday".into(), None);
    want.insert("Holiday\\badge.png".into(), original("badge.png"));
    want.insert("Holiday\\notes.txt".into(), original("notes.txt"));
    if got == want {
        return Ok(());
    }
    let describe = |m: &std::collections::BTreeMap<String, Option<Vec<u8>>>| {
        m.iter().map(|(k, v)| match v {
            Some(d) => format!("{k} ({} bytes)", d.len()),
            None => format!("{k}\\"),
        }).collect::<Vec<_>>().join(", ")
    };
    Err(format!("after the File Manager scene \\ctests\\pictures holds {}; expected {}", describe(&got), describe(&want)))
}

/// The grey the harness paints masked rectangles with.
const MASK: [u8; 3] = [0x80, 0x80, 0x80];

/// Paints the rectangles a shot line names (`mask=x0,y0,x1,y1,...`,
/// screen coordinates) grey: what changes from run to run.
fn apply_masks(img: &mut Rgb, line: &str) -> Result<(), String> {
    let Some(v) = field(line, "mask") else { return Ok(()) };
    if v.is_empty() || v.len() % 4 != 0 {
        return Err(format!("bad mask= in {line:?}"));
    }
    for r in v.chunks(4) {
        let (x0, y0) = (r[0].max(0), r[1].max(0));
        let (x1, y1) = (r[2].min(i64::from(img.width)), r[3].min(i64::from(img.height)));
        for y in y0..y1 {
            for x in x0..x1 {
                img.set(x as u32, y as u32, MASK);
            }
        }
    }
    Ok(())
}

/// Registers the shell scene's program `snap` for the launcher, pinned to the
/// dock, and the real programs' scene's two for the launcher; all are in
/// `ctests` on the disk `letter`.
pub(crate) fn register_programs(s: &mut Session, letter: &str, snap: &str) -> Result<(), String> {
    let progs = "HKLM\\SOFTWARE\\OpOS\\Shell\\Programs";
    for (key, name, value) in [
        ("SnapTest", "Command", format!("{letter}\\ctests\\{snap}")),
        ("SnapTest", "Pinned", "1".into()),
        ("Orbits", "Command", format!("{letter}\\ctests\\orbits.exe")),
        ("Swatches", "Command", format!("{letter}\\ctests\\swatches.exe")),
    ] {
        s.send_serial(&format!("reg set {progs}\\{key} {name} {value}\n"))?;
        let l = s.wait_for(|l| l.contains("OPOS-REG"), Duration::from_secs(20)).ok_or("the kernel shell did not answer `reg set`")?;
        if !l.contains(&format!("OPOS-REG set {name}")) {
            return Err(format!("registering {key} for the launcher: {}", l.trim()));
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn drive(s: &mut Session, port: u16, out: &Path, golden: &Path, bless: bool, program: Option<&[String; 9]>, store: Option<&str>, display: qemu::Display, how: &How) -> Result<String, String> {
    let secs = Duration::from_secs;
    s.wait_for(|l| l.contains("OPOS-SHELL-READY"), secs(90)).ok_or("the shell did not start")?;
    let mut qmp = Qmp::connect(port)?;
    let mut scenes: Vec<&str> = SCENES.to_vec();
    match program {
        Some([p, i, t, th, sn, c, te, dl, tm]) => {
            let letter = s
                .lines
                .iter()
                .find(|l| l.contains("\"OPOS-CTEST\""))
                .and_then(|l| l.split_whitespace().next().map(String::from))
                .ok_or("the windows scene's disk was not mounted")?;
            register_programs(s, &letter, sn)?;
            // The store's: the main test repository, and the test key
            // trusted (by this run's system only).
            if let Some(base) = store {
                for (key, name, value) in [
                    ("HKLM\\SOFTWARE\\OpOS\\Store".to_string(), "Repository".to_string(), format!("{base}main/")),
                    (format!("HKLM\\{}", opos_pkg::sign::TRUSTED_KEYS), opos_pkg::sign::TEST_KEY_NAME.to_string(), crate::store::test_public_hex()),
                ] {
                    s.send_serial(&format!("reg set {key} {name} {value}\n"))?;
                    let l = s.wait_for(|l| l.contains("OPOS-REG"), secs(20)).ok_or("the kernel shell did not answer `reg set`")?;
                    if !l.contains(&format!("OPOS-REG set {name}")) {
                        return Err(format!("setting the store's {name}: {}", l.trim()));
                    }
                }
            }
            s.send_serial(&format!(
                "run {} test {letter}\\ctests\\{p} {letter}\\ctests\\{i} {letter}\\ctests\\{t} {letter}\\ctests\\{th} {letter}\\ctests\\{sn} {letter}\\ctests\\{c} {letter}\\ctests\\{te} {letter}\\ctests\\{dl} {letter}\\ctests\\{tm}{}\n",
                how.opcomp(),
                store.map_or(String::new(), |b| format!(" {b}"))
            ))?;
            scenes.extend(["windows", "windows-moved", "input-start", "input-moved", "input-sized", "input-typed", "text"]);
            scenes.extend(["controls", "controls-light", "controls-dropped"]);
            scenes.extend(DIALOG_SCENES);
            scenes.extend(["theme", "theme-light", "theme-light-hover", "theme-hover", "theme-pressed", "theme-maximized"]);
            scenes.extend(SHELL_SCENES);
            scenes.extend(TERMINAL_SCENES);
            scenes.extend(APP_SCENES);
            scenes.extend(FILE_SCENES);
            scenes.extend(PROGRAM_SCENES);
            if store.is_some() {
                scenes.extend(STORE_SCENES);
            }
            scenes.extend(SOUND_SCENES);
        }
        None => s.send_serial(&format!("run {} test\n", how.opcomp()))?,
    }
    s.wait_for(|l| l.contains("OPOS-GUI-BEGIN"), secs(60)).ok_or("opcomp.exe did not start its test")?;
    let mut shots: Vec<(String, Rgb)> = Vec::new();
    // Where pictures need not be the references': how far they are.
    let mut far = String::new();
    let mut failures = Vec::new();
    let mut png_checked = false;
    let mut pointer = PointerModel { size: (0, 0), at: None, background: [0; 3], footprint: None };
    let mut injected = 0;
    let mut usb_injected = 0;
    let mut planes = 0;
    let mut last_shot = String::new();
    loop {
        let line = s
            .wait_for(
                |l| {
                    l.contains("OPOS-GUI-SHOT") || l.contains("OPOS-GUI-DONE") || l.contains("OPOS-RUN") || l.contains("OPOS-INJECT ") || l.contains("OPOS-INJECT-PACED ")
                },
                secs(300),
            )
            .ok_or("opcomp.exe stopped showing scenes")?;
        if line.contains("OPOS-RUN") {
            return Err(format!("opcomp.exe ended early: {}", line.trim()));
        }
        // `OPOS-INJECT-PACED count gap_ms spec`: the frame-time tests'
        // input, paced.
        if let Some((_, rest)) = line.split_once("OPOS-INJECT-PACED ") {
            let mut f = rest.trim().splitn(3, ' ');
            let (count, gap, spec) = (f.next(), f.next(), f.next());
            let (Some(count), Some(gap), Some(spec)) = (count.and_then(|c| c.parse::<u32>().ok()), gap.and_then(|g| g.parse::<u64>().ok()), spec) else {
                return Err(format!("bad paced injection: {}", line.trim()));
            };
            qmp.inject_paced(spec, count, Duration::from_millis(gap)).map_err(|e| format!("injecting {spec:?} {count} times: {e}"))?;
            for _ in 0..count {
                pointer.inject(spec);
            }
            injected += count;
            continue;
        }
        if let Some((_, spec)) = line.split_once("OPOS-INJECT ") {
            let spec = spec.trim();
            let routed = if usb_segment(&last_shot) {
                // The kernel logs the mouse once it is enumerated (and polled).
                const MOUSE: &str = "usb: QEMU USB Mouse";
                if !s.lines.iter().any(|l| l.contains(MOUSE)) {
                    s.wait_for(|l| l.contains(MOUSE), secs(30)).ok_or("the USB mouse was not enumerated")?;
                }
                usb_injected += 1;
                format!("dev:usb-mouse {spec}")
            } else {
                spec.to_string()
            };
            qmp.inject(&routed).map_err(|e| format!("injecting {routed:?}: {e}"))?;
            pointer.inject(spec);
            injected += 1;
            continue;
        }
        if let Some((_, rest)) = line.split_once("OPOS-GUI-DONE") {
            if rest.trim() != "failures=0" {
                return Err(format!("opcomp.exe reported {}", rest.trim()));
            }
            break;
        }
        let name = line.split_once("OPOS-GUI-SHOT ").and_then(|x| x.1.split_whitespace().next()).unwrap_or_default().to_string();
        if !scenes.contains(&name.as_str()) {
            return Err(format!("opcomp.exe showed an unknown scene {name:?}"));
        }
        let ppm = out.join(format!("{name}.ppm"));
        let _ = fs::remove_file(&ppm);
        let mut img = shown(&mut qmp, &ppm, &name, &line, golden, how)?;
        if !png_checked {
            // QEMU's own PNG (written with zlib) must read back as the
            // same pixels with the harness's reader.
            let p = out.join(format!("{name}-qemu.png"));
            let _ = fs::remove_file(&p);
            qmp.screendump(&p, "png")?;
            let theirs = png::decode(&fs::read(&p).map_err(|e| e.to_string())?).map_err(|e| format!("reading QEMU's PNG: {e}"))?;
            if theirs != img {
                failures.push(format!("{name}: QEMU's PNG and PPM screenshots read differently"));
            }
            png_checked = true;
        }
        match draw_plane(&mut img, &line) {
            Ok(true) if display == qemu::Display::Vga => failures.push(format!("{name}: a cursor plane on a display that has none: {}", line.trim())),
            Ok(true) => planes += 1,
            Ok(false) if display == qemu::Display::VirtioGpu && name.starts_with("cursor-") => {
                failures.push(format!("{name}: the pointer is not on virtio-gpu's cursor plane: {}", line.trim()))
            }
            Ok(false) => {}
            Err(e) => failures.push(format!("{name}: {e}")),
        }
        if let Err(e) = apply_masks(&mut img, &line) {
            failures.push(format!("{name}: {e}"));
        }
        if bless && name != "damage-full" {
            fs::create_dir_all(golden).map_err(|e| e.to_string())?;
            let p = golden.join(format!("{name}.png"));
            fs::write(&p, png::encode(&img)).map_err(|e| format!("writing {}: {e}", p.display()))?;
            println!("    wrote {}", p.display());
        } else if !bless && name != "damage-full" {
            match compare(&img, &name, golden, out, how.near) {
                Ok(a) if how.near > 0 => far.push_str(&format!("\n  {name}: {} in 255 at most, {} pixels differ", a.worst, a.pixels)),
                Ok(_) => {}
                Err(e) => failures.push(e),
            }
        }
        if name.starts_with("cursor-") {
            if let Err(e) = pointer.check(&name, &line, &img) {
                failures.push(e);
            }
        }
        println!("    {name}: {}x{} captured", img.width, img.height);
        last_shot = name.clone();
        shots.push((name, img));
        s.send_serial("\n")?;
    }
    let run = s.wait_for(|l| l.contains("OPOS-RUN opcomp.exe"), secs(60)).ok_or("opcomp.exe did not exit")?;
    if !run.contains("exit=0x00000000") {
        failures.push(format!("opcomp.exe: {}", run.trim()));
    }
    let names: Vec<&str> = shots.iter().map(|(n, _)| n.as_str()).collect();
    if names != scenes {
        failures.push(format!("scenes shown: {names:?}, expected {scenes:?}"));
    }
    if injected == 0 || usb_injected == 0 {
        failures.push(format!("opcomp.exe asked for {injected} inputs, {usb_injected} of them for the USB mouse"));
    }
    if program.is_some() {
        if let Err(e) = check_input_program(&s.lines) {
            failures.push(e);
        }
        if let Err(e) = check_theme_program(&s.lines) {
            failures.push(e);
        }
        if let Err(e) = check_shell_program(&s.lines) {
            failures.push(e);
        }
        if let Err(e) = check_apps(&s.lines) {
            failures.push(e);
        }
        if let Err(e) = check_files(&s.lines) {
            failures.push(e);
        }
        if let Err(e) = check_programs(&s.lines) {
            failures.push(e);
        }
        if store.is_some() {
            if let Err(e) = check_store(&s.lines) {
                failures.push(e);
            }
        }
        if let Err(e) = check_sound(&s.lines) {
            failures.push(e);
        }
    }
    let get = |n: &str| shots.iter().find(|(m, _)| m == n).map(|(_, i)| i);
    if let (Some(a), Some(b)) = (get("damage"), get("damage-full")) {
        if a != b {
            let n = a.data.chunks(3).zip(b.data.chunks(3)).filter(|(x, y)| x != y).count();
            failures.push(format!("the damage-limited frame differs from the full redraw in {n} pixels"));
        }
    }
    // The console has the screen again: cleared to its background, with
    // the shell's text on it (on virtio-gpu the display thread flushes it
    // a moment after the shell prints, so look for up to 5 s).
    s.send_serial("echo gui-console-back\n")?;
    s.wait_for(|l| l.trim() == "gui-console-back", secs(20)).ok_or("the shell did not answer after the compositor")?;
    let ppm = out.join("console.ppm");
    let end = std::time::Instant::now() + secs(5);
    loop {
        qmp.screendump(&ppm, "ppm")?;
        let img = read_ppm(&ppm)?;
        let total = u64::from(img.width) * u64::from(img.height);
        let bg = img.data.chunks(3).filter(|p| *p == CONSOLE_BG).count() as u64;
        if bg * 100 >= total * 90 && bg != total {
            break;
        }
        if std::time::Instant::now() > end {
            failures.push(format!(
                "after the compositor the console does not have the screen: {}% of it is the console's background (the threads' states follow in the serial log)",
                bg * 100 / total
            ));
            // For whoever looks into it: where the display thread is.
            let _ = s.send_serial("threads\n");
            let _ = s.wait_for(|l| l.contains(" display "), secs(5));
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    if !failures.is_empty() {
        return Err(failures.join("\n"));
    }
    let backend = display.backend();
    let plane = if planes > 0 { format!(" ({planes} shots with the pointer on the hardware cursor plane, drawn in by the harness)") } else { String::new() };
    Ok(if bless {
        format!("gui [{backend}]: reference images written for {} scenes (review them before committing)", scenes.len() - 1)
    } else {
        format!(
            "gui [{backend}]: {} scenes match their reference images{}; the damage-limited frame equals the full redraw; QEMU's PNG reads back as its PPM; the cursor follows {injected} injected inputs ({usb_injected} through the USB mouse) to where the harness's model puts it{plane}; the console takes the screen back{far}",
            scenes.len() - 1,
            if program.is_some() {
                " (with six Windows programs' windows, one of them text, one of the standard controls, one in the theme's states, one started, snapped, minimized and restored through the desktop shell; the input program got the drag, the size, the click, the keys and Alt+F4 as it must; the theme program its caption buttons' commands; the shell's program its snaps; Task Manager found and ended a program, Settings' choices took effect, outlasted the shell and were put back, Notepad saved, opened, found, edited and asked through comdlg32's dialogs, and three ordinary GUI programs built with MSVC and MinGW animated, took menu and accelerator commands, asked to save and took an order through a dialog)"
            } else {
                ""
            }
        )
    })
}

/// Checks what the real programs logged in their scene: Orbits paused,
/// started again, ran and measured itself, and ended; Swatches took its
/// accelerators, showed its About box, repainted as it was sized, asked
/// before closing and was told No; Order refused an order with no name,
/// then took the order its mnemonics filled in.
fn check_programs(lines: &[String]) -> Result<(), String> {
    let has = |what: &str| lines.iter().any(|l| l.contains(what));
    let count = |what: &str| lines.iter().filter(|l| l.contains(what)).count();
    let mut missing = Vec::new();
    for want in [
        "orbits: WM_CREATE",
        "orbits: shown",
        "orbits: restarted",
        "orbits: resumed at frame 0",
        "orbits: exit 0",
        "swatches: chose",
        "swatches: view large",
        "swatches: about box closed (1)",
        "swatches: WM_CLOSE: asked to save, answer 7",
        "swatches: exit 0",
        "order: invalid: ",
        "order: MessageBox returned 1",
        "order: name is \"Ada\"",
        "order: quantity is \"3\"",
        "order: ordered 3 large (Cheese) for Ada, Courier, gift wrapped, total $40.20",
    ] {
        if !has(want) {
            missing.push(want);
        }
    }
    if !missing.is_empty() {
        return Err(format!("the real programs did not log {missing:?}"));
    }
    if !lines.iter().any(|l| l.contains("orbits: frames ") && l.contains(" fps;")) {
        return Err("Orbits did not report its frame rate".into());
    }
    if count("swatches: added ") != 2 {
        return Err(format!("Swatches added {} swatches, not 2", count("swatches: added ")));
    }
    // Sized by 60 moves: it is told of many sizes along the way.
    if count("swatches: WM_SIZE 0 ") < 10 {
        return Err(format!("Swatches was told of {} sizes while it was sized", count("swatches: WM_SIZE 0 ")));
    }
    Ok(())
}

/// The frame rate Orbits measured itself (its last "frames A to B: ..."
/// line), as an OPOS-METRIC-like report line: frames a second, its
/// timer's interval, and its drawing and copying times (average and
/// longest, ms).
fn orbits_metric(lines: &[String]) -> Option<String> {
    let l = lines.iter().rev().find(|l| l.contains("orbits: frames ") && l.contains(" fps;"))?;
    let rest = l.split_once("orbits: frames ")?.1;
    let num = |s: &str, after: &str| -> Option<String> { Some(s.split_once(after)?.1.split(|c: char| c != '.' && !c.is_ascii_digit()).next()?.to_string()) };
    let fps = rest.split_once(": ")?.1.split_whitespace().next()?.to_string();
    Some(format!(
        "gdi_program frames={} fps={fps} timer_ms={} timer_max_ms={} draw_ms={} draw_max_ms={} copy_ms={} copy_max_ms={}",
        rest.split(':').next()?.replace(" to ", "-"),
        num(rest, "timer every ")?,
        num(rest.split_once("timer every ")?.1, "(longest ")?,
        num(rest, "drawing ")?,
        num(rest.split_once("drawing ")?.1, "(longest ")?,
        num(rest, "copying ")?,
        num(rest.split_once("copying ")?.1, "(longest ")?,
    ))
}

/// Checks what Task Manager and Settings logged in the apps scene: Task
/// Manager ended tmtest.exe; Settings chose the second wallpaper, the
/// Rose accent, no animations, the light mode, then the defaults.
fn check_apps(lines: &[String]) -> Result<(), String> {
    // Asked, answered Yes, then ended.
    let asked = lines.iter().position(|l| l.contains("taskmgr: end tmtest.exe? yes"));
    let ended = lines.iter().position(|l| l.contains("taskmgr: ended tmtest.exe"));
    match (asked, ended) {
        (Some(a), Some(e)) if a < e => {}
        (None, _) => return Err("Task Manager did not ask before ending tmtest.exe (or was not answered Yes)".into()),
        (_, None) => return Err("Task Manager did not say it ended tmtest.exe".into()),
        _ => return Err("Task Manager ended tmtest.exe before it asked".into()),
    }
    let got: Vec<&str> = lines.iter().filter_map(|l| l.split_once("settings: wallpaper ").map(|x| x.1.trim())).collect();
    let want = [
        "Lagoon, accent 4c8dff, animations on, mode dark",
        "Lagoon, accent d84f7a, animations on, mode dark",
        "Lagoon, accent d84f7a, animations off, mode dark",
        "Lagoon, accent d84f7a, animations off, mode light",
        "Dusk, accent 4c8dff, animations on, mode dark",
    ];
    if got != want {
        return Err(format!("Settings applied {got:?}, expected {want:?}"));
    }
    Ok(())
}

/// Checks what the File Manager, Image Viewer and Calculator logged in
/// their scene, in order: the folders made, renamed and deleted (asked
/// first), the files pasted, the pictures shown and the one refused, the
/// sums and the copy and paste.
fn check_files(lines: &[String]) -> Result<(), String> {
    let pick = |prefix: &str| -> Vec<String> { lines.iter().filter_map(|l| l.split_once(prefix).map(|x| x.1.trim().to_string())).collect() };
    // Paths on the test disk: its letter, from the first folder shown.
    let files = pick("files: ");
    let root = files.iter().find_map(|l| l.strip_prefix("showing ")?.split_once("\\ctests").map(|x| x.0.to_string()));
    let Some(root) = root else { return Err(format!("the File Manager did not show \\ctests: {files:?}")) };
    let pics = format!("{root}\\ctests\\pictures");
    let want_files = [
        format!("made folder {pics}\\New folder"),
        format!("renamed {pics}\\New folder to {pics}\\Trips (new folder)"),
        format!("renamed {pics}\\Trips to {pics}\\Holiday"),
        format!("copied {pics}\\badge.png to the clipboard"),
        format!("pasted {pics}\\badge.png to {pics}\\Holiday\\badge.png"),
        format!("cut {pics}\\notes.txt to the clipboard"),
        format!("moved {pics}\\notes.txt to {pics}\\Holiday\\notes.txt"),
        format!("open {pics}\\Holiday\\notes.txt with notepad.exe {pics}\\Holiday\\notes.txt"),
        format!("made folder {pics}\\New folder"),
        format!("renamed {pics}\\New folder to {pics}\\Old (new folder)"),
        "delete Old? yes".to_string(),
        format!("deleted {pics}\\Old"),
        format!("open {pics}\\canyon.jpg with viewer.exe {pics}\\canyon.jpg"),
    ];
    let got_files: Vec<&String> = files.iter().filter(|l| !l.starts_with("showing ")).collect();
    if got_files.iter().map(|s| s.as_str()).ne(want_files.iter().map(|s| s.as_str())) {
        return Err(format!("the File Manager logged {got_files:?}, expected {want_files:?}"));
    }
    let viewer = pick("viewer: ");
    let open_chose = format!("Open chose {pics}\\mosaic.bmp");
    let want_viewer = [
        "showing canyon.jpg 960x640 (2 of 4)",
        "actual size canyon.jpg",
        "showing mosaic.bmp 240x160 (3 of 4)",
        "cannot open torn.png: the file is cut short",
        "showing badge.png 200x200 (1 of 4)",
        open_chose.as_str(),
        "showing mosaic.bmp 240x160 (3 of 4)",
    ];
    if viewer.iter().map(|s| s.as_str()).ne(want_viewer) {
        return Err(format!("the Image Viewer logged {viewer:?}, expected {want_viewer:?}"));
    }
    let calc = pick("calc: ");
    let want_calc = ["ready", "0.3 * 3 = 0.9", "sqr(sqrt(2)) = 2", "copied 2", "pasted 2"];
    if calc.iter().map(|s| s.as_str()).ne(want_calc) {
        return Err(format!("the Calculator logged {calc:?}, expected {want_calc:?}"));
    }
    Ok(())
}

/// Checks what the theme scene's program (wintheme.c) printed: the
/// system commands its caption buttons sent and the sizes they made, in
/// order.
fn check_theme_program(lines: &[String]) -> Result<(), String> {
    let got: Vec<&str> = lines.iter().filter_map(|l| l.split_once("wintheme: ").map(|x| x.1.trim())).collect();
    // Shown (its first WM_SIZE), maximize (SIZE_MAXIMIZED), the restore
    // button (SIZE_RESTORED), the minimize button (SIZE_MINIMIZED), the
    // program's restore, the close button.
    let want = [
        "WM_SIZE 0",
        "WM_SYSCOMMAND f030",
        "WM_SIZE 2",
        "WM_SYSCOMMAND f120",
        "WM_SIZE 0",
        "WM_SYSCOMMAND f020",
        "WM_SIZE 1",
        "restore",
        "WM_SIZE 0",
        "WM_SYSCOMMAND f060",
        "closed",
    ];
    if got != want {
        return Err(format!("the theme program printed {got:?}, expected {want:?}"));
    }
    Ok(())
}

/// Checks what the shell scene's program (winsnap.c) printed: the system
/// commands it got, in order: the two caption drags (SC_MOVE), the
/// Win+arrow keys the shell forwarded (SC_SNAP), the Win+Up and Win+Down
/// that maximize and restore (SC_SNAP too: the window's DefWindowProc
/// maximizes and restores), the minimize button, the dock's restore, and
/// Alt+F4.
fn check_shell_program(lines: &[String]) -> Result<(), String> {
    let got: Vec<&str> = lines.iter().filter_map(|l| l.split_once("winsnap: WM_SYSCOMMAND ").map(|x| x.1.trim())).collect();
    let mut want = vec!["f010", "f010"];
    want.extend(["f1e0"; 9]);
    want.extend(["f020", "f120", "f060"]);
    if got != want {
        return Err(format!("the shell scene's program got the system commands {got:?}, expected {want:?}"));
    }
    if !lines.iter().any(|l| l.contains("winsnap: closed")) {
        return Err("the shell scene's program did not end".into());
    }
    Ok(())
}

/// Checks what the input scene's program (wininput.c) printed: its
/// "wininput: " lines must be exactly those the injected input makes,
/// given where the window started.
fn check_input_program(lines: &[String]) -> Result<(), String> {
    let got: Vec<&str> = lines.iter().filter_map(|l| l.split_once("wininput: ").map(|x| x.1.trim())).collect();
    let start = got.first().and_then(|l| l.strip_prefix("start ")).ok_or(format!("the input program did not print its start: {got:?}"))?;
    let r: Vec<i32> = start.split_whitespace().map(|n| n.parse().unwrap_or(0)).collect();
    if r.len() != 4 {
        return Err(format!("the input program's start is {start:?}"));
    }
    // Dragged by (80, 60), then sized by (60, 40) at its bottom-right
    // corner; a click on the pad at (60, 60); "Hello1" typed (Shift for
    // the H); Alt+F4.
    let (l, t, rr, b) = (r[0] + 80, r[1] + 60, r[2] + 80, r[3] + 60);
    let mut want = vec![
        format!("start {} {} {} {}", r[0], r[1], r[2], r[3]),
        "WM_SYSCOMMAND f010".into(),
        "WM_ENTERSIZEMOVE".into(),
        format!("WM_EXITSIZEMOVE {l} {t} {rr} {b}"),
        "WM_SYSCOMMAND f000".into(),
        "WM_ENTERSIZEMOVE".into(),
        format!("WM_EXITSIZEMOVE {l} {t} {} {}", rr + 60, b + 40),
        "WM_LBUTTONDOWN 60 60".into(),
        "WM_KEYDOWN 10".into(),
    ];
    for (vk, ch) in [("48", 'H'), ("45", 'e'), ("4c", 'l'), ("4c", 'l'), ("4f", 'o'), ("31", '1')] {
        want.push(format!("WM_KEYDOWN {vk}"));
        want.push(format!("WM_CHAR {ch}"));
    }
    want.extend(["WM_SYSKEYDOWN 12", "WM_SYSKEYDOWN 73", "WM_SYSCOMMAND f060", "WM_CLOSE", "typed Hello1"].map(String::from));
    if got != want {
        return Err(format!("the input program printed {got:?}, expected {want:?}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_may_be_as_far_from_its_reference_as_the_run_says() {
        let dir = std::env::temp_dir().join(format!("opos-gui-compare-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let mut want = Rgb::new(8, 4);
        want.data.fill(100);
        fs::write(dir.join("shot.png"), png::encode(&want)).unwrap();
        let off = |by: u8, near| {
            let mut img = want.clone();
            img.set(3, 2, [100, 100 - by, 100]);
            img.set(7, 3, [100 + by, 100, 100]);
            compare(&img, "shot", &dir, &dir, near)
        };
        assert_eq!(off(0, 0), Ok(Apart { worst: 0, pixels: 0 }));
        assert_eq!(off(2, 2), Ok(Apart { worst: 2, pixels: 2 }));
        assert!(off(3, 2).unwrap_err().contains("2 pixels differ from the reference (largest channel difference 3; first at (3,2)"));
        assert!(off(1, How::default().near).is_err(), "the CPU renderer's are exact");
        assert!(compare(&Rgb::new(4, 8), "shot", &dir, &dir, 255).is_err(), "another size");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn references_come_from_the_cpu_renderer_only() {
        let gpu = How { option: "--renderer=gpu", ..How::default() };
        assert!(makes_references(qemu::Display::Vga, &How::default()));
        assert!(!makes_references(qemu::Display::Vga, &gpu));
        assert!(!makes_references(qemu::Display::VirtioGpu, &How::default()));
    }
}
