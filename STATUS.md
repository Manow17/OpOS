# OpOS status

**Last updated:** 2026-12-29 · **Version:** 0.1.0 · **Phase:** 8 (GPU) done but for its piece 27, the first start on a real chip, which waits until OpOS is finished: 26 of 27 pieces, the review of the phase among them, in [docs/ROADMAP.md](docs/ROADMAP.md#phase-8-gpu); Phase 6 (networking) done: all thirteen pieces in [docs/ROADMAP.md](docs/ROADMAP.md#phase-6-networking) and the review of the phase, and what the review left; the design in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md#networking-phase-6); Phase 5 (desktop) done: all fifteen pieces and the review of the phase; Phase 7 (audio and game input) done: all twenty-two pieces and the review of the phase, in [docs/ROADMAP.md](docs/ROADMAP.md#phase-7-audio-and-game-input), the design in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md#audio-and-game-input-phase-7)

This file lists what works, what is partial and what is missing. "Works"
means an automated test covers it. Anything without a test is listed under
partial or missing.

## How it is verified

`cargo xtask test` runs (`.\build.ps1` runs the same, where the PowerShell
execution policy allows scripts) what is listed here, most of it side by
side (about seven minutes when what Windows prints is known from
an earlier run, ten to fifteen when it is not; 45 before). Speed figures come from `cargo xtask
test --one-by-one`; [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md#testing)
says how the steps share the PC:

1. **1,259 host unit tests** (the counts below as the run of Phase 6 piece 3, on piece 10c, printed them; piece 11 added 5 to `opos-net` and 1 to `opos-winabi`; piece 4 added 24 to `opos-net` and 2 to the harness's peer; piece 5 added 5 to `opos-net`, now 142, and 3 to `opos-winabi`; piece 7 added the 23 of `opos-dns` and 1 to the harness's peer; piece 8 added 37 to `opos-net`, now 179, and 2 to the harness's peer; piece 12 added 10 to `opos-crypto`, the 8 of `opos-http`, the 6 of `opos-inflate`, the 16 of `opos-pkg` and 2 to the harness's store repository and HTTP server; piece 13 added 32 to `opos-net`, now 218 with one ignored, 4 to `opos-dns`, 2 to `opos-http`, 7 to `opos-pkg`, 1 to `opos-gdi`, 1 to the harness, and the 6 of `opos-fuzz`; Phase 6's leftovers added 4 to `opos-net`, now 222 with one ignored, 8 to `opos-pkg` and 2 to the harness).
   - 31 for the FAT16, ISO 9660/El Torito and initrd writers, which read the
     generated images back with an independent reader, for the PNG
     reader and writer of the GUI test (round trips, stored, fixed and
     dynamic deflate blocks, checksums, damaged files), and for the specs
     of injected input that become QMP `input-send-event` commands (also
     routed to one USB device, and USB devices unplugged and plugged in),
     and for the USB disk's QEMU arguments; since Phase 6 piece 1 also
     the network peer's own encoders (QEMU's stream framing cut at every
     size, broken lengths refused, Ethernet headers, the test frames and
     the byte-for-byte check of frames the guest sent, padding included),
     the virtio-net device's QEMU arguments, and the peer against a client
     that plays QEMU over a real connection; since piece 9 also the
     e1000e's QEMU arguments on the second link, the guest's requests
     naming their peer, and the peer's own IPv4, TCP and UDP checksum
     checks (right, wrong header, wrong segment, both, no UDP checksum,
     padding after the datagram, a frame too short); since piece 2 the peer's
     own IPv4, ICMP, UDP and DHCP encoders and reassembly, slirp's QEMU
     arguments on either model, and the harness's UDP echo service; since
     piece 3 the peer's own TCP segments (checksum over the
     pseudo-header, options, sequence order across the wrap) and the
     harness's TCP service (echo, source and sink, a wrong byte reported).
   - 113 for the protocol stack (`opos-net`, Phase 6 pieces 2 and 3, run in
     release by their own step): hand-made packets for every rule of the
     Ethernet, ARP, IPv4, ICMP and UDP headers (each refusal counted under
     its reason), addresses and masks, fragments of one datagram in all 24
     orders of four, exact copies, overlaps and two ends (the datagram
     dropped), the reassembly limits and its timeout with ICMP time
     exceeded; the neighbour cache (three tries a second apart, packets
     held and dropped, reachable and stale, the merge rule, eviction);
     conflict probes, announcements and defence with Windows's timing; the
     routing table and ICMP errors' rate limit; UDP sockets (binding,
     ephemeral ports, broadcast, port unreachable back to the socket,
     datagrams up to 65,507 bytes); loopback; the DHCP client on simulated
     time against the tests' own server (lease, renewal at T1, rebinding
     at T2, expiry, NAK, DECLINE after a conflict, INIT-REBOOT, back-off,
     bad and hostile messages, option overload); two stacks on a simulated
     link, clean (everything delivered once) and losing 5% and duplicating
     3% (200 seeded runs: only what was sent arrives, intact); and a million mutated packets of each
     protocol (ARP, IPv4 with ICMP, UDP, fragments, DHCP) that may only be
     dropped, counted and bounded. Since piece 3, TCP: the segment format
     and sequence arithmetic, Reno's window, the sequence numbers; 41
     exchanges written out segment by segment (every opening and closing
     path with simultaneous open and close, TIME-WAIT, each RST and SYN
     rule with RFC 5961's challenge ACKs, SYN-SENT's rules, the SYN,
     SYN-ACK and data back-offs to their timeouts at 1, 2, 4, 8 and 16 s
     and 300 ms doubling, RTT samples, delayed ACKs, Nagle, silly-window
     avoidance, zero-window probes, keep-alives, MSS, out-of-order data
     and its 256-range limit, fast retransmit and NewReno, closes with
     unread data, FIN-WAIT-2's timeout, listeners' backlog and half-open
     limits, ICMP errors, 200 KB on loopback); two stacks on a link that
     loses up to 5%, duplicates and reorders, each side a random program
     of writes, reads, shutdowns and closes (2,000 seeds, every stream
     byte-exact both ways and every connection closed; tens of thousands
     of seeds passed while it was built); and a million mutated TCP
     segments. Since piece 8, IPv6: addresses as RFC 4291 reads and RFC
     5952 writes them; the header chain and every fragment rule; 18
     exchanges written out packet by packet (an advertisement giving an
     address after three probes, MLD and router solicitations; a duplicate
     by advertisement and by another host's probe, identifiers formed
     again three times and given up; an unreachable neighbour reported to
     an echo and a UDP socket; unreachability detection's delay and three
     probes; redirects obeyed only from the router; packet too big and the
     MSS; fragments in three orders, copies, overlaps, a short middle
     fragment, a cut chain, a lone first fragment's time exceeded; hostile
     extension headers drawing the parameter problems RFC 8200 asks for
     and no error about an error; echoes, port unreachable and its rate
     limit; MLD queries; lifetimes; RFC 6724's destination order;
     dual-stack UDP and TCP sockets, a listener beside a connection in
     TIME-WAIT); TCP between two stacks over IPv6 (40
     seeded runs, neighbours found over the same bad link); and a million
     mutated packets each of ICMPv6 with neighbour discovery, extension
     headers with UDP and TCP, and fragments. The network peer's own IPv4,
     IPv6, ARP, ICMP, UDP, DHCP and TCP encoders and the harness's UDP echo
     and TCP services are among the harness's tests.
   - 27 for the DNS messages and resolver (`opos-dns`, Phase 6 piece 7,
     run in release by their own step): names (text, escapes, limits),
     compression pointers followed only backwards (every pointer target
     of a message tried, every truncation of every test message refused),
     records that must fill their length, 64 records a section, 300,000
     mutated and 100,000 random messages that may only be refused;
     addresses and reverse names, the hosts file, the cache's countdown
     and eviction, RFC 6724's examples; and the resolver on a simulated
     clock and network: A and AAAA cached, ports in use, CNAME chains and
     loops, negative answers and their TTL, SERVFAIL and the next server,
     negative answers ruling out one adapter, Windows's retry schedule, a
     lost reply, a late one, truncation and TCP, spoofed replies (id,
     port, address, question), FORMERR to EDNS(0), hostile answers;
     since piece 13 answers of more than 64 records, FORMERR without the
     question, a clock read before an entry was stored, and RFC 6724's
     order with IPv4-mapped destinations.
   - 25 for `opos-crypto` (Phase 6 pieces 1 and 12): ChaCha20 against every test
     vector of RFC 8439's sections 2.1-2.4 and appendices A.1 (all five)
     and A.2 (the third), the keystream however the data is cut, the
     32-bit block counter never wrapping; the generator's output being the
     keystream after its next key, the same however it is asked for,
     every byte wiped from its buffer once handed out, reseeding, the
     pool spreading each input bit over about half the key, a million
     bytes and 100,000 words looking uniform, and bounded draws without
     bias.
     Since piece 12, SHA-512 against NIST's examples (one block, two
     blocks, empty, a million `a`), fed in every way it can be cut, and
     21 digests Windows's own SHA512 class computed over lengths around
     the padding's edges; Ed25519 against RFC 8032's vectors TEST 1, 2,
     3, 1024 and SHA(abc) (public keys, signatures, verification), every
     single-bit change of a key, message or signature refused, S at or
     above L and non-canonical points refused, the base point against
     the RFC's decimal coordinates, the field and the scalars against
     their definitions.
   - 10 for the HTTP client (`opos-http`, Phase 6 piece 12, run in release
     by its own step): URLs, the request's bytes, Content-Length,
     chunked and to-the-close bodies fed one byte at a time and in every
     split, heads that break RFC 9112's rules (both Transfer-Encoding and
     Content-Length, two lengths, folded lines, a space before the colon,
     101, data after the end, the head and body limits), downloads with
     redirects (same host only, five at most) over a scripted connector,
     and 200,000 mutated responses that may only be refused; since piece
     13 a server sending a byte at a time against the download's deadline.
   - 29 for packages (Phase 6 piece 12, their own step): 6 of
     `opos-inflate` (a deflate stream Windows's DeflateStream made, stored
     blocks, a buffer never overrun, every truncation an error, bit flips
     without a panic, the checksums) and 23 of `opos-pkg`: deflate and
     ZIP round trips (empty files, folders, UTF-8 names), an archive
     Windows's `Compress-Archive` made, ZIP's corner cases (a comment
     that must reach the end, bytes before the archive, encryption,
     other methods, ZIP64 and several disks refused, local headers, CRCs
     and counts that disagree, the limits, entries that share bytes,
     names that must be refused, duplicates ignoring case), mutated archives,
     manifests, versions and catalogues, the test key, signatures over
     altered bytes and by other keys refused, install, update and remove
     on a system in memory, the power cut after every single operation of
     each and recovered, repositories (tampered packages and catalogues,
     sizes and digests, names and versions that disagree), and the
     trusted keys read from the registry; since piece 13 a signature
     with a multi-byte character, folders the store did not install,
     other programs' launcher names, downgrades, a second installer, and
     the review's other findings.
   - 6 for the fuzzer (`opos-fuzz`, Phase 6 piece 13), then a short
     campaign (every target for 2 s, a fixed seed) in the same step: a
     panic and memory beyond the limit are caught and the input saved,
     record lists survive damage, the Internet checksum against RFC
     1071's example, and the generators make inputs the parsers mostly
     take (between a fifth and almost all, so both sides are reached).
   - 61 for the storage crate (GPT, OpFS, FAT). Among them:
     - a model-based random test that checks OpFS against an in-memory
       model;
     - crash simulation at hundreds of points, where each pending write is
       kept, lost, cut to a prefix of its sectors or reduced to a random
       subset of them;
     - commit and read failures injected at every possible point;
     - crafted and damaged images, which must give errors and never a
       panic.
   - 18 for the registry hive format (`opos-hive`): round trips of every
     kind of cell, random edits against a model, damaged files (which may
     not make the reader allocate more than the file holds), and hives
     exchanged with Windows through `RegLoadAppKey`.
   - 33 for the compositing library (`opos-gfx`): blending of every
     channel value against a plain reference, the SSE2 code bit for bit
     against the scalar code, regions against a pixel model, the coverage
     of rounded corners against the exact area, random scene edits for
     which damage-limited composition must equal a full redraw and a
     reference renderer (with glass, shadows and scaled layers since
     piece 7), and the cursor's arrow (premultiplied, its shape, its
     coverage against the polygon's exact area); since piece 7 also the
     backdrop blur of any rectangle against the whole screen blurred by
     the definition (radii 1-9), soft shadows' tables and rows against
     the rounded rectangle's coverage blurred pixel by pixel, the blur's
     and the shadows' divisions done by multiplication against true
     division, easing curves and animations by frame number, and the
     theme's drawing helpers (rounded rectangles' coverage, one-pixel
     rims, crisp symmetric glyphs); since piece 14 the four wallpapers
     (opaque, all different, the default for an unknown one); since
     piece 15 a glass layer's kept backdrop (every frame of a pop, a
     change of the panel's own content, a change below it, a layer put
     between them and taken away, each against the reference).
   - 21 for GDI's algorithms (`opos-gdi`, shared by gdi32 and the
     kernel): random region operations against a pixel model, the
     rectangles Windows lists for two overlapping rectangles, lines'
     pixels and end points, a triangle's pixels and the two fill modes as
     measured on Windows, 16-bit colours and palette matching as
     measured, every pixel depth read and written back, and the binary
     and ternary raster operations against Windows's tables; since piece
     15 the SSE2 row copy (lengths either side of its 16- and 64-byte
     steps, overlapping forwards and backwards, against `copy_within`)
     and row fill (nothing written past either end); since Phase 6
     piece 10a the curves as Windows makes them (ellipses' and round
     rectangles' Bézier points and the polygons of Béziers, against
     paths GetPath gave on Windows), lines in sixteenths of a pixel
     against Windows's pixels, whole-pixel lines keeping the measured
     rule, and a line of 2^27 pixels costing only what the clip shows.
   - 14 for text (`opos-font`, `opos-fontgen`): the rasterizer's coverage
     of every pixel against the exact area computed another way (the
     polygon clipped to the pixel) for random simple polygons,
     rectangles and pixel-aligned edges, holes and windings, overlapping
     contours (their union), a self-crossing contour (non-zero winding)
     and curves; Op Mono's box-drawing, block and shade characters must
     stay inside their cell and their lines reach its edges where they
     join the next cell's; the committed font files must be what the
     generator writes, byte for byte, and the reader must read them.
   - 25 for the image decoders (`opos-image`):
     - BMP of every header (core, info, V2-V5), depth (1 to 32 bits),
       compression (RLE4, RLE8, bit fields, alpha bit fields) and row
       order, against the pixels the files were made from;
     - CRC-32 and Adler-32 against known values, and inflate of stored,
       fixed and dynamic blocks (and random mixes of them) against the
       data, with its errors;
     - PNG of every colour type, bit depth and filter, interlaced or not,
       with colour keys and palette alpha, against the samples;
     - 33 BMP and PNG files Windows encoded (WIC) from known pixels, which
       must decode to those pixels exactly;
     - the inverse DCT against its definition (within 1); JPEG files with
       restart markers or separate scans must decode exactly as the same
       image without them; 14 JPEG files (Windows's own 4:4:4, 4:2:2,
       4:2:0, 4:4:0 and greyscale encodings and the test encoder's
       restart intervals, separate scans, 4:1:1, 4:4:0, RGB and
       greyscale files) must stay within 4 per channel of Windows's own
       decoding of them (measured: at most 3, mean at most 0.28);
     - progressive, arithmetic-coded, lossless, 12-bit and CMYK files
       refused; every truncation of 24 files and 144,000 mutated ones
       (CRCs made right again half the time) give errors, never a panic
       or an allocation beyond the limits.
   - 5 for snap tiling (`opos-winabi`): the halves and the quarters tile
     the work area exactly, what a drag does at every edge and corner
     zone, the Win+arrow keys walked through every state and back, and a
     window dragged out of a snap keeping the place it was grabbed by.
   - 23 for console screen buffers (`opos-console`, which the kernel's
     consoles and kernel32 share), each case as measured on Windows:
     writing with and without processed output and wrapping, tabs and
     backspaces at the edges, full lines and the deferred wrap, scrolling
     at the bottom, fills and cells, the cursor and the window,
     scrolling rectangles (clipping, fills), rectangles of cells, sizes
     and windows (fewer rows keep the text at the bottom), other control
     characters shown as code page 437's pictures, SGR as legacy
     attributes (256 and direct colours matched to the 16 text-mode
     colours as Windows matches them), VT cursor movement, erasing,
     margins, the saved cursor and titles, sequences split across writes
     and the alternate screen; since Phase 6 piece 10c the rectangles
     Read/WriteConsoleOutput refuse, the alternate screen resized with
     the Terminal's window, and the columns a snapshot of a very wide
     buffer copies.
   - 38 for the desktop programs' logic (`opos-applib`, piece 13): the
     Calculator's decimals (32 digits, 16 shown, rounding) and keys, the
     File Manager's sorting (natural order), sizes, dates, names and
     paths, and shrinking pictures to fit (exact area averages).
2. **193 kernel self-tests.** The shipped `build/opos.iso` boots in QEMU
   (q35, 4 CPUs, 512 MiB, edk2 UEFI firmware, TCG) with a blank disk on
   each kind of controller: SATA (AHCI), NVMe, virtio-blk and USB mass
   storage, the last on an xHCI USB controller with six devices (a
   keyboard, a mouse, a hub with a tablet behind it, a SuperSpeed USB
   Attached SCSI adapter and the USB disk); the disk tests run on all
   four disks. The test flag
   goes in through QEMU fw_cfg, so the tests run on the same image that
   ships. Some of them run real user programs (PE32+ `.exe` files):
   - `utest.exe` attacks the system-call boundary from user mode;
   - `crash.exe` breaks the rules in 16 different ways and must only kill
     itself, with the NTSTATUS Windows would report;
   - `spin.exe` hogs the CPU or blocks forever, and must still be killable;
   - `ftest.exe` runs 12 groups of file-system-call checks on an OpFS
     volume and on a FAT volume, twice each;
   - a program written to an OpFS volume is started from there, also while
     the volume is busy;
   - `w32hello.exe` imports kernel32, loads a DLL and calls into it;
   - `w32thread.exe` checks APCs (arguments, the CONTEXT, order, waits ended
     by another thread's APC, `NtTestAlert`, an APC before a thread's start
     routine, timer completion routines) and suspend counts;
   - `w32msg.exe` makes windows and sends and posts messages within a
     thread and between two, checks the results and reports their cost.

   Phase 4 added self-tests for the registry (keys, values, handles to
   deleted keys, saving and loading a hive file), events, semaphores,
   mutants (with abandonment), atomic wait-all, timers, wait timeouts,
   named objects, process and thread objects, and console input modes.
   The APC phase added two: a busy thread that is suspended gets no
   processor time, needs as many resumes as suspensions, can be killed and
   stops at the maximum count; and the APCs of a Windows program. The I/O
   phase replaced the pipe test with four: file objects signaled by
   completions (with and without an event, synchronous files, skipping the
   file event, console output); completion ports (order, waits that take
   no packet, a taker that waits, a port closed under a waiting thread,
   packets of a bound file, skip on success); anonymous pipes (a write
   beyond the quota that waits while its data is read, peeking, reads of 0
   bytes, the end of the data, writes without a reader); and named pipes
   (states, messages, the quota, cancelling, disconnecting, instances).
   Shared images and sections added three: two launches of a program from
   a disk share one template (its frames, the file locked against
   writing, freed with the processes, a replaced file read again), with
   the time a second image section of a large DLL saves; memory sections
   (one frame per page across address spaces, read-only and
   copy-on-write views, the commit charge of SEC_COMMIT, SEC_RESERVE and
   copy-on-write views); and file sections (pages read on first touch,
   writes seen by file reads at once and on the disk after a flush and
   when the last section goes, writes to the file seen by views, bytes
   past the end kept out of the file, shrinking refused).
   Phase 5 added two: the frame clock (30 waits: frame numbers, start
   times, a period of 16,666 µs, a deadline ending a wait for a frame far
   ahead, an interrupted wait, no timer entries left behind), and the
   compositor process owning the display (`opcomp.exe selftest`, checked
   from both sides: the console stops drawing and gets the screen back,
   every framebuffer pixel is compared with what was presented, including
   rectangles clipped at the edges and an empty one, present statistics,
   a second owner refused, bad handles, pointers, flags, classes, buffer
   sizes, pitches and rectangle counts refused with NTSTATUS codes, the
   kernel owning and releasing the display after the process; since
   piece 5 also `OpReadCursor` (which replaced piece 2's `OpReadInput`):
   refused to a handle that does not own the display, the cursor read and
   on the screen, a poll and a short wait with no move time out, bad
   pointers and handles refused; since piece 4 the scene
   services: `OpReadScene` and `OpMapSurface` refused to a handle that
   does not own the display, a poll and a 10 ms wait with no change time
   out and leave the serial alone, bad pointers and handles refused, and
   windows without a surface refused).
   Piece 2 added two: the raw input queue's ring (wrapping, lost events
   counted, readers that do not take from each other) and the PS/2
   decoding of mouse packets (signs, overflow, buttons, the wheel, a
   packet out of step, one whose bytes are too far apart, three-byte
   packets) and of key prefixes (E0, E1, error bytes), from bytes made up
   in the test; and injected input. For that test QEMU runs with a QMP
   socket: the test asks for each step with an `OPOS-INJECT` line and the
   harness injects it into the PS/2 keyboard and mouse (18 steps: keys
   down and up, E0 keys, Pause with its E1 codes, moves, a move while the
   left button is held, a move and a button in one packet, the three
   buttons, wheel turns both ways, moves larger than one packet carries,
   a word typed in one burst, and a key while the display is owned).
   Every event must arrive in order with the right values and nothing
   extra, with sequence numbers without gaps and time stamps in order; the
   shell's input stream must get the typed word, and nothing while the
   display is owned.
   Piece 3 added two: the atom tables behind class names, registered
   messages and property names (numbers, names without case, references,
   integer atoms, the longest name), and `w32msg.exe` (above).
   Piece 5 added to the first input test the raw input thread's tables
   (scan codes and virtual keys of the US layout both ways, the state of
   keys with a left and a right side, key messages' lParams), and to
   `w32msg.exe` a key sent with `SendInput` through the raw input thread
   to the program's window, 2,000 times, and the key-state calls.
   Piece 9 added four for USB: the HID decoders (the report descriptors
   of a tablet and of a combined keyboard and mouse, cut and malformed
   descriptors that must be refused, boot keyboard reports turned into
   set 1 codes and shell characters); enumeration (one xHCI controller on
   MSI-X, its USB 2 and USB 3 ports, the five devices with their names,
   IDs, speeds, EP0 packet sizes, ports and route strings, 600 no-op
   commands, 300 control transfers, a stalled request after which EP0
   must still work); 36 input steps injected into the USB keyboard, mouse
   and tablet (also with the mouse in the boot protocol, and across a pipe
   restarted after errors), which must arrive as the PS/2 ones must, and
   a word typed into the shell; and the keyboard and the tablet behind
   the hub unplugged and plugged back in, working afterwards.
   Piece 10 added three for USB mass storage, besides every disk test
   running on the USB disk: the SCSI encoding (READ and WRITE (10) and
   (16), sense data in both formats, INQUIRY and capacity data, from bytes
   made up in the test), then the USB disk as QEMU presents it
   (SuperSpeed, 1024-byte bulk packets, one unit, INQUIRY, its size),
   commands it refuses and their sense data (an unknown operation code, a
   read past the end), a data stage longer than the data (the residue),
   bulk transfers cut at 64 KiB boundaries and ended by a short packet on
   their second and on their first TRB, one of 1 MiB in 17 TRBs, a CBW
   with a bad signature and the reset recovery after it, and a reset
   recovery between commands; the same throughput and latency
   measurements on every disk; and the USB disk unplugged while a thread
   reads it (that read fails, later requests fail at once, its volume
   leaves the list, a write through a file left open on it fails) and
   plugged back in (its disk number again with a new object, the volume
   with its letter, the files intact, the old object still dead).
   Piece 15 added two for virtio-gpu, on a second display adapter the
   harness puts next to the VGA (`opos.expect_gpus=1`; the screen must
   stay on the VGA's framebuffer): its command paths (GET_DISPLAY_INFO; a
   resource made, backed, shown, transferred and flushed, every response
   OK and each batch's fence echoed, a fence asked for by hand echoed with
   its id; 300 one-pixel commands, more than a batch holds, answered in
   order in several batches) and its error responses (an unknown command
   and a request cut short answered with an error; resource id 0, an id in
   use, an unknown format, unknown resources for each command that names
   one, a transfer outside its resource and one without backing, a
   scan-out that does not exist, a scan-out larger than its resource, each
   with the error response it calls for; the driver's error naming the
   command and its place in the batch, an error in the middle of a batch
   with the commands around it still done, the queue working afterwards,
   the errors counted, the resources gone after their unref); and the
   objects the display is made of on that adapter (arguments the driver
   refuses, a scan-out of the screen's size flushed for a typical frame's
   damage and for the whole screen, one transfer and one flush for each
   rectangle at the edges, a cursor plane with an image shown, moved 40
   times and hidden, every cursor command taken, no error response, both
   resources gone with their objects), with OPOS-METRIC
   `virtio_gpu_flush` and `virtio_gpu_cursor`.
   Phase 6 piece 1 added six. The kernel's random numbers: two draws
   differ, 1.25 MiB of output has every byte value within 1/8 of its
   expected count, and the generator has reseeded itself after a MiB
   (OPOS-METRIC `kernel_random`); `utest.exe` checks `OpGenRandom` from
   user mode (two fills differ, 0 bytes need no buffer, a null, kernel,
   wrapping or read-only buffer gives STATUS_ACCESS_VIOLATION, a length is
   a ULONG). The other five run against the
   harness's frame-level network peer: QEMU's `-netdev stream` links a
   virtio-net (`opos.expect_nics=1`) to it, the tests ask for its scripts
   with `OPOS-NETPEER` lines and read its verdicts from the serial port.
   The interface (index 2, "Ethernet", the harness's MAC address, the link
   up, every transmit buffer free, no errors); frames of every length from
   14 to 1514 bytes received from the peer and sent to it, byte for byte
   (the 46 under 60 bytes arriving padded with zeros), lengths of 0, 13,
   1515 and 2048 bytes refused with nothing sent, every frame and byte
   counted; 20,000 frames of 1514 bytes each way, in order and none lost
   (the 256-entry rings wrap about eighty times), then 500 round trips of
   a 60-byte frame through the peer's echo (OPOS-METRIC `net_frames`,
   `net_frame_rtt`); the link taken down and up with QMP `set_link`
   (each change seen through the configuration interrupt, the sink told
   once, a frame refused while it is down and none reaching the peer,
   echoes both ways afterwards); and the driver's test hook making the
   device report a length beyond its buffer, far beyond it, beyond the
   longest frame, shorter than an Ethernet header, shorter than its own
   header, and a buffer that does not exist: each entry refused and
   counted, the good frame after it handed on, and 600 frames afterwards
   (more than the ring holds) all arriving, so no buffer was lost.
   Phase 6 piece 10e added two, and checks to two others, each failing
   first on the code before it. `w32own.exe` makes the window manager's
   raw calls: CB_DISOWN of another thread's window or of none, CB_RENDER
   without the clipboard open and ATOM_DELETE on the user atom table are
   refused (the owner, the delayed format and the name stay), a thread
   that ends while it renders a format ends its rendering, and
   SendNotifyMessage to a thread that does not answer stops at 100,000
   waiting with ERROR_NOT_ENOUGH_QUOTA (the receiver then gets all of
   them); the clipboard on its own takes no more than its limit of data
   or formats, a format set again is replaced, and only the thread that
   has it open renders. The PS/2 mouse decoder gets a packet that lost
   its first byte and a packet's worth of junk, and must report no
   button; the USB keyboard's handle kept from before an unplug must not
   reset a pipe of the slot's next device.
   Phase 6 piece 9 put an e1000e (Intel 82574L) beside the virtio-net,
   each on a link to a peer of its own (`opos.expect_nics=2`; the tests
   name the peer with `OPOS-NETPEER@<link>` and find a device's link by
   its MAC address, 52:54:00:12:34:56 and :57), and every network test
   above runs on both: the e1000e listed as "Ethernet 2", index 3, at
   1000 Mb/s, with its filter and all three offloads; its received frames
   under 60 bytes padded to 60, as QEMU's device pads them; its hooks a
   length beyond the buffer, far beyond it, beyond the longest frame,
   shorter than a header, of zero bytes, and a receive error (virtio-net:
   the lengths and a buffer that does not exist). Piece 9 added four.
   Checksum offload on both devices: UDP and TCP in IPv4 sent with their
   checksums left to the device (virtio-net: to the interface's software
   fallback) and frames with a wrong IPv4 and a wrong UDP checksum sent
   as they are; the peer checks each with its own code (`ok ok bad-ip
   bad-l4`) and sends them back, and the e1000e says which received
   checksums are right and which wrong (virtio-net: not checked). The
   receive filter: frames to another address, broadcast, a multicast
   group and the device's own address; virtio-net passes all four, the
   e1000e the last three. A full receive ring: the first frame holds the
   `net` thread for 500 ms while the peer sends 800 (more than three
   rings), all arriving in order with no error. The e1000e's throttling:
   8,000 frames not throttled, throttled adaptively and fixed at 100
   interrupts a second (at most two an interval, a rate well under the
   unthrottled burst's), every frame arriving (OPOS-METRIC
   `net_e1000e_itr`). Since Phase 6 piece 4 the checksum test also sends
   TCP segments shorter than the 60 bytes a frame is padded to (both
   checksums left to the device, and the TCP one alone), which QEMU's
   e1000e got wrong until the driver kept them in software; and
   `net_virtio_merged_buffers` makes virtio-net post 256-byte buffers,
   so that after a burst has cycled the ring every frame from 14 to
   1,514 bytes arrives whole, the 1,270 over 244 bytes gathered from two
   to six buffers (counted as such).
   Since piece 2 the tests of pieces 1 and 9 keep the protocol stack off
   each device they drive.

   **The network step** (Phase 6 piece 2; `cargo xtask nettest` runs it
   alone) boots the same image twice on a machine of its own with two
   network devices: one on the harness's frame-level peer (192.0.2.0/24, the
   peer at 192.0.2.1 as router and DHCP server, scripted through
   `OPOS-NETPEER` lines) and one on QEMU's slirp (10.0.2.0/24), with the
   harness's UDP echo and TCP services on the host's 127.0.0.1 (and since
   piece 8 a TCP service on its ::1). Its 36 tests: the
   loopback interface and both Ethernet interfaces with their LUIDs,
   GUIDs and registry keys; ping of 127.0.0.1, UDP between two sockets,
   a 60,000-byte datagram and port unreachable on loopback; a lease from
   the peer (address, routes and the registry's `Dhcp*` values); ARP both
   ways, a reply nobody asked for not cached; ping both ways, small and
   fragmented; UDP round trips and datagrams up to 65,507 bytes through
   the peer's echo; the peer's fragments forward, reverse, shuffled and
   duplicated reassembled, overlapping ones dropped; port and protocol
   unreachable sent, rate-limited and received by the socket; an offered
   address another host answers for declined; a ten-second lease renewed
   at T1, rebound at T2, lost at expiry and lost to a NAK (the registry
   left with `DhcpIPAddress` 0.0.0.0); the link down and up with
   INIT-REBOOT asking for the last address; and through slirp a lease of
   10.0.2.15, UDP to the host's echo service through 10.0.2.2 and ping of
   the gateway; and since piece 3 TCP: 16 MiB each way at once on
   loopback, 500 connections opened and closed on loopback, a refused
   connection, TIME-WAIT and an abort; against the peer's own TCP three
   segments lost and sent again, segments reordered and duplicated, a
   window closed for 3 s and probed, RSTs outside the window (ignored),
   inside it (a challenge ACK) and exact (reset), a refused SYN and a SYN
   to a closed port answered, two SYNs ignored and the third sent 1 s and
   2 s later; and through slirp the host's TCP service: echo, a 64 MiB
   source and a 64 MiB sink; and since piece 4 16 MiB to the peer's sink
   (a throughput figure), 2,000,000 bytes to a peer that agrees SACK and
   a window shift of 4 and loses seven segments (each sent again exactly
   once, SACK blocks in its ACKs), and 1,000,000 bytes behind a path MTU
   of 1280 that the peer announces with ICMP (every datagram with DF, the
   MSS falling to 1240, the largest datagram after it 1,280 bytes); and
   since piece 7 `w32dns.exe` against the peer's DNS server on 192.0.2.1
   and 192.0.2.2 (A, AAAA, a CNAME chain, NXDOMAIN, SERVFAIL and the next
   server, a lost reply retried at 1 s, a truncated answer over TCP, four
   forged answers ignored, the cache's TTL counting down, getaddrinfo and
   gethostbyname with the lease's server and suffix while slirp's server
   is listed too); and
   since piece 8 IPv6: a link-local address on both devices (not formed
   from the MAC address), ::1 on loopback (ping, UDP, TCP, a dual-stack
   listener taking 127.0.0.1); the peer's router advertisement giving an
   address on 2001:db8:1::/64 after three probes from ::, its DNS server
   and the router; echoes and UDP to the peer (found by neighbour
   discovery), small and fragmented, and the peer's echoes to the guest;
   the peer's fragments forward and reverse reassembled, overlapping ones
   dropped; a neighbour that never answers (three solicitations, then
   address unreachable to the echo socket); the router's redirect obeyed;
   packet too big lowering the path MTU (the next echo in fragments of at
   most 1,280 bytes); an address the peer defends given up and another
   formed; and through slirp an address from its advertisement and TCP to
   the host's ::1 service through fec0::2 (echo and 16 MiB). The
   first run has virtio-net on the peer and the e1000e on slirp, the
   second the other way round.
3. **A normal boot** that measures the time to `OPOS-READY`.
4. **A scripted shell session.** The harness types on the serial port and on
   the emulated PS/2 keyboard, runs `run hello`, `net` (the virtio-net on a
   link to a peer that only listens: listed with its MAC address, MTU and
   the link up; since piece 2 also the stack: loopback's 127.0.0.1/8, the
   interface's LUID, GUID and DHCP state, the routes, the counters),
   `ping 127.0.0.1 -n 2` (Windows's output, both replies), `cpus` and
   `stat`, measures
   idle CPU time and QEMU's host CPU use, and checks that `reboot` resets the
   machine. It runs the Windows program `w32conin.exe` and types at it: a
   40,000-character console write, line and raw console reads, ReadFile,
   Ctrl+C to a handler thread and Ctrl+C with no handler.
5. **The desktop's screenshot test** (`cargo xtask guitest` runs it
   alone). QEMU runs with a QMP socket; the shell starts `opcomp test`,
   which owns the display and shows four scenes. For each the harness
   takes a screenshot with QMP's `screendump` and compares it exactly
   with the reference image in `desktop/tests/golden/` (`layers`: layers
   with rounded corners, translucency, an image with alpha, a hidden
   layer and one partly off the screen; `damage`: the same after ten
   changes of every kind, each drawn by damage only; `animation`: the last
   of 120 frames paced by the frame clock). The `damage` screen must equal
   the same state drawn whole (`damage-full`) pixel for pixel; one
   screenshot is also taken as QEMU's own PNG, which must read back as the
   same pixels; after the compositor exits the console must have the
   screen again. It reports frame times (OPOS-METRIC `gui_animation`,
   `gui_full_frame`). Mutations were checked to fail it: presenting one
   rectangle too few per batch gave 15,136 stale pixels (both checks
   failed). Since piece 2 the compositor then shows five cursor scenes,
   driven by input it asks for and the harness injects over QMP
   (`cursor-start` at the centre, `cursor-moved` after three moves,
   `cursor-corner` and `cursor-edge` with the hot spot held on the screen
   after moves past the top-left and the bottom-right, `cursor-press`
   with a button lit while the left button is down). Since piece 9 the
   moves to `cursor-moved` and to `cursor-edge` go through the USB mouse
   on the xHCI controller, the others through the PS/2 mouse. Besides the
   reference images, the harness keeps its own model of where the hot
   spot must be, checks the position the compositor reports against it,
   and finds the cursor in each screenshot: everything on the flat
   background except the button must be the cursor's footprint at the
   modelled position, cut by the screen's edges. The compositor also
   checks wheel turns and a key it asks for, and reports input-to-present
   latency over 30 injected moves (OPOS-METRIC `gui_input_latency`). A
   mutation that drew the cursor where the unclamped moves put it while
   reporting the clamped position was caught by the footprint check and
   the reference images (in `cursor-corner` and `cursor-edge`).
   Since piece 4 the last two scenes are a Windows program's windows:
   `desktop/tests/programs/winpaint.c` is built with the first C
   toolchain found and put on an OpFS disk, and the compositor starts
   it. `windows` shows its three windows (an overlapped window with
   shapes, lines, a stretched DIB and a progress bar, a popup with a
   child filled with a pattern brush, a captioned window with a hatched
   brush) once the program has drawn them; then the program moves a
   window over another and fills the progress bar for 120 frames while
   the compositor measures composing (OPOS-METRIC `gui_windows`), and
   `windows-moved` shows the end, which the compositor also checks
   against the same screen drawn whole.
   Since piece 5 the compositor draws the cursor where the kernel's raw
   input thread puts it instead of reading the queue, and four more
   scenes come from a second program, `desktop/tests/programs/wininput.c`,
   driven over QMP through the PS/2 mouse and keyboard: `input-start`
   shows its window, `input-moved` after the harness drags it by the
   caption 80x60 pixels in ten moves, `input-sized` after it drags the
   bottom-right corner 60x40 pixels further, `input-typed` after a click
   on the program's pad (which changes its colour) and "Hello1" typed with
   Shift (one coloured square per character); then Alt+F4 must end the
   program with exit code 0. The compositor checks the window's rectangle
   after each move; the harness checks the program's log line by line
   (WM_SYSCOMMAND SC_MOVE and SC_SIZE, WM_ENTERSIZEMOVE, WM_EXITSIZEMOVE
   with the rectangles, the click's client point, each WM_KEYDOWN and
   WM_CHAR, the WM_SYSKEYDOWNs of Alt+F4, SC_CLOSE, WM_CLOSE). The
   compositor reports how long a drag's move takes from the mouse's
   interrupt to the present that shows the window there
   (OPOS-METRIC `gui_drag_latency`).
   Since piece 6 the last scene, `text`, is a third program's window,
   `desktop/tests/programs/wintext.c`: OpOS's fonts drawn with gdi32 and
   user32 at five sizes, bold (the bold face and the regular one
   emboldened), italic, underlined and struck out, Op Mono, Latin-1 and
   Windows-1252 characters, Tahoma and Courier New (mapped to Op Sans and
   Op Mono), non-antialiased, opaque backgrounds, and DrawText wrapping
   and centring a paragraph, ending a line with an ellipsis and
   underlining prefixes. Before it opens its window the program times
   rasterization and TextOut into a memory DC (OPOS-METRIC `text_glyphs`,
   `text_textout`).
   Since piece 7 the compositor draws the frames of all these windows
   (caption, icon, title, caption buttons, rounded corners, shadows), and
   four more scenes come from a fourth program,
   `desktop/tests/programs/wintheme.c`, two overlapping windows over a
   busy wallpaper (diagonal colour bands and rings): `theme` (the active
   window over the inactive one, captions over their blurred backdrop),
   `theme-hover` (the cursor on the close button, lit red),
   `theme-pressed` (the left button held on the maximize button) and
   `theme-maximized` (the window maximized by the release). The
   compositor then clicks the restore and minimize buttons, sets an event
   on which the program restores its window, and clicks close, timing
   each animation frame by frame (OPOS-METRIC `gui_anim`: frames, missed
   ticks, compose time per frame); the harness checks the program's log
   (each WM_SYSCOMMAND and WM_SIZE in order) and its exit code. Last, a
   560x360 glass panel moves over the wallpaper for 120 frames
   (OPOS-METRIC `gui_blur`).
   Since piece 11 two more scenes come from a sixth program,
   `desktop/tests/programs/winctl.c`, a dialog-like window of user32's
   standard controls in their main states: `controls` (push buttons
   default, normal, pushed and disabled; check boxes, a three-state one
   and radio buttons; group boxes; static text, frames and an etched
   line; edit controls with text, a focused selection and its steady
   caret, a password, read-only, disabled and several lines with a
   scroll bar; list boxes with a selection, an extended selection,
   owner-drawn items and disabled; simple, drop-down, drop-down list and
   disabled combo boxes; scroll bars) and `controls-dropped` (a
   drop-down list combo box focused with its list dropped over the
   others).
   Since piece 11's second part six more come from an eighth program,
   `desktop/tests/programs/windlg.c`, whose window gets its menu bar from
   its class: `menus` (Alt+F, down to Recent, right: the File menu open
   with the Recent submenu open from it, a grayed item, a check mark,
   accelerators), `menus-system` (Alt+Space), `dialog` (a DIALOGEX
   template with the focus in its first edit control), `msgbox-info`
   (OK), `msgbox-question` (Yes, No, Cancel, the warning icon) and
   `msgbox-error` (Retry, Cancel); a thread timer, which runs inside the
   menu, dialog and message box loops, says when each is drawn and
   closes it when the compositor says so.
   Since piece 8 fourteen more scenes show the desktop shell,
   `opshell.exe`, with a fifth program, `desktop/tests/programs/winsnap.c`,
   which the harness registers as the shell's program "SnapTest" and
   pins to the dock (`reg set` in the kernel shell): `shell` (the
   wallpaper and the dock); the Win key opens the launcher and Esc closes
   it (both timed), then `shell-launcher` after the Win key and "snap"
   typed, `shell-launched` after Enter started the program; its caption
   dragged to the left edge (`shell-snap-preview` with the button still
   held, the preview drawn where it will go, then `shell-snap-left`) and
   to the top-right corner (`shell-snap-corner`); Win+arrows through
   every zone (`shell-key-down`, `shell-key-left`, `shell-key-right`, and
   `shell-key-up` maximized into the work area above the dock); a toast
   raised with `opshell notify` (`shell-toast`, `shell-toast-gone`); the
   window minimized into its dock icon (`shell-minimized`) and restored
   by a click on it (`shell-restored`). The compositor checks every
   window and preview rectangle against the snap geometry and waits
   before each screenshot until the program has painted its new size
   (the program puts it in its caption); Alt+F4 and `opshell exit` must
   end both with exit code 0. The harness checks the program's log (two
   SC_MOVE drags, nine Win+arrow SC_SNAPs, SC_MINIMIZE, SC_RESTORE,
   SC_CLOSE, in order). The dock's rise, the launcher's opening and
   closing, the toast's coming and going and the minimize and restore
   through the dock are timed frame by frame (OPOS-METRIC `gui_anim`
   kinds `dock`, `launcher-open`, `launcher-close`, `toast-in`,
   `toast-out`, `minimize-dock`, `restore-dock`).
   Since piece 12 four more scenes show the Terminal (six since Phase 6
   piece 10c). The launcher opens
   it by its typed name (`terminal-start`: opsh's greeting and prompt);
   the harness then types commands into opsh over QMP, at most 16 key
   events at a time (QEMU's PS/2 keyboard keeps no more waiting): a
   directory made on the test disk, a file written by `echo ... >`,
   piped through a seventh program (`desktop/tests/programs/termtest.c`)
   into another file, `type` and `dir` (`terminal-files`; the compositor
   reads the file back and checks its text); since Phase 6 piece 10c
   text dragged over with the mouse (`terminal-select`, the caption
   "Select - sel") and copied with Enter, `notepad` typed in the Terminal,
   Ctrl+V and Ctrl+S in Notepad, the file saved through the Save As
   dialog and read back by the compositor; the text pasted into the
   Terminal with Ctrl+V and run, a line marked with the keyboard
   (`terminal-mark`, Ctrl+Shift+M, the arrows, Shift+End), copied with
   Ctrl+C and pasted with the right button, a word double-clicked,
   copied with Ctrl+Shift+C and pasted; `cls` and termtest drawing
   the 16 colours as backgrounds and foregrounds, VT renditions, a box of
   box-drawing characters placed by cursor moves, CUP, CUD, CUB and CUF,
   and lines moved by ScrollConsoleScreenBuffer (`terminal-colors`);
   300 lines printed and scrolled (`terminal-scrolled`, timed: OPOS-METRIC
   `terminal_scroll`); `exit` must close the window and `opshell exit`
   end the shell with exit code 0. The Terminal reports its redraw times
   when it ends (OPOS-METRIC `terminal_redraw`).
   Since piece 14 six more scenes show Task Manager and Settings. The
   scene starts a ninth program (`desktop/tests/programs/tmtest.c`,
   which only waits); the launcher starts Task Manager, "tm" typed into
   its list selects tmtest.exe (`taskmgr`), Delete asks first in a
   message box (`taskmgr-confirm`; tmtest must still run), Y answers Yes:
   tmtest must exit with code 1 and its row go (`taskmgr-ended`). Settings: a click on
   the second wallpaper must make the shell draw it (`settings-wallpaper`),
   one on the Rose accent must reach the kernel and turn Settings' own
   controls and the dock's bar rose (`settings-accent`), one on the
   animations box turns them off; the shell is ended, the kernel's
   settings cleared, and a new shell must take all three from the
   registry (`settings-restarted`: the new wallpaper, and the launcher's
   selection in rose); Restore defaults puts everything back. What changes
   from run to run (the graphs, the list's numbers, the version and up
   time) is painted one grey in the screenshot and the reference (the
   shot line's `mask=`; under the message box only around it). The
   harness checks the programs' log lines (asked, answered Yes and the
   process ended, the four combinations of choices in order).
   Since piece 13 (part 2) fifteen more show the File Manager, the Image
   Viewer and the Calculator (after Notepad's), with five pictures the
   harness puts in
   `\ctests\pictures` (`desktop/tests/pictures`, made by
   `tools/gen_app_images.py` and encoded by Windows's own encoders: a
   960x640 JPEG, a 240x160 BMP, a transparent PNG, a PNG cut in half and
   a text file). The launcher starts the File Manager at the drives
   (`files-drives`); the disk's letter, "ctests" and "p" typed, each with
   Enter, browse to the pictures (`files-pictures`); Ctrl+Shift+N makes a
   folder with its name open for typing (`files-new-folder`, the caret
   held steady), "Trips" names it and F2 renames it "Holiday"
   (`files-renamed`); badge.png is copied and notes.txt cut into it
   (`files-pasted`), and Enter on notes.txt opens it in Notepad
   (`files-notepad`); a folder "Old" is made and deleted, asked first
   (`files-delete`). A double click on
   canyon.jpg opens the Image Viewer, the picture shrunk to fit
   (`viewer-fit`); 1 shows it at 100 % (`viewer-actual`), the Right arrow
   the next picture, smaller than the window (`viewer-next`), then the
   broken one, refused in a message box (`viewer-error`), then round to
   the transparent one over its checkerboard (`viewer-alpha`); Ctrl+O
   shows the Open dialog in the pictures' folder (`viewer-open`), where
   "mosaic.bmp" and Enter open it. The
   Calculator gets "0.1+0.2*3=" typed (0.9: `calc-result`) and 2, √, x²
   and = (sqr(sqrt(2)) = 2: `calc-functions`), then copies and pastes
   it. The File Manager's dates are masked (and a window over them but
   its client area's inside: glass blurs them). The harness checks the
   three programs' log lines in order, and after OpOS has shut down reads
   the test disk: Holiday with a copy of badge.png and notes.txt moved
   into it, Old gone, the other pictures unchanged.
   Since Phase 6 piece 10b eleven more show the light theme, each
   switched while the programs run (`opshell mode light`, which writes
   `AppsUseLightTheme` and `SystemUsesLightTheme`, gives the kernel the
   modes and broadcasts WM_SETTINGCHANGE "ImmersiveColorSet", as
   Settings does), then dark again: `theme-light` and
   `theme-light-hover` (the theme program's frames and lit close
   button), `controls-light`, `menus-light` and `dialog-light` (the menus
   and the dialog switched while open), `shell-light` (the dock and the
   snapped program's frame), `shell-light-launcher`, `shell-light-toast`,
   `shell-light-restarted` (the kernel's settings cleared, a new shell
   must find the light mode in the registry), `viewer-light` (the Image
   Viewer's surfaces) and `settings-light` (Light clicked in Settings: its
   frame and the dock turn light at once; Restore defaults then puts the
   dark mode back). Since piece 11 the desktop's machine has a
   virtio-net adapter on slirp (its addresses fixed, the IPv6 ones by
   `opos.ipv6secret` on the kernel's command line) and five more scenes
   show the network: `terminal-ping` (`ping -n 2 127.0.0.1`, `ping -n 1
   ::1`, the times masked), `terminal-ipconfig` (`ipconfig /all`, the
   lease's times masked), `terminal-netstat` (`netstat -rn`),
   `settings-network` (Settings' Network page) and
   `settings-network-static` (Manual, 10.0.2.77 and a gateway typed,
   Apply; then Automatic and Apply again). Every dark scene before and after them must still
   equal its reference image, so each switch back is checked too; no
   window is opened for them (each overlapped window opened moves the
   next one's default place).
   Since piece 15 the whole step runs twice: on QEMU's standard VGA (the
   firmware's framebuffer) and on `virtio-gpu-pci` alone, where OpOS's
   virtio-gpu driver is the screen and the console, and every scene, the
   shell's included, must match the same reference image on both. On virtio-gpu the pointer is
   on the hardware cursor plane, which QEMU's screendump leaves out: the
   shot lines say where the kernel last put the plane and the hash of its
   image, and the harness checks that the image is the compositor's arrow
   and draws it there with the compositor's blending before comparing
   (the cursor scenes must have the plane on virtio-gpu and none on the
   VGA). The kernel prints each ownership's present times when it ends
   (OPOS-METRIC `display_present`, per back end).
   Since piece 15 (part 2) six more show three ordinary Win32 GUI
   programs (`desktop/tests/apps`), built by the harness with three
   toolchains (Orbits with MSVC `/MT`, Swatches with MinGW UCRT, Order
   with MSVC `/MD`) and started as a person starts them. The launcher
   starts Orbits, a GDI animation; Space pauses it and Home takes it back
   to frame 0 (`orbits`); then it runs for four seconds while the
   compositor counts the frames that showed a new picture from it.
   The launcher starts Swatches; Insert twice, Left and Ctrl+3 from its
   accelerators (`swatches`), F1 its About box (`swatches-about`); its
   caption is dragged and its corner sized by 60 mouse moves each, 16 ms
   apart (the harness paces them: `OPOS-INJECT-PACED`), it is minimized
   by its caption button and restored from its dock icon, and Alt+F4 asks
   whether to save (`swatches-save`). opsh starts Order, a dialog: Enter
   with no name is refused in a message box (`order-invalid`), then the
   order is entered by its mnemonics (`order`) and placed. opsh opens a
   2000-line file in Notepad and 40 wheel notches, 16 ms apart, must
   scroll it. The harness checks the programs' log lines (the commands,
   the question and its answer, the order and its total, the sizes the
   window went through). Each step is a frame-time test: OPOS-METRIC
   `frame_time` with the frames composed, the ticks missed, frames a
   second and compose times, and for the drag, the size, the animation
   and the scroll how many frames showed something new; the theme's and
   the shell's animations report the same line. Orbits measures itself
   too (`gdi_program`). The figures are under Measurements.
6. **Install, boot from disk, power cut.** The harness:
   - installs OpOS on a blank NVMe disk with the shell's `install` command;
   - boots that disk alone, with no ISO, and runs a program from `C:`;
   - cuts the power while the shell's `stress` command is writing and
     syncing files;
   - checks the disk on the host (journal replay, fsck, every file that
     was reported synced);
   - boots OpOS from the disk again and runs `verify`;
   - checks that a registry value flushed before the power cut survived it,
     and that one never flushed survived a `reboot`.
7. **Windows C and C++ programs compared with Windows.** 285 programs in
   `win/tests/c` (150 C, 13 C++; Phase 6 piece 13 added `netecho.c`, `netchat.c` and `nethttp.c`, which run the ordinary programs of `net/tests/apps`, and `sockedge.c`, `temppath.c`, `iphlpecho.c`, `gdiedge.c` and `ctlnodata.c` for the review's findings; piece 11 added the five `iphlp*.c`; piece 8 added `sock6.c`; pieces 5 and 7 the socket and name-resolution programs (`sock*.c`, `dns*.c`), not counted here before; piece 1 added `bcryptrng.c`, piece 10d `cdlgfont.c`, `cdlgcolor.c`, `cdlgprint.c` and `lstrcpyn.c`, piece
   10a `ctlsuper.c`, `msgsetting.c` and `gdisurface.c`, piece 10e `copyfile.c`, `filetime.c`, `msgwake.c` and `duphandle.c`), each built up to five ways (MSVC `/MT` and
   `/MD`, MSVC `/MD` with the older layout of the C++ exception tables
   (`/d2FH4-`, C++ programs only), MinGW-w64 with MSVCRT and with UCRT;
   seh.c, unwind.c, faults.c and badframes.c only with MSVC, as MinGW's C
   compiler has no `__try`; the C++ programs with MSVC `/MT` and MinGW `g++ -static`, which
   carry their own C++ runtime, and with MSVC `/MD`, which uses OpOS's
   vcruntime140.dll and vcruntime140_1.dll and Microsoft's msvcp140.dll
   (the host's copy, put on the OpOS test disk next to the programs and
   nowhere else, not in the OS image); cxxseh.cpp, cxxrtti.cpp and
   cxxtermguard.cpp only with MSVC, cxxmsvcp.cpp and cxxtypename.cpp only
   with `/MD`; locale.c with `/MD` and MinGW, as a
   static runtime has its own locale code; a program may carry an `.rc`
   file, compiled with rc.exe or windres), run on the Windows host and in
   OpOS; stdout, stderr and exit code must match byte for byte (670
   builds). They run on four machines at once, and
   on Windows only when what Windows prints is not known from an earlier
   run. The step stops at once when OpOS panics. `OPOS_CTEST_ONLY=name,name cargo xtask ctest` runs just
   the programs named. They
   cover: argv splitting and the command line, printf, the scanf family
   (strings, files and standard input), strtod and number formatting,
   math (with the C99 functions and float forms), locales (names,
   localeconv, character tables, collation, the decimal point, `_l`
   functions), resources (`FindResource`, enumeration, string tables,
   version information, also from other modules and data files), strings,
   memory and heaps, files, directories and
   FindFirstFile, file attributes and file pointers, standard input from a
   file and from a pipe, stdio edge cases of both runtimes, pipes and child
   processes, named pipes in one process and between a parent and a child
   (states, messages, quotas, transactions, `CallNamedPipe`), shared
   memory (views, names, handle access, protections, SEC_RESERVE,
   copy-on-write, a child process sharing memory by name and by an
   inherited handle) and files mapped into memory (coherence with
   `ReadFile` and `WriteFile`, flushing, sizes, copy-on-write, the file
   handle's access, deleting and share access while mapped), overlapped
   reads and writes on files and pipes with waits on file handles,
   completion ports served by several threads, completion routines,
   cancelling I/O, standard handles and handle values, synchronisation objects
   and threads, APCs and suspend counts, the thread pool (also through
   MSVC's `std::async`), calendar time, TLS and fiber-local slots, the registry, the DLL loader
   (search paths, forwarders, TLS, failed loads, data files), system
   information, walking the program's own stack, and software exceptions
   with vectored handlers, `__try`/`__except` filters and the top-level
   filter, unwinding (`__except` blocks, `__finally` blocks, `RtlUnwindEx`),
   `longjmp`, and exceptions the processor raises (access violations,
   divide by zero, illegal instructions, breakpoints) taken by `__except`
   blocks, filters that fix the context, `__finally` blocks and vectored
   handlers; and C++ exceptions in programs with their own C++ runtime and
   in `/MD` programs (catch by value, reference, base class and `...`,
   rethrow, throws in catch blocks, destructor order, `exception_ptr`,
   threads, `std::terminate`, `__try` around C++ exceptions); and windows
   and messages (piece 3 of Phase 5): window classes and their longs,
   the messages of `CreateWindowEx` and `DestroyWindow` in order, styles
   and sizes Windows adjusts, the window tree, owners, enumeration and
   `FindWindow`, window longs and subclassing, text and its ANSI/Unicode
   conversion, properties, `MoveWindow`/`SetWindowPos` and their
   messages, frames, the message queue (filters, WM_QUIT, queue status,
   timers, waits), messages sent between threads (when they are handled,
   `ReplyMessage`, timeouts, notify and callback sends) and between
   processes (data copied both ways); and painting and GDI (piece 4):
   showing, hiding, moving, sizing and activating windows (activation
   and focus messages, and the WM_NCPAINT and WM_ERASEBKGND sent from
   within `SetWindowPos`), update regions, WM_PAINT and `BeginPaint`,
   `RedrawWindow`, window DCs and their clipping, the pixels windows
   show (read back with `GetPixel` and `BitBlt`), GDI objects and DC
   attributes, regions as Windows stores them, lines, rectangles,
   polygons and blits read back pixel by pixel, and bitmaps and DIB
   sections of every depth; and input (piece 5): hit testing of every
   frame style and of child windows, `WindowFromPoint` and the
   `ChildWindowFromPoint` family, what DefWindowProc answers to
   WM_SETCURSOR and WM_MOUSEACTIVATE and does with keys (Alt+F4, F10,
   WM_SYSCHAR), capture and the double-click time (`inhit`); the US
   layout's virtual keys, scan codes, characters and key names
   (`inkeys`); input the program sends itself with `SendInput` into
   topmost windows: moves, clicks, a child window, the wheel both ways,
   double and triple clicks, activation by a click, capture, hover and
   leave, keys with Shift, VK_PACKET, scan codes, extended keys, repeat
   and the key state (`insend`), and moving and sizing a window by its
   caption, border and corner (`indrag`); and text (piece 6), with
   OpOS's own font files loaded privately on both systems
   (`AddFontResourceEx` with FR_PRIVATE), so that both draw with the same
   fonts and the tests print what does not depend on the glyphs' shapes:
   the metrics, widths and ABC widths of the three faces at 28 heights,
   20 weights, italics and widths, the ANSI forms, `GetTextFace`,
   `GetFontData` and the extent functions (`textmetrics`); where
   `TextOut` and `ExtTextOut` put text for every alignment and the
   current position, opaque and clipped rectangles, caller advances,
   character extra and justification, glyph indices, clip regions and
   origins, and the rows underline and strikeout fill (`textout`); and
   DrawText's lines, breaks, tabs, alignments, prefixes, ellipses,
   DT_MODIFYSTRING, DT_CALCRECT, clipping, margins and return values, as
   each line's rectangle of ink (`drawtext`); and the theme (piece 7):
   `GetSystemMetrics` for the frame, caption, caption buttons, menu-bar
   buttons, minimized windows and the rest, `SystemParametersInfo`'s
   non-client metrics in both character sets and every structure size,
   minimized metrics, border and icon-title font, and the window and
   client rectangles and `AdjustWindowRectEx` of eleven frame styles
   (`ncmetrics`); minimizing, maximizing and restoring by `ShowWindow`,
   WM_SYSCOMMAND and `SetWindowPlacement` from every state, hidden and
   popup windows, and moving a maximized window, with every message,
   WM_SIZE's kind, the minimized and maximized places and
   `GetWindowPlacement`, sizes printed against the screen or the work
   area so that the host's taskbar does not matter (`wndminmax`); and the
   desktop shell's part of the window manager (piece 8): the topmost band
   of the z-order (windows created topmost or not, `SetWindowPos` with
   HWND_TOP, HWND_TOPMOST, HWND_NOTOPMOST, HWND_BOTTOM and after another
   window, WS_EX_TOPMOST as reported) and `RegisterHotKey` and
   `UnregisterHotKey` with their errors (`wndtopmost`); and consoles
   (piece 12), on screen buffers of their own (200x12 with a 40x8
   window, so the runner's console does not matter) or on consoles of
   their own (the program starts itself again with CREATE_NO_WINDOW):
   writing with every output mode, wrapping and the cursor, fills, cells
   and attributes read back (`conout`); scrolling rectangles with
   clipping and fills, ReadConsoleOutput and WriteConsoleOutput, buffer
   and window sizes, growing and shrinking the buffer (`conscroll`); VT
   sequences, SGR colours as legacy attributes and control characters as
   pictures (`convt`); several screen buffers and the active one, the Ex
   information, input and output modes, titles (`conbufs`); control
   handlers, ignoring Ctrl+C and its inheritance, Ctrl+Break to a process
   group and the default handler's exit code (`conctrl`); AllocConsole
   and AttachConsole while attached, FreeConsole with and without a
   console, AttachConsole by process id and to the parent from a
   DETACHED_PROCESS child, GetConsoleProcessList, and input records
   written with WriteConsoleInput (W and A) and read back (`conattach`).
   Since piece 14: the processes and threads Windows's way (ids, the
   system's process list with its idle and System processes and the
   test's own threads, OpenProcess's rights and errors, TerminateProcess
   on a child, memory counters, image names, EnumProcesses,
   GetPerformanceInfo with its short-buffer error; `procinfo`) and
   processor times (a busy thread's user time against its kernel time,
   a sleeping one's, GetSystemTimes, the processors' times and the
   idle share; `cputimes`), printed as relations where the numbers
   differ by nature; the DCs of a child whose class has CS_PARENTDC, as
   every standard control's has (`wndparentdc`). Since piece 12 part 2:
   the image's information, SECTION_IMAGE_INFORMATION, for the program
   itself and another process, at every length and alignment
   (`procimage`); the common file dialogs in their old style, the one
   Windows lets a test drive without writing the registry: what is typed
   (names, patterns, folders, default extensions), the OFN_* checks and
   their questions, offsets, titles, filters, buffers too small, the
   current directory after OK, GetFileTitle and CommDlgExtendedError
   (`cdlgfile`); Find and Replace control for control, with their
   messages to the owner (`cdlgfind`). Windows checks some of these
   differently for old programs: MinGW writes subsystem version 5.2, and
   Windows gives such programs the frames of before Vista, as OpOS does.
   Since piece 15 part 2: three ordinary GUI programs (Orbits, Swatches,
   Order, the GUI test's) each started by a driver built with the same
   toolchain and worked from outside with messages, the driver printing
   their log lines, window and control texts, menu states, the file
   Swatches saves and Orbits' frames saved as BMP files, as hashes of
   bands of rows, every pixel (`apporbits`, whose ellipses were left
   out until Phase 6 piece 10a, `appswatches`, `apporder`; a program's files left on OpOS's disk are
   copied out with the outputs when one differs); `wsprintfA`/`W` with
   every flag, width, precision and type, the `#` prefix and unknown
   types (`wsprint`); the command line WinMain gets, narrow and wide,
   for twelve command lines (`wmcmdline`); the edit control's mouse
   wheel (`ctledit`).
   The window tests run on the host's own desktop. Only the input tests
   print keyboard and mouse messages (someone typing on the host reached
   a test window once). The input tests compare only what the host lets
   them: `inkeys` only when the host's keyboard layout is US (00000409),
   `insend` and `indrag` only when nobody has used the host's mouse or
   keyboard for 3 s (they move the real cursor), `indrag` only when the
   host shows window contents while dragging; otherwise they say why and
   are listed as not compared. `inhit`, `inkeys` and `insend` match
   Windows in all four builds (run while the build PC was idle); `indrag`
   cannot be compared on the build PC, which drags outlines. Windows lets
   a program take the
   foreground only while the person at the desktop has not used another
   window lately, and takes it away when they switch windows; either
   changes every activation message after it. `wndshow` checks at each
   step that it still holds the foreground, and when it does not, says
   so on its standard error; the harness then lists that build as not
   compared, with the reason, instead of comparing it. `wndtopmost` does
   the same when the foreground window changes during its z-order steps
   (once, with someone using the host, Windows left a window where it was
   for HWND_TOP). Leaving the host alone during this step avoids it.

Separately, `cargo test --release -p opos-rtl` runs the host tests of the
Windows layer's algorithms, many of them differential against the host's
real `msvcrt.dll`, `ucrtbase.dll`, `kernel32.dll`, `ntdll.dll` and
`version.dll`: printf, scanf (about 300 cases under every option set),
strtod/strtof, the math library, qsort/bsearch, argv splitting, code pages,
Windows's sort keys (`LCMapStringEx`/`CompareStringEx`), `setlocale` names,
`localeconv` and character tables, resource directories and version
information, the NTSTATUS-to-Win32 table, path rules, the heap allocator
and the x64 unwinder (200,000 real code addresses).

Last run (2026-12-23, Phase 7 whole: piece 21 and the review; 28 minutes,
the PC in use): **1,259/1,259 host tests, 193/193 kernel tests, the network
step twice with 37/37 each, the shell session (guest CPUs 100% idle), the
desktop screenshot test on both back ends, the install and power-cut test,
9 scenarios with USB controllers and 37 with sound passed (`players/intel`
and `long/four` at the second attempt). Of the 1,130 builds of Windows C and
C++ programs one differed, `sockasync`: the test sent into a connection that
was just being reset, and Windows gave both answers. It waits for the reset
now, and the programs' step, run again whole on the same image, passed:
1,054 of the 1,094 builds compared with Windows matched and none differed; 9
more programs (36 builds) ran in OpOS only. The other 40 were not compared,
as someone was using the PC's mouse or keyboard: `clipcur`, `diabs`,
`dilevel`, `disend`, `indrag`, `insend`, `menutrack`, `rawinput`,
`wndminmax`, `wndshow` and `wndtopmost`, tried once more after it. The
review's new cases in the first three have not been compared yet. 0 compiler
warnings.**

The run before (2026-12-23, Phase 7's third batch, the controllers: pieces 9 to
12): **1,212/1,212 host tests, 180/180 kernel tests, the network step twice
with 37/37 each, the shell session, the desktop screenshot test on both back
ends, the install and power-cut test, 6 scenarios with USB controllers and
29 with sound passed; 1,022 of the 1,030 Windows C and C++ program builds
compared with Windows matched and none differed (Windows's outcomes kept
from earlier runs of the same builds); 8 more programs (32 builds) ran in
OpOS only. The other 8 builds were not compared, for the reasons given two
runs below. 0 compiler warnings.**

Before that (2026-12-23, Phase 7's second batch, the sound: pieces 4, 5, 6, 14,
15, 16, 18, 19 and 20): **1,066/1,066 host tests, 168/168 kernel tests, the
network step twice with 37/37 each, the shell session, the desktop
screenshot test on both back ends, the install and power-cut test (with the
volume kept across a restart), the pads step (no scenarios before
pieces 9 to 12) and 29 sound scenarios passed; 982 of the 990 Windows C and
C++ program builds compared with Windows matched and none differed; 5 more
programs (20 builds) ran in OpOS only, as on Windows they would be heard,
would change the volume or need a controller. The other 8 were not compared,
for the reasons of the run below. 0 compiler warnings.**

Before that (2026-12-23, Phase 7's first batch: pieces 1, 2, 3, 7, 8, 13 and
17 with Phase 6's leftovers): **853/853 host tests, 145/145 kernel tests,
the network step twice with 37/37 each, the shell session (guest CPUs 100%
idle), the desktop screenshot test on both back ends, the sound step (one
scenario: the recorder on silence) and the install and power-cut test
passed; 778 of the 786 Windows C and C++ program builds matched Windows and
none differed. The other 8 were not compared: `clipcur` as the host's mouse
was in use, `indrag` as the host shows outlines while windows are dragged.
0 compiler warnings.**

Before that (2026-12-23, Phase 6's leftovers; the host in use, many other
builds beside it): **16 min 12 s; 620/620 host tests (14 new: 4 of
`opos-net`, 8 of `opos-pkg`, 2 of the harness), 132/132 kernel tests (6
new, the network drivers'), the network step twice with 37/37 each (1
new), the shell session (guest CPUs 100% idle), the desktop screenshot
test on both back ends (116 scenes each, `store-loading` new, no other
image changed) and the install and power-cut test passed; 666 of the 670
Windows C and C++ program builds matched Windows and none differed. The
other 4 (`indrag`) were not compared: the host shows outlines while
windows are dragged. 0 compiler warnings.** `cputimes`' MSVC `/MT` build
matched only when Windows ran it again, alone. The store's install took 68
and 75 ms. On loopback the old and the new system execute the same
instructions (`-icount`, twice each: TCP 43,274 against 43,273 µs of
processor time per MB, UDP round trips 15 µs on both, connections
6,535-6,862 a second against 6,668-6,674).

The run before (2026-12-23, the faster `cargo xtask test`, on piece 13's
system; the host in use, other builds beside it): **7 min 17 s; 606/606
host tests (7 new, all of the harness), 126/126 kernel tests, the network
step twice with 36/36 each, the shell session, the desktop screenshot test
on both back ends (all 115 reference images) and the install and power-cut
test passed; 658 of the 670 Windows C and C++ program builds matched
Windows and none differed. 12 were not compared, as the host was in use
(`insend`, `menutrack`) or shows outlines while windows are dragged
(`indrag`). 0 compiler warnings.** Two of `procimage`'s builds matched only
when Windows ran them again, alone. A run before failed
`net_dhcp_lease_times`: the harness's verdict reached the guest 5 s late
while the host's disk was busy, and the test measured from there; it now
measures from the lease's own end. The disk figures (`disk*_io`) are not
comparable with earlier ones: test disks no longer wait for the host's
disk at a flush. `--one-by-one` runs the same steps and has not been run
in full yet.

The run before that (2026-12-18, Phase 6 piece 13, the exit tests and the review
of the phase; QEMU 11.1 on Windows 11, the host in use): **599/599 host
tests (53 new: 32 of `opos-net`, 4 of `opos-dns`, 2 of `opos-http`, 7
of `opos-pkg`, 1 of `opos-gdi`, 1 of the harness, the 6 of
`opos-fuzz`; 3 ignored as before) and the fuzzer's short campaign,
126/126 kernel tests, the network step twice with 36/36 each, the shell
session (guest CPUs 100% idle), the desktop screenshot test on both
display back ends (116 scenes on each; no reference image changed, the
store's scenes now installing on its worker thread), and install /
boot from disk / power-cut recovery (fsck clean, all 85 synced files
complete) passed; the C step, cut short in that run, ran again on its
own with the same build: 669 of the 670 Windows C and C++ program
builds matched Windows, none was left uncompared, and the other,
`sockasync`'s MinGW-UCRT build, differed on the Windows side (a send
there reported a reset) and matched run alone. In the runs before, the
Windows side of `cputimes` (kernel time under load) and OpOS's side of
`clipbrd`'s MinGW-UCRT build (a bitmap not deleted, once) differed and
matched run alone. 0 compiler warnings.** The figures, on a busy host:
the system call round trip 442-515 ns; boot to `OPOS-READY` 2.21 s;
`store_install` 89 ms (framebuffer) and 82 ms (virtio-gpu); TCP on
loopback 46-69 MB/s each way and 3,248-3,636 connections a second (see
Measurements for A B B A against piece 12).

Before that (2026-12-16, Phase 6 piece 12, the App Store and installer,
rebased on piece 11; QEMU 11.1 on Windows 11, the host in use):
**546/546 host tests (42 new: 10 of `opos-crypto`'s SHA-512 and
Ed25519, the 8 of `opos-http`, the 6 of `opos-inflate`, the 16 of
`opos-pkg`, 2 of the harness's store repository and HTTP server; 3
ignored as before), 126/126 kernel tests, the network step twice with
36/36 each, the shell session (guest CPUs 100% idle), the desktop
screenshot test on both display back ends (115 scenes on each, the ten
`store-*` scenes new: the store's log lines checked, the test repository
answering 14 HTTP requests, and `C:\Program Files` read back empty from
the disk afterwards; the Settings references made again after the
rebase came out identical to piece 11's, memory figure 492 MB included),
and install / boot from disk / power-cut recovery (fsck clean, all 70
synced files complete, registry and Settings' static address kept)
passed. 617 of the 638 Windows C and C++ program builds matched Windows
and none differed; the other 21 were not compared, each for a reason the
host gave (its keyboard's language and layout, someone using its mouse
or keyboard, a message box losing the activation, drag outlines). 0
compiler warnings.** The figures, on a busy host: the system call round
trip 604-608 ns; boot to `OPOS-READY` 2.72 s; `store_install` 223 ms
(framebuffer) and 111 ms (virtio-gpu) for the 14,717-byte test package
(85-108 ms in the runs before the rebase: it moves with the host's load);
TCP on loopback 47-49 MB/s each way and 2,670-2,740 connections a second
(piece 11's run: 43-49 MB/s, 2,481-2,815; this piece changes nothing in
the kernel but one default environment variable). Before the rebase, on
piece 6, the same run passed with 540 host tests and 110 scenes; the
Windows C programs that differed there (`apporbits`, `tpool`) differed on
the Windows side while the host was in use and matched run alone.

The run before that (2026-12-16, Phase 6 piece 11, iphlpapi and the network tools,
on piece 6; QEMU 11.1 on Windows 11, the host in use): **504/504 host
tests (6 new: `opos-net`'s echo TTL and hop limit, DHCP turned off and
on, a closed connection recognised by its old id; `opos-winabi`'s new
records), 126/126 kernel tests (`w32afd.exe` also throws hostile
arguments at the five new control codes), the network step twice with
36/36 each, the shell session (guest CPUs 100% idle), the desktop
screenshot test on both display back ends (106 scenes on each, five new:
`terminal-ping`, `terminal-ipconfig`, `terminal-netstat`,
`settings-network`, `settings-network-static`; `settings-wallpaper`,
`settings-accent` and `settings-light` made again: the Network button is
new and the memory figure is 492 MB, one less with the larger kernel,
the only pixels that differ), and install / boot from disk / power-cut
recovery (fsck clean, all 85 synced files complete, registry kept; a
static address set through `settings /network static` in use at once and
after the reboot) passed. 634 of the 638 Windows C and C++ program builds
matched Windows, all 20 of the five new `iphlp*.c` among them; the other
4 (`apporder-mt`, `cputimes` twice, `insend-md`) differed while the host
was in use: run again alone, `apporder` and `cputimes` matched in all
their builds and `insend` was not compared (someone using the host's
mouse or keyboard). 0 compiler warnings.** After the run the AFD owner
records were made one a slot (each socket made had scanned a list of up
to 8,192); the kernel tests (126/126, `w32afd.exe`), the network step
(36/36, four times) and `iphlpsock` (all builds matching) were run again
on that. The figures, on a busy host (a game recorder running): the
system call round trip 608-700 ns; boot to `OPOS-READY` 2.15 s; TCP on
loopback 43-49 MB/s each way, 2,481-2,815 connections a second, UDP
round trips 92-96 µs (A B B A against piece 6 in one sitting: piece 6
44-49 MB/s, 2,581-2,779 a second, 82-94 µs: no change; piece 6's own run
had 73-86 MB/s on a quieter host).

Before that (2026-12-15, Phase 6 piece 6, Winsock's asynchronous calls
and mswsock, on piece 8; QEMU 11.1 on Windows 11, the host in use):
**498/498 host tests (1 new: `opos-net`'s per-connection keep-alive
times; 3 ignored as before), 126/126 kernel tests (`w32afd.exe` also
throws hostile arguments at the six new control codes), the network
step twice with 36/36 each, the shell session (guest CPUs 100% idle),
the desktop screenshot test on both display back ends (100 scenes on
each; the files scene's double click fixed, see "Found and not fixed"),
and install / boot from disk / power-cut recovery (fsck clean, all 85
synced files complete, registry kept) passed. 586 of the 618 Windows C
and C++ program builds matched Windows and none differed, all 28 of the
seven new socket programs among them (`sockovl`, `sockevent`,
`sockasync`, `sockpoll`, `sockioctl`, `sockmsx`, `sockiocp`); the other
32 were not compared, each for a reason the host gave (its keyboard's
language and layout, someone using its mouse, keyboard or desktop),
`insend` with its new case among them. 0 compiler warnings.** The
figures: the system call round trip 603-613 ns (the host busy); boot to
`OPOS-READY` 2.72 s; TCP on loopback 73.5-85.8 MB/s each way and
6,170-6,420 connections a second (A B B A against piece 8 in one
sitting: no change); `winsock_loopback` through ws2_32 101-122 MB/s,
TCP round trip 127-135 µs, UDP 93-98 µs; the IOCP echo server 5,368-6,510
round trips a second.

Earlier (2026-12-15, Phase 6 piece 8, IPv6, on piece 7; QEMU 11.1 on
Windows 11, the host in use): **497/497 host tests (39 new: 37 of
`opos-net`, 2 of the peer's IPv6), 126/126 kernel tests (`w32afd.exe`
now opens AF_INET6 and takes ACCEPT's 40-byte reply), the network step
twice with 36/36 each (the ten `net6_*` tests new; `net6_slaac` also
checks the resolver's server list), the shell session (guest CPUs 100%
idle), the desktop screenshot test on both display back ends (the
Settings scenes' references made again: the memory figure is 493 MB, one
less with the larger kernel), and install / boot from disk / power-cut
recovery (fsck clean, all 85 synced files complete, registry kept)
passed. 558 of the 590 Windows C and C++ program builds matched Windows
and none differed, all 4 of `sock6` and those of `dnsgai` (with its IPv6
lines back) among them; the other 32 were not compared, each for a reason
the host gave (its keyboard's language and layout, someone using its
mouse, keyboard or desktop). The whole run stopped once at that step on
an internal compiler error of MinGW's gcc in its own `avx512vlintrin.h`
while building the unchanged `sockproc.c`; the step passed when run
again alone. 0 compiler warnings.** The figures, on a busy host: the
system call round trip 443-462 ns; boot to `OPOS-READY` 2.37 s; TCP on
loopback 61 MB/s each way, 3,345-3,356 connections a second (A B B A
against piece 7 in one sitting: piece 7 2,353-2,517, piece 8
2,684-2,760, TCP 45-47 MB/s both); IPv6 ping on loopback 84-115 µs, to
the peer 872-984 µs; TCP from the host's ::1 through slirp 61-78 MB/s.

Earlier (2026-12-15, Phase 6 piece 7, name resolution, on piece 5;
QEMU 11.1 on Windows 11, the host in use): **458/458 host tests (24
new: the 23 of `opos-dns`, 1 of the peer's DNS server), 126/126 kernel
tests, the network step twice with 26/26 each (`net_dns_peer` new), the
shell session (guest CPUs 100% idle), the desktop screenshot test on
both display back ends, and install / boot from disk / power-cut
recovery (fsck clean, all 95 synced files complete, registry kept)
passed. 585 of the 586 Windows C and C++ program builds matched
Windows, all 8 of `dnsquery` and `dnsgai` among them; `insend-md`
differed on the Windows side (a key's repeat count of 2 where it is 1,
someone using the host's keyboard) and matched when run again alone. 0
compiler warnings.** The figures, on a busy host: the system call round
trip 677-695 ns; boot to `OPOS-READY` 1.69 s; `net_dns` a query
answered by the peer 527-561 µs cold, 247-258 µs from the process's
cache (before the configuration and hosts file were kept for a second,
the cached figure was 711-771 µs); TCP on loopback in the network step
85-87 MB/s each way.

Earlier (2026-12-15, Phase 6 piece 5, sockets and ws2_32's Berkeley
calls, on piece 4; QEMU 11.1 on Windows 11): **434/434 host tests (8
new: 5 of `opos-net`, 3 of `opos-winabi`), 126/126 kernel tests
(`sockets_refuse_hostile_arguments` and `net_wake_when_due_by_sleep_time`
new, `mutex_counter_is_exact` with a second failed `try_lock`), the
network step twice with 25/25 each, the shell session (guest CPUs 100%
idle), the desktop screenshot test on both display back ends, and
install / boot from disk / power-cut recovery (fsck clean, all 100
synced files complete, registry kept) passed. 562 of the 578 Windows C
and C++ program builds matched Windows, all 44 of the socket programs'
among them; the other 16 were not compared, each for a reason the host
gave (its keyboard's language and layout: `clipbrd`, `inkeys`; its last
input from the keyboard: `dlgcreate`; outlines while dragging:
`indrag`). 0 compiler warnings.** The figures: the system call round
trip 339-342 ns; boot to `OPOS-READY` 1.58 s; TCP on loopback in the
network step 68-73 MB/s each way, 6,047-6,105 connections a second
(the A B B A row of the measurements compares it with piece 4); Winsock
as its row gives it.

Earlier (2026-12-15, Phase 6 piece 4, TCP's throughput and recovery, on
piece 3; QEMU 11.1 on Windows 11): **426/426 host tests (26 new: 24 of
`opos-net`, 2 of the harness's peer), 124/124 kernel tests
(`net_virtio_merged_buffers` new, `net_checksum_offload` with short
frames), the network step twice with 25/25 each (`net_tcp_peer_sink`,
`net_tcp_peer_sack`, `net_tcp_peer_pmtu` new), the shell session, the
desktop screenshot test on both display back ends, and install / boot
from disk / power-cut recovery (fsck clean, all 95 synced files
complete, registry kept) passed. 530 of the 534 Windows C and C++
program builds matched Windows; the other 4 (`apporbits` three times,
`menudata` once) differed on the Windows side, whose window was
minimized while the host was in use (`WM_SIZE 1 0x0`, a client of 0 x
0), and all 8 builds of the two matched when run again alone. 0
compiler warnings.** The figures: the system call round trip 373-380
ns; boot to `OPOS-READY` 2.07 s; TCP as the A B B A row of the
measurements gives it (loopback 78-88 MB/s each way, 6,042-6,351
connections a second; the network step of this run on loopback 82-86
MB/s).

Earlier (2026-12-14, Phase 6 piece 3, TCP, on piece 10c; QEMU 11.1 on Windows 11): **400/400
host tests (57 new: 53 of `opos-net`, 4 of the harness), 123/123 kernel
tests, the network step twice with 22/22 each (10 new for TCP;
virtio-net on the peer and the e1000e on slirp, then the other way
round), the shell session, the desktop screenshot test on both display
back ends (100 scenes on each, each equal to its reference image;
`settings-wallpaper`, `settings-accent` and `settings-light` changed:
Settings shows 494 MB of memory where it showed 495, the kernel being
larger by TCP, the only pixels that differ from piece 10c's images),
and install / boot from disk / power-cut recovery (fsck clean, all 85
synced files complete, registry kept) passed. 502 of the 534 Windows C
and C++ program builds matched Windows; the other 32 were not compared,
each for a reason the host gave (someone was using its mouse, keyboard
or desktop: `indrag`, `insend`, `menutrack`, `wndminmax`, `wndshow`,
`wndtopmost`; its keyboard layout was US-International: `inkeys`, and
`clipbrd`'s locale). 0 compiler warnings.** The figures, on a busy
host: the system call round trip 592-598 ns; boot to `OPOS-READY`
2.42 s; TCP on loopback 34.9-35.3 MB/s each way with both directions
at once (one segment of 65,495 bytes in a 64 KiB window: no window
scaling until piece 4) and 3,244-3,446 connections a second; through
slirp to the host 19-24 MB/s out and 57-62 MB/s in. The run before on
cbc1376 (the same code, a less busy moment) gave loopback 34-54 MB/s,
2,865-4,337 connections a second and slirp 29-53 out, 86-101 in.

An earlier run (2026-12-14, Phase 6 piece 2, IPv4 and the network step,
rebased on pieces 10a, 10e and 9; QEMU 11.1 on Windows 11): **340/340
host tests (65 new: 60 of `opos-net`, 5 of the harness), 123/123 kernel
tests (virtio-net and the e1000e each on a peer of its own), the new
network step twice with 12/12 each (virtio-net on the peer and the
e1000e on slirp, then the other way round), the shell session (`net`
with the stack, `ping 127.0.0.1 -n 2`), the desktop screenshot test on
both display back ends (88 scenes on each, each but `damage-full` equal
to its reference image; `settings-wallpaper` and `settings-accent`
changed: Settings shows 495 MB of memory where it showed 496, the
kernel being larger by the stack and the memory it manages smaller, the
only pixels that differ from piece 10a's images), and install / boot
from disk / power-cut recovery (fsck clean, all 80 synced files
complete, registry kept) passed. 533 of the 534 Windows C and C++
program builds matched Windows; the other, `wndpaint` built with MinGW
and MSVCRT, differed on the Windows side (an extra WM_WINDOWPOSCHANGING
there, as in piece 9's runs) and matched when run again alone. None
were listed as not compared. 0 compiler warnings.** The figures, on a
busy host: the system call round trip 675-694 ns; boot to `OPOS-READY`
2.63 s; on loopback ping 48-55 µs on average and a UDP request and
response 67-76 µs; a lease 3.02-3.03 s after DISCOVER, from the peer and
from slirp alike (three ARP probes a second apart take 3 s of it).
Through the peer and slirp the figures move two- or threefold between
runs on this host; the Measurements table gives them by device model.
Before the rebase (virtio-net on both links, five runs) the peer's
ping was 357-378 µs and slirp's 100-143 µs.

The review's run (2026-12-14, the review of Phase 5, on the review's branch at
ffdc2bf; QEMU 11.1 on Windows 11): **246/246 host tests (new: regions of
many rectangles, hostile fonts, the console's widest buffer and its
snapshot's padding, PNG at its largest limits, a JFIF and Adobe JPEG),
111/111 kernel tests (`usb_hid_reports_decode` with two hostile report
descriptors), the shell session, the desktop screenshot test on both
display back ends (80 scenes on each, each equal to its reference image;
`taskmgr-ended` changed: the list box's caret moves to the new last row
when the last goes, as on Windows), and install / boot from disk /
power-cut recovery (fsck clean on the host and in OpOS, all 95 synced
files complete, registry kept) passed. 465 of the 486 Windows C and C++
program builds (124 programs, one new: `ctlbounds`) matched Windows; the
other 21 were not compared, each for a reason the host gave: someone was
using its mouse and keyboard (`indrag`, `insend`, `menutrack`), its
keyboard layout was US-International (`inkeys`, and `clipbrd`'s locale),
`indrag`'s outline drag, and `dlgkeys`' dialog losing the focus to
another program. 0 compiler warnings.** The figures, with someone using
the host: the system call round trip 344 and 469 ns (two runs in one
boot; under the same load, A B B A, the final code and the same code
without the review's deferred unmapping could not be told apart:
340-476 against 332-473 ns); OpFS wrote 44-55 and read 49-60 MiB/s. The
compositor's animation at 60.0 fps with no tick missed (compose 2.3 ms,
present 0.18 ms on the framebuffer and 0.36 ms on virtio-gpu); a whole
frame composed in 10.0 and 9.5 ms. At 60.0 fps with no tick missed on
both back ends: the dock, toasts, minimizing and restoring into the dock
and in place, Orbits' GDI animation (its pictures at 57.5 and 58.7 a
second, 58.9 fps by its own count), dragging, sizing (the program
repainting at 47 a second) and Notepad's scroll; below it, opening
(24-47 fps) and closing (38-60) windows, minimizing and restoring a
program's window (51-60) and the launcher (33-51). A program's 300 lines
in the Terminal reached the screen in 51 and 67 ms; boot 2328 ms, install
1778 ms, boot from disk 1824 ms.

The run before (2026-12-11, Phase 5 piece 15 part 2, real GUI programs and
frame-time tests, on main 38f2b5a; QEMU 11.1 on Windows 11): **236/236
host tests (3 new: gdi32's SSE2 row copy and fill, a glass layer's kept
backdrop), 111/111 kernel tests, the shell session, the desktop
screenshot test on both display back ends (80 scenes on each, six new:
`orbits`, `swatches`, `swatches-about`, `swatches-save`, `order-invalid`
and `order`, each equal to its reference image; the real programs' log
lines as expected), and install / boot from disk / power-cut recovery
(fsck clean on the host and in OpOS, all 85 synced files complete,
registry kept) passed. 471 of the 482 Windows C and C++ program builds
(123 programs, five new: `apporbits`, `appswatches`, `apporder`,
`wsprint`, `wmcmdline`) matched Windows; eleven differed on Windows's
side, each a variation seen before: `wndtopmost` (all four; Windows
left the window where it was after HWND_TOP, as the test's comment
describes, again when run alone), `dlgcreate` (all four: Windows's
WM_UPDATEUISTATE), `ctlscroll`'s two MinGW builds (Windows saw a drag of
the thumb that no other build saw) and `cputimes`' MinGW MSVCRT build
(the busy host); run on their own, `dlgcreate`, `ctlscroll` and
`cputimes` matched in all their builds. 0 compiler warnings.** The real
programs found: `wsprintfA`/`W` and `IsDBCSLeadByte(Ex)` missing; the
`#` flag put its `0x` after the width's padding (Windows puts it next to
the digits); SetWindowText (and SetDlgItemText) of another process's
window sent it WM_SETTEXT, where Windows only sets the text; `/MD` GUI
programs did not start (the CRT lacked
`_get_narrow_winmain_command_line` and `_get_wide_winmain_command_line`);
the edit control ignored the mouse wheel, so Notepad did not scroll by
it (now as measured, `ctledit`); and ellipses differ from Windows's by a
pixel here and there on their outlines (Windows draws Bézier polygons),
which `apporbits` leaves out. The frame-time tests found the two slow
spots the piece was to work on, measured with three builds alternated
A B C C B A under one host load (A: neither change; B: gdi32's row
copies and fills; C: both, the final code; full GUI runs, both back
ends): gdi32 copying and filling a pixel at a time (Orbits 17.6-17.9
fps with its frame's copy taking 26 ms, against 58.2-59.1 fps and
0.48-0.58 ms; the Terminal's slowest redraw 56-63 against 7-14 ms;
Orbits' pictures on the screen 17.3-17.8 against 56.7-58.5 a second,
Notepad's scroll 32.4 against 60) and the glass backdrop blurred again
every frame (composing Orbits' animation 5.5-5.7 ms with B, 2.8-3.3 ms
with C; Notepad's scroll 4.6-4.7 against 1.9-2.0 ms; the launcher's pop
unchanged, 33.8-34.7 against 33.7-37.6 ms, as its own shadow under its
glass changes every frame). Which frame-time tests reach 60 fps and
which do not is under Measurements. Six reference images are new
(looked at before they were blessed) and two changed: `notepad-open`
and `notepad-saveas` list `long.txt`, the scroll test's file, which the
harness now puts in `\ctests`; nothing else differs from 38f2b5a. The
host was busy (system call round trip 596-606 ns; OpFS wrote 29-36 and
read 29-36 MiB/s); on a quiet host, 330-343 ns. The compositor's
animation at 60.0 fps with no tick missed (compose 3.3 ms, present 0.25
ms on the framebuffer and 0.48 ms on virtio-gpu); a whole frame composed
in 16.2 and 14.5 ms; a program's 300 lines in the Terminal reached the
screen in 74 and 75 ms; boot 2031 ms, install 2402 ms, boot from disk
1535 ms.

### Review of Phase 6

Piece 13 closed the phase. Three ordinary Winsock programs in
`net/tests/apps`, with nothing of OpOS in them, are built four ways
beside their drivers and compared with Windows: `echoserv` (an echo
server on a completion port: AcceptEx through
SIO_GET_EXTENSION_FUNCTION_POINTER, WSARecv and WSASend, `-n` connections
then stop; `netecho.c` runs it with 16 clients of 30 messages up to 16 KB,
a 2 MiB stream, a client that resets, then two IPv6 clients on ::1, and
the harness's own echo service), `chatsrv` and `chatcli` (a chat server
on select with nicknames, /who, /quit, broadcasts and lines too long,
and its client; `netchat.c` scripts three clients, a refused name, a
client of its own that sends in pieces and resets, and 40 lines in a
burst) and `httpget` (an HTTP/1.1 downloader on getaddrinfo and WSAPoll:
keep-alive, Content-Length, chunked with an extension and a trailer, to
the close, redirects absolute and relative with a loop, a 404, `-o`;
`nethttp.c` runs it against the harness's new web site,
`netsvc::HttpSite`). In OpOS the site's name, `http.peer.test`, is known
only to the harness's frame-level peer, whose DNS server answers with
the host's address through slirp: the C step's QEMU now has the peer on
an e1000e beside slirp's virtio-net, so the name is looked up over one
card and the site reached over the other. All three match Windows in
all four builds. Two were the programs' own faults, found by the
comparison: Windows's WSAPoll reports a refused connect as POLLHUP,
POLLERR and POLLWRNORM, and the old MSVCRT's exit waits for the lock of
a stdin that another thread is reading with fgets (the client now reads
its input with ReadFile).

A correctness review went through the whole phase (`git diff
424ba9f..eb4954f`, 17 commits, about 79,000 lines): the kernel's side
and AFD (`kernel/src/net/`, `kernel/src/syscall/socket.rs`,
`opos_winabi::afd`) by hand; the stack's IPv4, TCP and IPv6, the
drivers, the Winsock DLLs, the resolver with dnsapi and iphlpapi, the
store and its crates, and piece 10's leftovers each by a review agent.
Every finding was checked by reading the code and, wherever one could
be made, fixed with a test that failed first (host tests in the crates;
C programs compared with Windows for the DLLs: `sockedge.c`,
`temppath.c`, `iphlpecho.c`, `gdiedge.c`, `ctlnodata.c`, `lstrcpyn.c`'s
new cases; kernel self-tests for the drivers). Fixed:

- **TCP.** A passive connection ignored the path MTU already learned
  (and every later ICMP message), and stalled behind a 1280-byte path; a
  program reading in small pieces never reopened a scaled window the
  peer saw as zero; timestamps sampled the RTT in whole milliseconds, so
  on a LAN the smoothed RTT fell to 0 and a tail-loss probe went out
  with every flight; one challenge-ACK bucket for the whole stack was
  CVE-2016-5696's side channel (now one per connection and a stack-wide
  limit of random size); a closed socket answered old data retransmitted
  with a FIN by a reset; a newer SYN never reopened a connection in
  TIME-WAIT; a SACKed window probe left the scoreboard's counters wrong
  for good; the data RTO after SYN retries kept the backed-off value
  (RFC 6298 says 3 s).
- **IPv4.** Empty UDP datagrams queued without limit (each datagram is
  now charged 64 bytes besides its data); an ARP probe for our own
  address went unanswered (RFC 5227); a second address on an interface
  dropped its gateway; multicast needed SO_BROADCAST and went to the
  gateway's MAC; and five smaller ones (a DHCP ACK without a server
  identifier, a T1 of 0 renewing without pause, a renewal's new mask,
  two listeners sharing a port, the echo socket's replies kept without
  a byte limit, an ICMP error sent to a subnet's broadcast address).
- **IPv6.** A router that failed unreachability detection left the
  router list (and the host without a route); a redirect to a target
  that died was kept for good; neighbour discovery messages in fragments
  were obeyed (RFC 6980); and six smaller ones (eight extension headers
  one too many for the error rule, MLD queries answered at once, a
  Packet Too Big about no socket, a router advertisement removing a
  manual address's prefix, preferred above valid lifetimes, a full DNS
  server list).
- **The kernel and drivers.** WSAEnumNetworkEvents reset the event after
  letting go of the endpoint's lock, so an event recorded in between was
  lost (no test can show the race; read and fixed); virtio-net checked a
  received length against 2 KiB, not the length the buffer was posted
  with, read the other buffers of a refused merged frame as frames, and
  could take a buffer named twice in one batch as a new frame
  (`net_virtio_merged_buffers` now refuses such a frame and receives the
  next).
- **Winsock.** Calls that finish at once (getsockopt, ioctlsocket, ...)
  signalled the socket's handle, so a wait on it returned while
  overlapped I/O was still pending, and WSAGetOverlappedResult then
  reported a pending request done, letting the program free buffers the
  kernel later wrote; the hostent of gethostbyname and gethostbyaddr
  lived in 128 shared slots never freed, so threads 128 apart freed each
  other's; two internal flag bits of send and recv were obeyed (one of
  them reads the buffer as an array of WSABUFs: refused now, as
  Windows refuses unknown flags); TransmitFile with TF_DISCONNECT sent
  only part of a file on a non-blocking socket; WSARecvMsg left MSG_TRUNC
  out for a datagram already waiting; select's timeouts under a
  millisecond did not wait; WSAIoctl's completion routines never ran for
  codes done at once; a failed CreateThread left WSAAsyncSelect without
  its helper for good.
- **iphlpapi, dnsapi and the resolver.** An answer of more than 64
  records in a section was taken for a stranger's and the query timed
  out; a FORMERR without the question never made the resolver ask again
  without EDNS(0); the cache underflowed when another thread stored an
  entry after this one read the clock; RFC 6724's sort was not a total
  order with IPv4-mapped destinations (a sort of more than 20 could
  panic); IcmpSendEcho2 with an event left the reply buffer unwritten
  when it failed (a source address not ours is now refused at once, as
  on Windows), and counted an ICMP error reply as none (Windows: one
  reply with the status); NotifyIpInterfaceChange could miss the first
  change.
- **The App Store.** A signature with a multi-byte character panicked the
  parser; installing over a folder the store did not install deleted
  it; a server sending a byte at a time held the store for ever (each
  download now has a deadline: 60 s plus 64 KB/s of its size limit);
  launcher names of other packages and the built-in ones were taken
  over; older versions installed over newer ones (`oppkg /force` still
  can); two installers could run at once (now a named mutex); and four
  smaller ones. The store installs and removes on a worker thread, so
  its window answers while a package downloads.
- **Piece 10's leftovers.** PolyBezier and PolyBezierTo panicked on a
  NULL array or a bad count; RoundRect, ellipses and wide lines
  overflowed on huge figures (Windows draws none 2^27 pixels across;
  now neither does OpOS); CopyFile from a file that shrank wrote zeros;
  lstrcpynW missed the last unit of a page; a no-data list box panicked
  on an insert. kernel32 gained GetTempPathA and a real GetTempPathW
  (TMP, TEMP, USERPROFILE, then the Windows folder, with Windows's
  quirks for small buffers).

The first full run found three faults in the fixes themselves, each
fixed with a test that failed first: charging every datagram 64 bytes
made the largest (65,507 bytes) no longer fit an empty 64 KiB buffer
(the one arriving is now charged its bytes only, as Windows takes it);
a refused connect whose SYN sent again went unanswered waited out the
SYN's back-off (8 s) instead of failing as refused; and the store's
update could not move the folder of the app that had just closed
(its image still held a moment): the move is tried again for up to
5 s while access is denied.

The known items: Windows tries a refused connect again (about 2 s on
127.0.0.1 on this host), and OpOS now does twice, 500 ms apart; on
loopback a short segment is acknowledged as soon as the program has
read it, so Nagle's next short segment no longer waits 40 ms (an ACK
at once for every segment, tried first, let each short write go alone
and cost bulk loopback TCP 12% under TCG; this rule costs it about 7%,
the price of Windows's behaviour); a connection in TIME-WAIT does not hold its port whether
its socket is closed or not; `netsvc::tests::datagrams_come_back` waits
for the echo service's count (it counted after sending); the three
`opos-net` tests that failed in debug builds pass there (their streams
and seeds are scaled for debug, the release bounds unchanged);
`net_tcp_peer_sack`'s one-off 10,056 bytes against 7 x 1460 was the
test's, which assumed every dropped segment full (Nagle and the
tail-loss probe send shorter ones); OpOS's `ping.exe` run on Windows
gets error 8 because Windows loads OpOS's own `iphlpapi.dll` from the
build folder beside it (Windows's KnownDLLs list has no iphlpapi), whose
AFD open fails on Windows's AFD: not a fault of the program.

A fuzzing campaign of our own (`net/fuzz`, `cargo xtask fuzz`; a short
fixed-seed run is a step of `cargo xtask test`) covers Ethernet, ARP,
IPv4 with fragments, ICMP, UDP, TCP, IPv6 with extension headers,
ICMPv6 with neighbour discovery and MLD, DHCP, DNS, HTTP, ZIP and
inflate: generators that know each format (packets in lists that a
mutation can drop, repeat or swap, with checksums put right after the
mutation so the bytes reach the parsers behind them; TCP segments
numbered from a live connection; DHCP replies carrying the client's
transaction), byte mutations, and the inputs that reach a new drop
reason, counter, event or error kept for more. Each input is checked
for a panic, a hang (5 s) and memory (each message's peak, or what a
stack keeps alive).

Fixed without a test that failed first (none can be made, or the
comparison cannot be run here), each read and checked: the event
record's race above; ws2_32's per-thread blocks freed at the thread's
detach and WSAIoctl's completion routines; select's short timeouts;
ICMP errors in IcmpSendEcho2 (QEMU's networks send none to OpOS);
NotifyIpInterfaceChange's first change; the store's worker thread
(checked by the GUI test's store scene, which installs, updates and
removes through it).

Left, each low or with a reason (the others on this list were fixed
afterwards: Phase 6's leftovers, below):

- **IcmpSendEcho2's reply buffer when its worker fails late** (not a
  bad source address, which is refused at once as on Windows): written
  now, but no test reaches the case.
- **The kernel's hidden-file rule** (`fs/mod.rs`): only FILE_OVERWRITE_IF
  (CREATE_ALWAYS) checks the hidden and system attributes; Windows
  probably checks FILE_OVERWRITE (TRUNCATE_EXISTING) too. Not measured.
- **SACK's scoreboard** costs more per ACK as the MSS shrinks (to 64
  bytes, the stack's floor): bounded, not a fault.

The other items the phase handed on: piece 5's ~10% on loopback TCP is
not the readiness hand-over's list: `afd::note_ready` switched off alone
changed nothing (42.5-45.7 MB/s against 43.1-45.2 with it, A B C C B A
on a busy host); it was explained afterwards (Phase 6's leftovers,
below: where the code lies in QEMU, not work); `insend.c`'s capture case was
never compared with Windows (the host was in use through every run of this
piece, and its real input is compared only on an idle host); the MinGW gcc crash on `wndcreate.c`
did not come back in this piece's three full runs. One build differed
once in OpOS and matched when run again alone: `clipbrd`'s MinGW-UCRT
build reported a bitmap not deleted (seen once; not found).

Two campaigns ran: 60 s a target (about 110 million inputs) while the
fuzzer was tuned, then 600 s a target (seed 6d13a7, 441 million
inputs: Ethernet 24.6 million, ARP 29.1, IPv4 25.5, ICMP 25.8, UDP
39.3, TCP 26.6, IPv6 19.3, ICMPv6 23.1, DHCP 21.9, DNS 44.1, HTTP
104.6, ZIP 5.0, inflate 51.8). Neither found a panic, a hang or memory
beyond a limit: the most a stack kept alive was 1.1 MiB (TCP), the
slowest single input took 42 ms (a burst of Ethernet frames), and a
ZIP of 1 MiB entries peaked at 1 MiB.

### Phase 7

Twenty pieces were built at the same time, each on piece 1's interfaces;
they are merged in batches with one full run each. Sound is checked in the
WAV file that QEMU's sound card writes; nothing was tried on real hardware.

- **1, the ground.** The interfaces of ARCHITECTURE.md as code, the
  kernel's controller table whole (with injected controllers for tests),
  every new crate and DLL as one that builds and loads, the harness's sound
  step, and what the plan's reviews changed afterwards.
- **2, thread priorities and avrt.** SetThreadPriority, SetPriorityClass
  and `avrt.dll` work, a waiting thread lends its priority to the holder of
  a sleeping mutex, and a thread ready for 4 s without running gets a
  boost. Not as on Windows: avrt's tasks are a table, not the registry's,
  and those of the category High run at 23 (Windows: 23 to 26); task
  indexes are good in one process; boost flags and the process's background
  mode are only remembered. The mixer's priority, 24, is refused to
  every other process, and no other process can change the priority of the
  mixer's (Windows refuses to open its audiodg.exe for that; here the change
  fails with the same error).
- **3, timers.** High-resolution waitable timers, timer queues and registered
  waits. A 1 ms timer comes every 1.4 ms on average, as it does on the Windows
  below it (Measurements). Not as on Windows: a mutex or an invalid handle in
  RegisterWaitForSingleObject does not end the process; a signal that arrives
  just as its wait is unregistered may be lost, and a wait that cannot start
  again for lack of memory stops without a word.
- **4, the HD Audio driver.** Samples come out bit for bit on both of
  QEMU's controllers, and a ring goes round 1,000 times without a fault.
  Jacks were tried on simulated codecs only: in the driver itself a made-up
  report wakes who waits for it, but its jack thread has never run, as QEMU
  has no jack. The fallback without command rings plays in a test. If the
  first codec is dead, the ones after it are asked through the immediate
  registers too.
- **5 and 6, the kernel's audio and the mixer.** Programs' streams reach the
  card through `audiodg.exe`, 29 ms after they are written; a player or the
  mixer that dies harms no other. A test in which the host's interrupts came
  late is played again, three times at most; late without that is a failure. A
  resampled stereo stream costs about eleven times one at 48 kHz, a mono one
  seven times (32 streams on the host: 219, 140 and 20 us a pass): in QEMU
  without acceleration 32 stereo ones take 25 ms of each 10 ms period and
  would not play without gaps. Left: adding up all streams of one rate before
  one filter. It changes the last bits, a stream's peak would be taken before
  the filter, and a RESET would leave up to 1.8 ms of old sound.
- **7, sample mathematics.** Conversions, mixing, the resampler, WAV and
  ADPCM, the measuring tools. Not there: RF64, 64-bit float, 24-bit samples
  in 32-bit containers marked as plain PCM. The folding of channels is
  that of Windows's resampler, not compared with its live mixer.
- **8, COM.** `ole32` for one process: apartments, class objects, activation,
  marshaling within the process, streams on memory, PROPVARIANT. There are no
  proxies: an interface goes to another apartment only if its object marshals
  itself, else E_NOINTERFACE. Not there: the neutral apartment, servers in
  other processes, structured storage, the OLE clipboard, drag and drop.
  CoWaitForMultipleHandles with COWAIT_DISPATCH_WINDOW_MESSAGES does not end
  while a window keeps posting to itself, as on Windows. `ntdll` now says of a
  file that is no image that it is a bad one, not a missing one.
- **9 and 10, controllers on USB.** HID gamepads and joysticks, Xbox 360
  pads (wired, and wireless through their receiver), Xbox One and Series
  pads; a report is with the waiting thread 61 us (median) after it came.
  Only scripted pads were tried, no real one. An Xbox One or Series pad is
  seen from its first input on, not when it is plugged in. No rumble for
  HID pads without an interrupt OUT endpoint or an entry in the table;
  that of an Xbox One pad ends after about 11 minutes unless it is set
  again. Not used: trigger motors, the share button, headsets, the
  player's lights; nothing over Bluetooth.
- **11, XInput.** 1.4, 1.3 and 9.1.0. Not there: ordinals 101 to 109,
  headset sound, wireless batteries. How a held key repeats is OpOS's own.
- **12, DirectInput and HID.** Keyboard, mouse and controllers, with force
  feedback on a controller's two motors; that follows Microsoft's
  documentation, as Windows had no controller to compare with. Not there:
  conditions and custom forces, effects from files, action mapping,
  `dinput.dll` before 8, exclusive access between processes, the shell's
  Windows key under DISCL_NOWINKEY. Fast relative axes of a controller can
  lose motion. The event at the loss of the foreground follows the
  documentation, not a measurement.
- **13, raw input and the captured mouse.** WM_INPUT for mice and
  keyboards, ClipCursor, hidden cursors that stay hidden, mouse buttons 4
  and 5, the horizontal wheel over USB, the media keys. Chosen, not
  measured: the names, types and key counts of PS/2 devices, and that
  sizing a window by its border ends a clip. A device that is unplugged
  leaves raw input's list when its last user lets go of it.
- **14, WASAPI.** Shared mode, loopback, clocks, volumes, sessions, the
  meter. Exclusive mode is refused; every stream plays on the output the
  user chose, whichever device it was opened on; a program's volume is
  kept even if it asks for that not to be; OnSessionDisconnected and the
  duck notifications are never sent. UnregisterSessionNotification waits at
  most 2 s for a callback in progress, where Windows has no limit. Not
  measured: whether taking back a volume callback waits, and the apartment
  of volume and device callbacks. The last 40 frames written to a RATEADJUST
  stream stay in its resampler until more is written.
- **15, winmm.** Timers, waveOut, PlaySound, mmio, joysticks and Beep.
  There are no devices for recording, MIDI, mixers and MCI. Not there:
  ADPCM, A-law and mu-law sounds, a few MCI error texts, the export without
  a name (number 2). Next to a timer event whose callback takes longer than
  its period the other events come late here, where Windows holds them back
  until that one is killed. A sound of 2 MiB or more given with SND_MEMORY
  and SND_ASYNC must stay in memory until it has ended, as there.
- **16, DirectSound.** Buffers, notifications and 3D, mixed in the DLL. No
  effects, no recording, no DSSCL_WRITEPRIMARY. After SetFrequency the two
  cursors stay 30 ms apart, where Windows keeps their distance in bytes. Of a
  buffer with more than 8 channels the first 8 are heard.
- **17 and 18, XAudio2.** 504 scenes give the same samples as Windows bit
  for bit; versions 2.9, 2.8 and 2.7 with X3DAudio, the meter and a reverb.
  From 9 channels up the last bit may differ, and a NaN in a float buffer
  becomes 0. The reverb's and the limiter's sound is OpOS's own; there is no
  xWMA; ADPCM in 2.7 plays with the standard coefficients. SetEffectParameters
  from another thread during a pass acts at once (Windows: in the next pass);
  engine calls from a SetParameters that comes at once are refused (Windows:
  S_OK); 2.7's rates outside 1000 to 200000 Hz are clamped.
- **19, volume in the desktop.** A speaker with a volume panel in the dock,
  the volume and mute keys with a level on the screen, Settings' Sound page.
- **20, system sounds.** OpOS's own six, for MessageBeep, message boxes and
  notifications; Settings turns them off. Not measured on Windows, as
  nothing may sound there: MessageBeep's results, and which sound a box
  without an icon makes.
- **21, ordinary programs and the exit tests.** Four programs with nothing of
  OpOS in them (`audio/tests/apps`), silent when Windows runs them for
  comparison: Meteors, an arcade game (gdi32, XInput or the keyboard,
  XAudio2); Listen, a WAV player on WASAPI; Jukebox, one on waveOut; and
  Mixdesk, a DirectSound mixer. Meteors is started from the launcher and
  played by a scripted pad, and its music and effects are found in the
  recording; its level follows the volume keys, the panel and the Sound
  page. One program on each API plays on both controllers, bit for bit at
  the device's rate, a 44.1 kHz tone within its resampler's tolerance. Four
  streams play for two minutes while Orbits animates, and again with busy
  threads on every processor: every frame is explained, and every gap or
  repeat must be one the mixer counted. When the window in front closes,
  none may be in front afterwards; the long runs bring the next one up
  through the launcher.
- **A process that ends** waits for no lock of a thread it ended (`ntdll`;
  `exitheap.c`, `exitlock.c`, `exitpool.c`): one that needs such a critical
  section or SRW lock in its DLLs' process detach ends there with its exit
  code, the C runtime's detach passes over streams such a thread held, and
  the calls that wait for thread pool, timer queue and registered-wait
  callbacks return at once, all as on Windows. `WaitOnAddress`, condition
  variables, run-once and events wait for ever there, as on Windows too.
- **`menutrack`** differed from Windows in piece 1's full run and matched
  in the one above because Windows varies: where menus are animated it may
  draw a menu's owner-drawn items before it takes the first key, or not
  (the same program did both on one PC). The case now asks for no
  animation (TPM_NOANIMATION), where Windows never drew them first (59
  menus of 59 in a probe) and OpOS, which has no menu animation, does the
  same. What makes an animated menu do one or the other is only partly
  known: the time since the last menu counts.
  It also says "not compared" when someone uses the PC's mouse or keyboard
  while it runs, not only before (a mouse over a menu selects items); a
  difference in an undisturbed run still fails (both tried, in all four
  builds).
- **The folder for temporary files.** `TEMP` names `\Temp`, which the
  installer makes, and the kernel when it starts a program from a drive
  without it; kernel32 has GetTempFileNameW and A (`tempfile.c`).

### Review of Phase 7

Piece 22 went through the whole phase (`git diff e6578cb..54b6beb`): the
kernel, the shared pages and the mixer by hand; thirteen parts each by a
review agent (the HD Audio driver, the client and the sample mathematics,
WASAPI, winmm, DirectSound, XAudio2, COM, controllers on USB, XInput and
DirectInput, raw input, timers and threads, sockets and the store, the
desktop's sound and the test harness). Every finding was checked by reading
the code, wherever possible against Windows with a small C program, and fixed
with a test. The C programs with new cases ran on the system of 54b6beb too:
21 of them fail there, each in its new case, and none does now. Races that
need two threads at one instant have no test, and say so in their commits.

- **The machine.** A TLB shootdown not answered within a second was a panic
  ("TLB shootdown ... timed out", seen once in piece 13's first full run). No
  path was found that holds a lock the silent processor could wait for,
  neither by reading nor with an instrumented kernel through all self-tests
  and the desktop; a virtual processor that its host leaves without time
  looks the same, and was taken for the cause. (Phase 8 met it again and found
  one: a coloured print broke the console's lock open while the display's
  thread held it. Repaired, with `colored_print_waits_for_the_console`.) The
  limit is 10 s now, and the
  panic says where the silent processor is, asked with an NMI
  (`tlb_shootdown_waits_for_a_slow_cpu`). The clock's rate was the median of
  three short windows, and wrong by up to 2.9 times when a busy host held up
  two; now one good window is enough (`clock_calibration`). The kernel's
  command line was cut at 512 bytes, so a long list of tests ran only in
  part (8 KiB now).
- **The mixer.** On a machine kept busy by programs at priority 15 it did
  not get to its device in time and was given up, and every stream was
  lost; it starts at 16 now. With
  a card that fails it did not find the null card behind it. It woke twice
  a period. A position asked for during a RESET undid the reset. A mono
  stream was filtered twice, and each resampler built its own filter.
- **The HD Audio driver.** A jack's report found while a verb was under way
  woke nobody; a modem at the lowest address made the driver give the command
  rings up for the audio codec behind it too; jacks that cannot report were
  never asked.
- **WASAPI, winmm, DirectSound.** A stream's clock went back as its client
  started, and could divide by zero after a change of rate; a session's
  callbacks could not use COM in a program of STAs; a waveOut device whose
  mixer had died stayed silent, a loop after a loop that had not ended
  began in the wrong place, and PlaySound read an asynchronous sound's
  memory after the program freed it; DirectSound played buffers of more
  than 8 channels wrong and held up the mixing while it built one.
- **XAudio2 and COM.** An effect's SetParameters ran with the engine's lock
  held, so one that waited stopped every other call; a program that let go of
  XAudio2 as its DLLs do hung as it ended; an object could be freed while its
  interface was being unmarshaled; who entered the MTA as it ended lost what
  it registered.
- **Controllers.** An Xbox pad with a second interface (a keyboard, a disk)
  was no controller; a wireless pad's slot stayed taken; a mouse in one HID
  interface with a pad was dead; in DirectInput
  Acquire right after Unacquire could fail, a window procedure that
  acquired a device while another one was being acquired hung the program,
  a controller's relative axis kept only its last step, and a lost device
  set no event.
- **Raw input.** A clip stayed when nobody was in front any more; raw input
  that nobody took could cost a key's release, which then stayed down; a
  click did not bring an active window that was not in front there.
- **Timers and threads.** A pool wait's signal could go to its next setting;
  a timer due in the past fell behind by its periods; a timer outlived the
  thread its completion routine was for; any program could take the mixer's
  priority away. `kernel32` has SetErrorMode and the thread's error mode.
- **The tests.** Pieces built side by side let a check pass when what it
  needed was missing; that was left in, so a silent recording passed. A
  difference from Windows was forgiven when Windows could not be asked
  again, and a program that hung in OpOS passed if Windows had hung too.
  Both fail now, a gap is the host's fault only if the mixer's count says
  so, and a run that is killed takes its machines along.

The new fuzz targets ran for 600 s each (seed 220001: xusb 411.9 million
inputs, hda 176.3, gip 39.1, wav 8.8, hid 2.5) without a panic, a hang or
memory beyond a limit.

Left, each rare or with a reason:

- **The last reference to a thread** dropped in the timer interrupt, or
  with interrupts off as a mutex is released, would free its stack there.
  Both need the thread to be gone from every list at that instant; seen by
  reading, never in a run.
- **A clip whose program hides its last window** ends in OpOS by what
  Windows does whenever another thread comes in front; `clipcur.c`'s new
  part for it has not been compared yet, as the PC was in use each time.
- **Periods missed on an overloaded PC** while the mixing thread was held up
  count as OpOS's own. In 7 of 8 such standstills that were logged (7 to 33
  ms) that processor switched no thread and took no interrupt, so the host
  had stopped it; a mixer that is too slow would look the same. Of 50 passes
  with such misses and no interrupt counted as late, in eight desktop runs,
  26 had one 0.7 to 5 ms late and a mixer done 5.5 to 9.8 ms after it:
  together more than a period, neither alone.
- **A gap at a stream's very start**, seen once in `mixer/harm` and not
  explained: the third period (frame 960) was not mixed in time, 480 frames of
  silence were heard and the stream went on where it was. The mixer counted
  it as its own and no interrupt as late. One that is up to half a period
  late is not counted, but that explains misses on an overloaded PC (above),
  not one at a stream's start on a PC that is not.
- **A joystick capture** that ends as another begins has no test that shows
  the race; read and fixed.
- **OpOS's own DLLs stay loaded** once a program has loaded them, whatever it
  frees; Windows unloads those that nothing needs any more. What they would
  have to give back then (the controllers' device, ole32's TLS slot) was found
  missing and left, as it never happens.
- **A wrong sample right after a gap** is not told from the gap.
- **The driver's recordings** pass if each kind of sound was heard cleanly
  once; another playing with the marks of a stalled host is only noted, as
  failing it would make a busy PC fail the step.
- **WM_APPCOMMAND** from media keys and mouse buttons 4 and 5 is not made.
- **A click that RIDEV_NOLEGACY keeps back** does not count as the last
  input for SetForegroundWindow, so a program clicked before it may still
  come in front of the game. What Windows does with a real mouse is not
  measured.
- **A mouse or keyboard plugged in or out** at the very moment a program
  registers with RIDEV_DEVNOTIFY can be announced twice, or after it has
  gone.
- **A signal taken just before its pool wait is stopped** and not set again
  is lost (above, 3).

### Phase 8

Twenty-six of the 27 pieces in [docs/ROADMAP.md](docs/ROADMAP.md#phase-8-gpu)
are done, the review of the phase (below) among them. **Nothing of it has run
on the chip**: piece 27, the first start on the PC, waits until OpOS is
finished, as its owner decided. The full `cargo xtask test` passed in one go on
2026-12-24, after the review, in 23 minutes on a quiet PC: 195 kernel tests, 68
of the GPU's (twice: the second time also over the model of an Xe-LP chip), 37
sound scenarios, and 1,102 builds of Windows programs that match Windows.

- **The GPU in the kernel** (piece 2): a program opens `\Device\Gpu`, makes
  memory it shares by handle, binds it at addresses of its device, and has
  jobs run in order on up to 64 queues, each held back until the fences it
  waits for are reached. A job that faults, or runs for two seconds, costs
  its own device alone; a program that does this three times in a minute
  opens no more. Tested over the test engine (28 kernel tests) and by
  `w32gpu.exe`: every code with its errors, kills in every state of a job, 64
  queues in random graphs, 100,000 random calls on four threads.
  `gpu_submit`: about 25 us under TCG on a busy host.
- **The graphics layer** (piece 4): devices, memory, textures, heaps,
  pipelines, lists, queues, fences and chains; every rule's message is broken
  by a test. Its suite of 25 runs on the host and in OpOS.
- **The shader form** (piece 5) with its checker, text form and interpreter,
  **textures** (piece 7: 200 sampling cases against WARP) and **the
  rasterizer** (piece 8: a million random triangles equal an exact reference;
  8,000 hostile draws between pages nobody may touch).
- **Memory for devices** (piece 3): large BARs, parts of BARs mapped and given
  back, interrupts on a chosen processor, cache kinds in programs' mappings.
- **The shader passes** (piece 6) fold, forward and sweep a shader before either
  compiler sees it, and keep the interpreter's bits: 9.9% fewer instructions in
  the test scenes' shaders, 10.7% in the compositor's.
- **The x86-64 shader compiler** (piece 9): random exact shaders give the
  interpreter's bits, the inexact operations stay within the specification's
  error. On one thread 32 times the interpreter over the scenes' 84 shaders
  (i7-14700K, about half busy); two are below ten times, `c_atomics` (2.5) and
  `c_addresses` (9).
- **The software GPU** (piece 10) runs every command of the layer, and **74
  scenes** (piece 11) match WARP within their tolerance on the host and in
  OpOS, seven of them also without AVX2 and FMA. `cargo xtask warp` draws them
  on Windows and checks that 2,193 wrong pictures are noticed.
- **The compositor on every processor** (piece 12): the same pixels with 1 to
  28 threads. **Every animation of the desktop runs at 60 a second in QEMU**
  (`cargo xtask frames`, 2026-12-24, others using 3 to 10% of the PC): in the
  middle run none of the 21 tests missed a tick, with 8 processors (5 runs;
  one tick missed in all of them together) and with 4 (3 runs; none).
  Composing a frame takes 0.5 to 5.0 ms on average with 8 processors and 0.5
  to 7.9 with 4. Before the piece, measured on a busier PC with 8, the
  launcher took 26.8 ms and missed 4 ticks, a program's window 25.2 and 6.
- **The screen** (piece 14): virtio-gpu takes any size from 640x480 to
  7680x4320, presents from memory, and the console comes back after a panic
  or a killed owner.
- **Xe-LP's instructions** (piece 16): 85,397 forms, 95,536 immediates and
  100,000 instructions near a form are the same as Intel's own assembler
  makes and reads them (`cargo xtask xe-check`, where the host has Intel's
  driver); 1,464 of its answers are kept for the tests.
- **The GPU renderer** (piece 13) draws the desktop through the graphics
  layer: all 128 reference pictures on the software adapter in QEMU, and a
  device lost in the middle of an animation leaves the CPU renderer drawing.
  It is chosen where there is a real GPU, so not yet by itself. On the
  software adapter in QEMU, on a busy PC, a full frame of 1280x800 takes about
  25 ms and moving glass 170.
- **Windows that present pictures** (piece 15): a program gives its window
  whole pictures, the desktop shows each when it is ready and none changes
  while it is read (some 2,200 hashed before and after, with either renderer);
  a picture that is never ready, or a program that hangs or dies, leaves the
  last one and a desktop that answers.
- **Starting from a USB stick** (piece 22): the ISO starts as a stick, installs
  from it, and the desktop runs from both, in QEMU. The probe stick (`cargo
  xtask probe stick`) mounts nothing and writes to no disk: it shows the PCI
  list and 408 registers of Xe-LP, a page a key, each with a QR code, and
  `cargo xtask probe FILE...` makes a recording of the pictures. No real PC,
  chip, camera or phone has been tried.
- **Changing the screen's size** (piece 23): from the host, from Settings' new
  Display page, from a program and at the start from the registry. Changed
  fifty times with windows open, the picture equals one drawn from new.
- **Xe-LP's compiler** (piece 17): the scenes' shaders at 8 and 16 lanes and
  random ones give the interpreter's results in an executor of its tests. Of
  4,481 dependency marks taken out one at a time the runs need 4,350, and its
  checker refuses the code without any of those. Shaders with 64-bit floats
  are refused.
- **The model of Xe-LP's engine** (piece 19), written from Intel's manuals
  alone: tables, contexts, preemption, faults, resets, the display and the
  commands with their rules; 9.6 million fuzzed inputs without a panic.
- **Xe-LP's state and commands** (piece 18) and **the simulator** (piece 24),
  written apart from each other from the same manuals: the simulator draws 73
  of the 74 scenes from the batch's bytes and the compiled shaders alone, as
  the software GPU does; the 74th needs 64-bit floats and is refused.
- **Programs and the exit tests** (piece 25): 1,000 cubes, 16,384 particles and
  a window sized while it draws show in OpOS what the build host draws, to the
  bit; one that hangs is ended through Task Manager while the others go on; two
  draw for two minutes while 58 windows open and close, and none of 1,431
  pictures changed while it was read. QEMU without acceleration shows about
  half a picture of the cubes a second; a real processor was not measured.
- **Xe-LP's kernel driver** (piece 20): with a documented chip (Rocket Lake's
  UHD 730, 750, P750 and their kind) it adds an adapter; a relative (UHD 770)
  needs `opos.gpu=try`. The kernel's twelve tests of an engine pass over it on
  the model of the chip, which finds no rule of the manual broken. It has never
  run on a chip. What only the chip can settle is a table in ARCHITECTURE.md,
  "Intel Xe-LP".
- **Xe-LP's screen** (piece 21): programs' pictures are flipped to instead of
  copied, frames follow the vertical blank, and the cursor has a plane where
  the firmware left it room. The display's own tests pass on the model's
  screen, and what it shows is right pixel by pixel. It has never run on a chip
  either; there is one mode, the firmware's, and no EDID over HDMI.

Known gaps:

- `GetMonitorInfo`, `EnumDisplayMonitors` and `MonitorFrom*` do not exist;
  CreateWindow does not maximize for WS_MAXIMIZE; CB_GETLBTEXT to another
  process brings no text back. The firmware's framebuffer has only the size it
  set.
- Chains on child windows are refused; pictures in formats 24 and 10 are taken
  but not shown.
- How ties break (samples exactly on texel borders and the like) is not
  compared with WARP; the scenes keep off them.
- Alpha to coverage does not dither as WARP does; there is no coarse depth
  buffer; a shader that never ends on the software GPU is not stopped.
- The virtio-gpu console once unflushed for over 5 s (Phase 5 piece 15) was
  not seen again in 673 tries. Two causes are closed (a lost interrupt, rows
  lost when a flush failed), its own was never observed; a console later than
  1.5 s now says so in the log.
- Seen once each, cause not proven: an NVMe command that timed out while nine
  test steps ran at once; an assertion of QEMU 11.1 (`cputlb.c:2567`).

### Review of Phase 8

Piece 26 went through the whole phase (`git diff 3b89c37..637a043`, about
128,000 lines): the kernel's GPU and the drivers by hand, six parts each by a
review agent (the start, the probe and the Windows side; the desktop; the
graphics layer; shaders and textures; Xe-LP's compiler and state; Xe-LP's
checkers), who read the Intel parts against the manuals once more and had
written neither side. 60 faults in the code and 29 holes in the tests and
checkers came out of it; what follows is repaired, each in a commit of its own
with a test or a stricter checker that fails without it (two of the harness's
own checks have none), and the rest is listed below.

**Nothing of Xe-LP has run on the chip when the phase ends.** Piece 27, the
first start on the PC, waits until OpOS is finished: the owner's decision.

- **The stick and the probe.** A USB controller that reads as all ones made the
  kernel read past its registers and panic. A probe stick whose boot words
  could not be read, or were too long or in UTF-16, started OpOS as usual,
  without a word and with the PC's disks open: now the start stops, and `probe
  stick` takes no ISO that does not know the rule. The probe sized the BARs of
  every PCI function, which writes to them; now only those of the chip and,
  after its first page, of the USB controllers.
- **The compositor.** One window with a huge picture made it copy all of it at
  every frame (0.7 s for 16384 x 16384), and running out of memory for one
  picture gave the whole renderer up. Any program could turn on the tests'
  hashing of pictures by making an event. A window that hung over the
  screen's edge stayed cut off when the screen grew. A window near the end of
  the coordinates covered the desktop. The shell started a thread for each
  change of the work area.
- **The graphics layer.** A stencil view of a format without stencil was
  accepted; a right barrier after writes through a heap was refused, and a
  missing one after reads by the depth test or a root view accepted; events
  that waited for a fence of a lost device were never set; heaps copied from
  another device's; a list that had run out of memory did not try again.
- **Shaders.** The JIT forgot which way denormals count when no lane made a
  texture write, and computed wrongly from there on. A valid shader at the
  limits made the optimizer ask for 8 GiB. Constants were folded as the
  calling thread rounds, not as shaders do.
- **The driver of Xe-LP.** Binding tables had entries of 32 bits where the chip
  reads 16: no draw would have found its textures, and the simulator read them
  the same wrong way. A thread's last products stayed in the accumulator for
  the next program. An engine that no longer starts could still write to
  memory that had been given to somebody else. Also: the depth at a sample in
  shaders that run once a pixel; views chosen by lanes, where two threads run as
  a pair; sizes asked for at different mips; memory across a multiple of 4 GiB;
  a queue let go of with its last job still waiting; an indirect vertex buffer
  of no bytes; Min and Max of -0 and +0, which gave the other zero; and a dead
  engine that was looked at without a pause.
- **The Windows side.** While a program had borrowed another screen size, the
  registry's was said to be the borrowed one; a loan of a size that is gone
  brought something back; `CDS_VIDEOPARAMETERS` and a turned screen changed
  the mode.
- **The checkers.** The model of the engine did not ask for a context's valid
  bit, ran lists on an engine that was not set up, and let flushes, modes, the
  URB and watermarks pass that the manual forbids; the simulator had caches
  that were too kind, too little scratch memory and no guard band to miss, and
  took -0 for +0; its addresses and sizes were never fuzzed. In the harness a
  check counted as made when its name stood in any comment, and the compositor
  kept what its checks had found to itself when the desktop ended early. With
  the checkers stricter the driver was right in each place but one: the two
  zeros above.

**System calls cost what they did.** Counted in guest instructions (QEMU's
`-icount`, one CPU, twice each), the kernel before the phase and the one after
the review give the same: 412 ns for a system call and back, 1.9 us for a token
handed on, 1.6 us for a wake-up on the same CPU.

Left, each with its reason:

- **One tick when a window opens**: on a quiet PC every animation of `cargo
  xtask frames` runs at 60 frames a second, but for `theme/open` with 8
  processors, which missed one of its ticks in three runs of five (the test
  allows one); with 4 processors it missed none.
- **A busy PC looks like a fault to some tests.** With other programs at work
  the review's three full runs failed, each elsewhere, and so did three of the
  37 sound scenarios (`long/hogs`, `long/four`, `record/ich9-44100`). On a quiet
  PC all of it passes. Two tests looked too early on any PC and now wait: for
  the memory of a program whose window is still closing, and for the shell to
  paint the sound panel.
- **To ask the chip**, as the manual contradicts itself or says nothing: the
  table in ARCHITECTURE.md, "Intel Xe-LP". With it the depth bias of D16: the
  manual's unit is 1/65535, WARP's and the software GPU's 1/65536. They part
  by half a step only near a bias of 32768.
- **The simulator filters, rasterizes and tests depth with the software GPU's
  own code**, so a fault of that code shows in neither. Its tests against WARP
  are what guards it.
- **Rules the checkers do not ask for yet**, each looked at in the driver and
  kept there: the URB's room as a whole; the tile cache and what a batch's
  last flush holds; a fence before a thread's end; constants again after their
  room was dealt out; the limits of compute's constants and threads; the signal
  mode of MI_SEMAPHORE_WAIT.
- **Xe-LP's driver, rare:** volumes 2048 wide (the manual: 2047); a border on
  Rg32Float; an anisotropic filter on a volume; gather on a cube of signed
  integers; one device can name 16,384 border colours in its life. Direct3D
  allows all of them and the chip's answer is not known.
- **The kernel, rare:** the last user of a chain may free it under the window
  manager's lock (a delay, not a fault); memory in more pieces than
  virtio-gpu's queue is refused as `NO_MEMORY`; a device at its limit of 2^18
  bindings cannot replace one; a chip without a free interrupt vector keeps its
  thread.
- **ChangeDisplaySettings:** `CDS_NORESET` alone changes the mode at once, and
  a refresh rate the screen has not is refused; Windows was not asked, as that
  would have changed the PC's screen.
- **The CPU renderer draws a very wide scaled picture whole**, where the GPU
  renderer now takes what shows.
- **A shader at the limits is compiled in a time that grows with its square**
  (seconds, not for ever). One written by hand with parts that contain
  themselves cannot be written out as text; none that was read has any.

Ten campaigns of fuzzing ran for 600 s each without a panic: `blocks` 892
million inputs, `edid` 440, `xe-batch` 360, `xe-isa` 329, `shader` 44. Random
shaders beyond the usual ones: 5.6 million through the JIT, 300,000 through the
passes, 80,000 through Xe's compiler, 60,000 of them in the
simulator too.

### Phase 9 (running)

* **Game Mode** (piece 5): a program whose chain covers the screen in front is a
  game (Settings has a switch and a list: always or never). Busy threads of
  background programs then run at priorities 1 to 3, with a slice at least
  offered after 0.1 s; sound, the desktop and Task Manager stay above; the game
  itself gains no priority. GPU queues go by game, class and level. An opaque
  picture of the screen's size goes to the screen without composing, and
  anything above it brings composing back in the same frame. Chains work in
  child windows. `gamemode.dll` answers as Windows does in the compared
  program. *Limits:* the gain was measured in QEMU on a busy PC only (late
  pictures beside programs that use every processor: 40 of 330 without, 2 of
  360 with it), not on real hardware; pictures in formats 24 and 10 are not
  shown, and a picture of another size than the screen's is composed; one
  `PLACES` call over very many chains has no limit, only each hold of the
  windows' lock.
* **Shaders** (pieces 2 to 4 and 8): Direct3D 9's, 10's, 11's and 12's bytecode
  becomes our form and is compared with Microsoft's software renderers; wave
  operations, 64-bit atomics, barycentrics, the stencil reference and
  `InputAt` run interpreted and compiled. An endless shader on the software
  GPU ends after about two seconds and its device is lost; others draw on.
  *Limits:* small triangles are drawn 1 to 4% slower than before; Xe-LP's
  compiler refuses the new words.
* **HLSL** (pieces 21 and 22): `opos-hlsl` reads HLSL up to model 5.1 and writes
  bytecode, and `d3dcompiler_47.dll` compiles, reflects, strips and lists it.
  Its shaders give what fxc's give on WARP; layouts, messages and reflection
  are compared with fxc's. *Limits:* 44 of 812 measured snippets differ from fxc
  a little, mostly after syntax errors; structures with textures are refused in
  models 4.x; minimum precision counts in signatures only; no level 9 parts, no
  debug information, no linking and no libraries.
* **DXGI** (piece 13): factories, adapters, outputs and modes, swap chains of
  all four kinds, latency, resizing, full screen and Alt+Enter; a mod's own
  `dxgi.dll` that loads the system's works. *Limits:* with Direct3D 11 only so
  far (19); frame statistics wait for piece 23; no stereo, 16 samples, sizes
  above 16384, composition chains or `DuplicateOutput`; full screen was never
  held against Windows, for the tests do not switch the PC's screen.
* **Direct3D 11** (pieces 9, 12, 14 and 15): device, objects and contexts,
  immediate and deferred, on the software GPU. 28 programs, 216 pictures and
  every answer to a description agree with WARP, on Windows and in OpOS.
  *Limits:* geometry, hull and domain shaders and stream output are kept as
  state but draw nothing (pieces 10 and 11); no fences, shared resources or
  `SetResourceMinLOD` (piece 20); two of a list's writes to the same bytes,
  with a copy by the GPU between them, may come in the wrong order.
* **What games ask of Windows** (piece 6): monitors and full-screen windows,
  Alt+Tab, locks of files, jobs, change notifications, tokens and access lists,
  certificates, `winhttp` and `wininet` over HTTP, the C runtimes' rest, gdi32's
  paths and transforms, and small DLLs that games name in their import tables.
  *Limits:* HTTPS is refused, never sent in the open, and so are FTP, web
  sockets and compressed answers; the system's certificate stores are empty and
  nothing is called trusted; no global hooks, no layered windows drawn, a
  program's own cursor is not shown; no `PrintDlg` printing, enhanced metafiles,
  minidumps or lists of devices; `comctl32` has no controls; tokens live in
  `advapi32`, so ntdll's calls for them are missing; threads' affinity is kept
  and not followed.
* **The ground** (piece 7): the tables of DXGI and Direct3D 9 to 12, checked
  against the SDK's headers. Direct3D 9, 10 and 12 refuse until their pieces are
  in.
* **Who waits too long** (found by piece 5's tests): a boosted thread behind a
  more important one goes to another processor, and who waited 10 ms for a
  kernel mutex and comes next is handed it. Before, either could wait without
  end. The way of a wake-up costs 27 instructions more where no processor is free
  (measured with one processor).

### Phase 6's leftovers

What the review above listed instead of fixing, fixed on 2026-12-23. Each
has a test that failed on the code before, unless it says otherwise.

- **SO_RCVBUF on a UDP socket** reaches the stack: each socket has its own
  receive buffer, with the rule measured on Windows (a datagram is taken
  whole while what is held is less than the buffer, or nothing; the
  receives already waiting do not count), 4 MiB at most, and the process
  is charged what the queue may take. FIONREAD says at most SO_RCVBUF
  (`sockudp.c`, `opos-net`, `net_udp_buffer_charge`).
- **WSARecvMsg's MSG_TRUNC** for a datagram that comes while the call is
  pending: the kernel writes the WSAMSG's flags and control length with
  the datagram, before the completion is reported (`sockmsx.c`,
  `w32afd.exe`'s hostile pointers).
- **A replayed catalogue** is refused. A catalogue carries its
  repository's name and a serial number under its signature, and the
  system remembers the last one accepted (serial, SHA-512, name) for each
  repository location the user set, which nothing a server sends can
  change. A lower serial, another catalogue with the same serial and
  another repository's catalogue are refused; so is every catalogue of a
  repository whose memory is damaged (`opos-pkg`, and `oppkg` in the store
  scenes). The first catalogue from a location is taken as it comes, and a
  server that keeps serving the last one is not noticed: catalogues do not
  expire.
- **The store's window** already installed on a worker thread; recovery and
  loading the catalogue still ran on its own, before the window was even
  shown. They are on the worker now, and the window closes at once while
  it loads (the scene `store-loading`, with a server that never finishes its answer).
- **Updating or removing an app that runs** was refused, but with an
  unclear message and with the unpacked files left until the next
  operation. It now says that the app is running, and an operation that
  fails cleans up at once.
- **The network drivers.** virtio-net takes no more buffers for a frame
  than the longest needs. A device that finishes no frame in 30 looks a
  second apart (looks, not time: a paused machine is one look), that asks
  for a reset or that is gone from the bus is marked dead: link down,
  frames refused, senders woken, out of use until the next boot. A new
  speed of a link that stays up is reported. virtio's configuration is
  read 100 times at most while it changes. Of two senders waiting for a
  transmit buffer the first to leave turned the interrupt off for both
  (in both drivers, not only in the test hook). The e1000e's fixed
  throttling and the adaptive one share the ring's lock now (no test: the
  race cannot be forced). Not tested: the e1000e gone from the bus, a
  probe whose configuration never holds still, and the whole 30 s.
- **A new adapter's registry key** takes the first free number.
- **Seen on the way and left:** when a WSARecv or WSARecvFrom goes pending,
  Windows sets its flags to 0 at once, and it takes MSG_PARTIAL as input on
  UDP; OpOS does neither. When the call fails, WSAGetOverlappedResult's
  flags are left alone on Windows and set to 0 in OpOS. A TCP socket with a
  small SO_RCVBUF is charged that, not the 64 KiB the stack keeps for it.
- **`dnsgai` run alone** differed because the harness started it before
  DHCP had an address: getaddrinfo(localhost, AI_ADDRCONFIG) is then 11004,
  on Windows too (measured with its address lists emptied inside the probe).
  The C programs now start when both adapters have their leases. OpOS's rule
  was wrong beside that: with a family named, Windows answers localhost and
  the computer's own name whatever addresses it has, and gives 11001 for
  other names (measured for IPv6 only); OpOS gave 11004 for all of them.
  Left: Windows does not find `x.localhost` (11001), OpOS answers it.
- **Piece 5's 10% on loopback TCP** is no cost of the sockets: both kernels
  execute the same instructions, and padding before the code alone moves
  either by as much (Measurements).

### Review of Phase 5

A correctness review went through all of Phase 5 (`git diff
17c410c..d43004c`, 24 commits, about 123,000 lines): the kernel's window
manager and GUI system calls by hand, and the drivers, the compositor
with opos-gfx, the theme, the shell and opos-font, user32 and its
controls, gdi32, comdlg32 with the console, the Terminal, opsh, psapi and
the apps, and the harness each by a review agent; the image decoders were
fuzzed with a generator of our own (33.6 million decodes of each
format). Every finding was checked by reading
the code and, wherever one could be made, by a test that failed first,
with Windows's behaviour measured on the host by small C programs. 28
faults were fixed, in 21 commits (9b07410 to ffdc2bf):

- **Between processes.** WM_GETTEXT sent to another process with a huge
  buffer size overran the receiver's heap, and WM_CREATE/WM_NCCREATE made
  it read a CREATESTRUCT at the sender's address (both now fail as on
  Windows: 0, last error 0); DispatchMessage called any posted
  WM_TIMER's lParam (Windows only calls a live timer's procedure); a
  dialog's DWLP_DLGPROC could be read and replaced from another process;
  any thread could free any window.
- **The window manager.** An owner loop made by GWLP_HWNDPARENT hung the
  kernel in GetAncestor; window trees nested without limit and overflowed
  the kernel stack when invalidated (now 50 deep, as Windows); thread
  timers without limit, whose ids running out looped for ever (now 10000,
  ERROR_NO_MORE_USER_HANDLES); surfaces were unmapped with the window
  manager's spin lock held, a TLB shootdown that a processor waiting for
  the lock could never answer; a program's update and clip areas of up
  to 4096 rectangles were built in cubic time (70 s for a grid on the
  host); 4 bytes of kernel stack went to the Terminal with each console
  snapshot.
- **Drivers.** A USB HID report descriptor with offsets past 2^32 bits
  panicked the xHCI interrupt path, and one with a Report Count of
  2^32 - 1 walked it field by field.
- **gdi32.** GetDIBits, SetDIBits and SetDIBitsToDevice with a start
  line wrote and read past a buffer holding only the band; StretchDIBits
  read outside the DIB when stretching a rectangle that went past it;
  coordinates near the ends of the 32-bit range wrapped into the bitmap;
  objects deleted while selected were never freed and could fill the
  handle table.
- **Controls and dialogs.** A list box caret left past the end panicked on
  Space; the edit control panicked when its parent changed the text in
  EN_MAXTEXT; FindText freed its state twice when a hook destroyed the
  dialog in WM_INITDIALOG; a TAB near column 32767 of the widest console
  overflowed, and SetConsoleScreenBufferSize took a width of 32767
  (Windows refuses it).
- **Desktop.** A scaled layer with an empty image panicked the
  compositor; a huge window (Windows allows popups of 65535 pixels a
  side) made it allocate an image of its whole size; the shell measured
  a long toast in quadratic time; hostile fonts overflowed (a descender
  of -32768), fanned out (composites of composites) and stalled the
  hinter (glyphs of thousands of edges); a JPEG with both JFIF and Adobe
  "no transform" segments decoded as RGB where Windows decodes YCbCr; PNG
  sizes overflowed with the decoder's limits raised to their largest.

The C tests that varied with the host were settled: `cputimes` runs its
loops for processor time, not wall time; `registry` no longer depends on
two things the host's Windows changed in build 26300.10251; `menudata`
waits a frame after showing its window; `msgqueue`'s timers are taken
before they are printed; `gdiobj` accepts both of Windows's answers for a
bitmap deleted while selected; `dlgcreate`, `insend`, `wndtopmost` and
`msgqueue` say when the host made a run that cannot be compared (the last
input from the keyboard, Caps Lock, a window left in place, a timer
expired late), and `msgbox` keeps MessageBox's own last error. `clipbrd`
already says so when something else uses the host's clipboard; neither
it nor `ctlscroll`'s MinGW builds nor `insend`'s extra WM_NCHITTEST
differed in the review's runs. The list box's caret now moves to the new
last item when the last goes, as on Windows, so the `taskmgr-ended`
reference image shows its outline on `taskmgr.exe`. Two open questions
stay open: the virtio-gpu console that stayed unflushed for over 5 s once
in piece 15 did not come back in the review's runs (the harness still
dumps the threads if it does), and exact user and kernel time accounting
stays as it is (two `rdtsc` a system call, +17% on a quiet host's round
trip); the host was busy throughout the review, so it was not measured
again.

Found and not fixed (verified by reading the code; none is in the
phase's exit criteria):

- Kernel: SendInput keeps at most 1024 records; a region from a program
  is cut to 4096 rectangles. (The rest of the kernel's findings and all
  of the drivers' were fixed in Phase 6's piece 10e, with a test that
  failed first wherever QEMU can show the fault: see the kernel
  self-tests and `msgwake.c`, `duphandle.c`.)
- user32 and gdi32: fixed in Phase 6's piece 10a, each with a C program
  that failed first and matches Windows: the menu name RegisterClass
  kept (now copied, given back in each caller's kind: `wndclass`);
  `wsprintf`'s widths and precisions (32-bit, wrapping; a number cut at
  the limit stays backwards; the `0` flag on strings and with a
  precision: `wsprint`); an icon's and a resource bitmap's biClrUsed
  table (`ctlstatic`); EM_REPLACESEL past the limit (`ctledit`);
  LB_SETCOUNT's 40 bytes an item (a count and the selection now: none
  for one, a bit an item for several; `ctlbounds` with a hundred
  million); superclassed combo boxes and scroll bars (`ctlsuper`);
  WM_SETTINGCHANGE's string between processes and kinds, and that it
  cannot be posted (`msgsetting`; Settings now sends it); GetDIBits
  with a BITMAPCOREHEADER (`gdiblt`); the stock 1x1 bitmap held by one
  DC (`gdiobj`); huge coordinates (lines walk only what the clip shows,
  `gdidraw`); the fast copy on one surface (`gdisurface`); and the DIB
  pattern brush, which was right the other way round: Windows reads a
  16, 24 or 32-bit brush's biClrUsed colours as its first pixels
  (`gdiblt`). A forged WM_DESTROYCLIPBOARD frees the owner's handles on
  Windows too (measured: a copy read afterwards crashes), so OpOS keeps
  doing it (`clipbrd` records it).
- Found while building Phase 6's piece 10b and fixed there (the GUI
  test's light launcher failed first): the Win key alone's hot key gave
  the shell the last input, and the key-up that goes on to the
  foreground window took it back at once, so the launcher could not take
  the foreground while another program's window had it (the kernel's
  router now keeps the hot key's thread); and SetForegroundWindow on a
  window that was its thread's active one already did nothing even when
  another thread had the foreground (user32 now asks the kernel then).
  Left: after the foreground goes to another thread a thread can still
  hold a hidden window as its active one (how was not traced); and an
  accent change redraws every window of a program with RDW_ERASE and
  RDW_ALLCHILDREN, after which `winctl`'s etched line (a static of
  frame only, under a parent that does not clip its children) was once
  missing; a change of the light or dark mode redraws only the child
  windows whose frames have the theme's colours, so it does not.
- The console and the apps: Notepad's abort on huge files. (Fixed in
  Phase 6's piece 10c, each with a test that failed first: the
  rectangles Read/WriteConsoleOutput accept, now Windows's rules from
  1082 measured cases (`conscroll`); the alternate screen, now resized
  with the window, the main screen kept aside too (`opos-console` host
  test); the Terminal's snapshot of very wide buffers, which held one row
  of a buffer 32766 wide and now only the columns shown (host test);
  GetDriveTypeW of subpaths, now any folder or file ending in a
  separator, with the last error Windows leaves (`fileattrs`); and
  K32GetProcessImageFileName with a small buffer, now failing without
  writing (`procinfo`).)
  (The File Manager's cut, which copied and deleted on any error, moves
  with MoveFileEx since piece 10e and copies only to another drive.
  comdlg32's findings, `lstrcpyn` reading past n and the orders of
  comdlg32's errors, FindText's FR_DIALOGTERM and GetFileTitleW, were
  fixed in Phase 6's piece 10d, each compared with Windows.)
- Found while building Phase 6's piece 6 and fixed there (the desktop
  test's files scene failed now and then inside the full suite: the
  double click on `canyon.jpg` came out as two clicks, the Image Viewer
  did not open): user32 gave a window holding the mouse capture no
  double clicks. A list box takes the capture on a button down and lets
  it go on the up; when a double click's four changes are queued before
  it has handled the first, the second down is the capture's, and user32
  handed it over as WM_LBUTTONDOWN without looking for a double click.
  Found by logging each button message the File Manager took and each
  double-click decision in user32 (all four 1-4 ms apart, the same window
  and point; no decision made for the second down); now the capture's
  window gets WM_LBUTTONDBLCLK by its class as any other (`insend.c`
  takes the capture and double-clicks: OpOS failed it first). **Not yet
  compared with Windows:** `insend` was NOT COMPARED in the full suite
  and in eight runs alone over half an hour (someone was using the
  host's mouse and keyboard, once Caps Lock was on), and Windows's
  behaviour was not checked another way (only real input makes double
  clicks, so a probe needs the same idle desktop). The next run of
  `insend` on an idle host settles it.

### Review of Phase 4

A correctness review went through all Phase 4 code: the kernel by hand,
and the hive reader, the C runtimes, ntdll (loader, heap, locks), advapi32
and kernel32 each by a review agent. Every finding was checked by reading
the code and, wherever possible, by a test that failed first, with Windows
behaviour measured on the host. A follow-up then fixed everything else the
review found and could confirm. Among the fixes:

- **Untrusted input.** A damaged hive file could make the reader allocate
  a value's claimed size (1 GB from a 300 KB file). The heap could crash
  freeing the last block of a segment that was used up exactly, and a
  huge resize wrapped around and "succeeded".
- **Loader.** A failed `LoadLibrary` left the DLL loaded and findable; it
  is now undone entirely, and `FreeLibrary` unloads at the last reference.
  DLLs reached only through export forwarders never got `DllMain`. DLLs
  loaded later, or from another `DllMain`, got no static TLS block in
  threads that already existed. Export names over 512 bytes broke lookups.
  `LoadLibraryEx` ignored its flags.
- **kernel32.** `WIN32_FIND_DATA` had the wrong size, so `FindFirstFile`
  wrote 8 bytes past the caller's structure, and DOS wildcards such as
  `*.*` were not translated. ANSI functions given a NULL name crashed. A
  Japanese file name could open the NUL device. `ReadFile`/`WriteFile`
  refused an OVERLAPPED on a synchronous handle (SQLite relies on it).
  `TlsFree` after `TerminateThread` crashed. `ExitProcess` ran
  `DLL_PROCESS_DETACH` while other threads still ran. A child without
  STARTF_USESTDHANDLES got the console instead of its parent's standard
  handles. Sort keys put "abc" after "abcd".
- **C runtimes.** Text reads from pipes and consoles dropped the byte after
  a CR that ended a read. Two threads opening files at once could get the
  same FILE. `strtof` rounded twice. `ftell` after `ungetc` was wrong in two
  cases. `printf("%.3ls")` read wide strings past the precision.
- **Kernel.** `DUPLICATE_CLOSE_SOURCE` did not close the source when the
  call failed, and closed handles protected from closing. Seven ntdll
  exports had no kernel service. A pipe read into a bad buffer lost the
  bytes. Handle values with the two low tag bits set were refused.

Each fix has a regression test: a C program compared with Windows, a host
test, a kernel self-test or a shell test.

### Review of the work that finished Phase 4

A second review went through the work that finished Phase 4's open items
(exception dispatch and C++ exceptions, threads, APCs and the thread pool,
overlapped I/O and pipes, scanf, C99 math, locales, resources, shared
images and sections): the kernel by hand, the rest by review agents. Every
finding was checked against the code and, where Windows behaviour was in
question, measured on Windows with small probe programs. 51 findings were
fixed (two in part), each but two races with a test that failed before its fix (a C program compared
with Windows, a host test against the real Windows DLLs or a kernel
self-test); one was rejected (FreeLibraryWhenCallbackReturns already
unloads after the waiters wake, as on Windows). Among the fixes:

- **Kernel.** A thread woken out of a kernel mutex wait by an APC or a
  resume left a stale entry behind, so a later waiter could hang. An I/O
  request counted as done before its completion was written, so a
  synchronous caller could return while the kernel still wrote to its
  stack. A file could be truncated while mapped, and a section's size was
  settled outside the file's lock. A single-step trap kept the trap flag
  set in the handlers' context. A timer's completion routine was queued
  before the timer was signaled. A suspended thread timed out and took
  completion packets; termination did not resume it. A thread in
  WaitNamedPipe kept a closed pipe alive under its name. An error returned
  at once still queued a completion routine or packet.
- **Thread pool.** Closed objects left their cleanup group too early,
  closing a group's members did not wait for callbacks that had
  disassociated, cancelling waits left timers and waits armed, and the
  wait thread could swallow an auto-reset event's or a semaphore's signal.
- **Exceptions and C++.** Epilogues ending in an indirect jump were not
  recognised, the frame search stopped at a call through a null pointer,
  an invalid stack still reached the top-level filter, a bad unwind
  target raised the wrong status, `RtlCaptureStackBackTrace` was a stub,
  `hardware_concurrency()` was 0, `type_info::hash_code`, `name()` and
  RTTI on a bad object differed from vcruntime140, and a terminate handler
  that faulted escaped `terminate`.
- **C runtimes and resources.** scanf could write past the caller's buffer
  for a character with no narrow form; ctype, wide-to-narrow conversion,
  `%lc`, `%[` and collation details differed per runtime; a resource
  lookup could read past a module's memory, and an enumeration copied
  every name first (gigabytes for a crafted file); a data file named by
  path found a loaded module of the same base name.

What the review left open is in the Partial and Missing tables below.

### Independent reviews of Phase 3

**First review.** Three specialist reviewers attacked the Phase 3 code:
the disk drivers, the file system calls with the volume layer, and the disk
formats (GPT, OpFS, FAT). They raised 36 claims. A separate agent then
tried to disprove each one, and all 36 were confirmed. Every one is fixed
and has a regression test. The most serious:

- **Kernel panics from untrusted disks.** Any attached disk is read at
  boot. A crafted GPT (entry size up to 4 GiB), a FAT boot sector (a
  table smaller than its cluster count, sizes that wrap in 32 bits, zero
  clusters) or an OpFS image (a 32 GiB directory) made the kernel allocate
  memory sized by the disk, or index past a buffer, and halt. All on-disk
  structures are now bounded before they are used, with 64-bit
  arithmetic, and allocation failures become errors.
- **Kernel panics and hangs from user programs.**
  - Growing a FAT file to 4 GiB allocated 4 GiB of kernel memory at once.
  - The directory-pattern matcher was recursive: thousands of `*` overflowed
    the kernel stack, and some patterns ran for years.
  - Loading a 256 MiB program read the whole file into kernel memory.
  - A file could be released, with disk I/O, while a spinlock was held.

  Now:
  - growth checks for space first;
  - the matcher runs in O(pattern x name) steps without recursion;
  - programs are read section by section into their page templates;
  - objects are released only after locks are dropped.
- **DMA into freed memory.** A disk command that timed out returned its
  buffer to the caller while the device could still write to it. The
  device (AHCI port, NVMe or virtio controller) is now stopped before
  that, and the disk goes offline. Bus mastering is enabled only after a
  reset, MSI-X entries start masked, and devices limited to 32-bit DMA get
  bounce buffers.
- **Data loss and corruption.**
  - Renames on OpFS and FAT removed the old name before the new one was
    known to fit.
  - The OpFS journal superblock's fields and checksum were in different
    512-byte sectors, so a torn write made the volume unmountable.
  - Deleting one very large file needed a transaction bigger than the
    journal, after which every commit failed.
  - Retrying a failed commit could tear a committed transaction.
  - Each handle kept its own copy of the path, so delete-on-close could
    delete an unrelated file created after a rename.
  - Appends from two handles overwrote each other.
- **Windows semantics that were missing:**
  - share access (`STATUS_SHARING_VIOLATION`);
  - delete-pending shared by all handles (`STATUS_DELETE_PENDING`);
  - the DOS wildcards that `FindFirstFile` sends;
  - EFI system partitions without a drive letter, so programs cannot
    replace the boot files.

**How the fixes were made and checked.**
- **OpFS, journal and GPT.** An engineer agent fixed these in a separate
  worktree. A second agent reviewed that work adversarially and found three
  more real problems:
  - free counts that could pass their limits and lock the volume;
  - a write failing with NoSpace after it had changed data;
  - an unchecked orphan-list link reaching the superblock.

  The repair fixed those, plus two half-done-operation gaps and two related
  bugs it found itself (a looping orphan list deleting a live file, and a
  rename over a damaged entry deleting the root). Each new test was
  checked to fail against the previous code.
- **Volume layer, system calls, FAT and loader.** Three reviewers went over
  the fixes again and found 25 more problems (9 verified, 16 lower). Among
  them:
  - overwrite opens that ignored share access and the read-only attribute;
  - delete-on-close that skipped the root, read-only and non-empty checks;
  - FAT 8.3 aliases that got around the rule against renaming a directory
    with files open below it;
  - kernel buffers sized by user input taken from the kernel's reserve;
  - in-place FAT writes that walked the whole cluster chain each time.

  All 25 are fixed, with tests.
- **Final review.** Two more reviewers attacked the OpFS repair and the
  second-round fixes. A skeptic tried to refute each of their 12 findings
  and confirmed all 12. All are fixed, with tests:
  - a shrinking truncate zeroed live bytes before the new size committed,
    so a crash could leave zeros inside a file;
  - the allocator could hand out the backup superblock's block when its
    bitmap bit was damaged;
  - a read-only volume still wrote cached file data back on eviction;
  - a damaged entry whose kind byte lies let unlink delete a non-empty
    directory;
  - 8.3 aliases could make a FAT handle's stored path megabytes long;
  - FILE_DISPOSITION_ON_CLOSE with IGNORE_READONLY was lost at close;
  - listing a directory and reading attributes skipped their access checks;
  - an untrusted disk listing many FAT partitions could fill memory with
    allocation tables;
  - an OpFS rename could replace a directory;
  - the directory-rename check copied every open file's path with
    interrupts off;
  - relative opens found their RootDirectory handle by path, not by
    identity.

## Measurements (QEMU/TCG on the build PC, not real hardware)

| Metric | Value |
| --- | --- |
| Boot, QEMU launch to `OPOS-READY` | ~2.0 s (firmware ~1.75 s, loader ~0.15 s, kernel ~0.08 s including starting 3 APs, enumerating PCI and mounting volumes) |
| Boot from the installed disk (no ISO) | ~1.5 s to the shell (the loader reads a 1.3 MiB kernel and a 0.9 MiB initrd) |
| Install to a blank disk | ~1.1 s (GPT, FAT32 ESP, OpFS, boot files, 15 programs and DLLs: 3.3 MiB; Phase 3 copied 1.2 MiB in ~0.7 s with the same install code) |
| Disk reads, 128 KiB requests, one at a time | NVMe ~1.2-1.5 GB/s, virtio-blk ~2.1-3.1 GB/s, SATA ~1.6-2.8 GB/s; USB disk (bulk-only, SuperSpeed) ~0.9-1.4 GB/s (in the same runs NVMe 0.8-1.3, virtio-blk 1.4-2.4, SATA 1.4-2.2) |
| Disks compared, the same requests on each (4 MiB written in 128 KiB pieces and flushed / read; a 4 KiB read; a 4 KiB write and its flush) | NVMe ~470-750 / 920-1680 MiB/s, 53-115 µs, 2.0-2.1 ms; virtio-blk ~720-1060 / 1520-3240 MiB/s, 53-115 µs, 1.9-2.2 ms; SATA ~680-1030 / 1770-3420 MiB/s, 48-105 µs, 2.0 ms; USB ~550-880 / 990-1950 MiB/s, 59-130 µs, 1.9-2.1 ms (six runs, the lower figures on a busy host, the highest on a quiet one; one run wrote the USB disk at 107 MiB/s, its flush waiting on the busy host). A USB command is three bulk transfers, each with its interrupt; a flush is the host's own, about the same on all |
| USB disk unplugged / plugged back | a read in progress fails ~1 ms after QEMU's `device_del`; the disk is back with its volume mounted ~25-30 ms after `device_add` |
| OpFS, 16 MiB sequential write + sync / read | ~59-78 / ~63-93 MiB/s (every block goes through the journaled block cache; last run 62-75 / 64-75) |
| virtio-net to the harness's peer, 20,000 frames of 1514 bytes each way (`net_frames`; Phase 6 piece 1, three runs, system-call round trip 670-690 ns: a busy host) | received 59,500-64,700 frames a second (90-98 MB/s) with 7.7-7.8 interrupts per thousand frames; sent 23,700-23,900 a second (36 MB/s; the test writes every byte of each frame) with 2.0-2.1 interrupts per thousand; the peer took 0.31-0.34 s to write its 20,000 and saw the guest's arrive over 0.82-0.83 s |
| A 60-byte frame to the peer's echo and back (`net_frame_rtt`, 500 round trips) | 206-214 µs on average, 159-167 µs at least, 11-13 ms at most (virtio-net, piece 1); in piece 9's runs virtio-net 115-241 µs and the e1000e 229-249 µs on average (about the same in each run once its throttling was adaptive; 586 µs with a fixed 8,000 interrupts a second) |
| e1000e to the harness's peer, 20,000 frames of 1514 bytes each way (`net_frames device=e1000e`; Phase 6 piece 9, five runs, system-call round trip 380-610 ns: a busy host) | received 61,700-87,100 frames a second (93-132 MB/s; virtio-net 64,100-88,000 in the same runs) with 8.5-12.5 interrupts per thousand frames adaptive (13.7-14.9 with a fixed 8,000 a second); sent 14,800-33,000 a second (22-50 MB/s; virtio-net 22,500-50,200: the e1000e takes an MMIO write per frame), with no transmit interrupt at all |
| e1000e receive throttling, 8,000 frames of 1514 bytes (`net_e1000e_itr`) | not throttled 72-76 interrupts in 124-127 ms; adaptive 66-86; fixed at 100 a second 20 in 126-131 ms |
| The kernel's ChaCha20 generator (`kernel_random`) | 59-68 MB/s |
| Echo round trips (`net_ping`, Phase 6 piece 2; two network steps after the rebase on piece 9, each model on the peer's link once and on slirp once, a busy host) | loopback (32 bytes, 200 times) 48-55 µs on average, 22-25 µs at least; to the peer (56 bytes, 100 times) through virtio-net 236-648 µs, through the e1000e 391-424 µs (90-229 µs at least on either); the peer's to the guest 99-504 µs; slirp's gateway (20 times) through virtio-net 104-117 µs, through the e1000e 694-702 µs (45-55 µs at least; the gap is not examined: piece 9's adaptive interrupt throttling is the likely cause). Before the rebase, virtio-net on both links in five runs: loopback 48-68, the peer 357-378, slirp 100-143 µs |
| UDP request and response (`net_udp_rr`, same runs) | loopback (4 bytes, 500 times) 67-76 µs; the peer's echo (64 bytes, 300 times) through virtio-net 142-357 µs, through the e1000e 318-576 µs; the host's echo service through slirp (24 bytes, 100 times) through virtio-net 195-199 µs, through the e1000e 228-631 µs |
| TCP throughput (`net_tcp`, Phase 6 piece 3; two network steps, each model on slirp once, a busy host) | loopback, 16 MiB each way at once on one CPU: 34.9-35.3 MB/s each way (34-54 in an earlier run; MSS 65,495 and a 64 KiB window, so one segment in flight until window scaling); through slirp to the host's service, 64 MiB each way: out 19-24 MB/s, in 57-62 MB/s (earlier run 29-53 and 86-101), no retransmissions, smoothed RTT 2.3-3.0 ms |
| TCP connections on loopback (`net_tcp_connect`, same runs) | 3,244-3,446 a second (connect, accept, one byte, both closed; 2,865-4,337 in the earlier run) |
| TCP before and after piece 4 (`net_tcp`, `net_tcp_connect`; A B B A in one sitting on a quiet host, each a network step of two runs; A = piece 3 with the peer's sink and the per-MB figures, B = piece 4) | loopback A 59.5-63.6 MB/s each way, B 78.3-88.0 (+30%: window scaling), processor time 7,872-8,416 µs per MB against 5,687-6,392; the peer's sink (16 MiB) on virtio-net A 26.3-27.5 MB/s, B 23.1-23.4 (B keeps the peer's whole 64 KiB window in flight, its RTT 1.8-1.9 ms against 0.7-0.8: with the send buffer fixed at 64 KiB as A's it matched A), on the e1000e A 22.6-24.5, B 24.0-25.2; through slirp (no SACK, no scaling) level: out 60-65 MB/s on the e1000e and 43-45 on virtio-net, in 93-145 on both; processor time per MB level outside loopback; no retransmissions in any run. Connections on loopback A 7,073-7,363 a second, B 6,042-6,351 (-14%: opening a connection scans every socket, as since piece 3, and a connection grew from 424 to 760 bytes; a host benchmark of the stack alone gives the same, growing with the sockets held). An earlier A B B A on a busy host gave the same pattern at half the figures |
| Winsock on loopback (`winsock_loopback`, `sockperf.c`, Phase 6 piece 5; all four builds, run alone twice on a quiet host; OpOS under QEMU's TCG, Windows native, side by side, not compared) | OpOS: TCP 223-274 MB/s (32 MiB, one thread sending 64 KiB pieces, another receiving), one-byte TCP round trips (TCP_NODELAY) 54.6-57.8 µs, 32-byte UDP round trips 41.6-42.9 µs; Windows: 1,719-3,851 MB/s, 13.9-14.0 µs, 7.3-7.5 µs. Inside the whole run, with the other C programs, OpOS's TCP figure falls to 76-94 MB/s. On piece 3, before piece 4's window scaling, OpOS measured 84-105 MB/s, 109-112 µs and 87-95 µs |
| TCP on loopback before and after piece 5 (`net_tcp`, `net_tcp_connect`, `net_udp_rr`; A B B A in one sitting on a quiet host, each a network step of two runs; A = piece 4, B = piece 5) | loopback TCP A 77.3-90.3 MB/s each way, B 71.5-81.5; processor time 5,541-6,475 µs per MB against 6,143-7,002; connections A 6,199-6,531 a second, B 5,558-6,062; UDP round trips A 36-39 µs, B 39-46. With the endpoints' readiness hand-over (`afd::note_ready` and `afd::service`) switched off B matched A (84.9-86.8 MB/s, 6,415-6,621 connections, 37-38 µs); making the hand-over allocate nothing brought UDP back (39-40 µs) and left TCP about 10% behind, not found further. Waking the `net` thread for any work already due, tried first for the wake race, made B 25 MB/s (3 times the processor time: the thread took the stack's lock for pass after pass) |
| TCP on loopback before and after piece 8 (`net_tcp`, `net_tcp_connect`; A B B A in one sitting on a busy host, each a network step of two runs; A = piece 7, B = piece 8) | connections A 2,353-2,517 a second, B 2,684-2,760 (TCP sockets indexed by port); loopback TCP A 44.9-46.7 MB/s each way, B 45.2-46.8 |
| Winsock's asynchronous calls (`sockiocp_echo`, Phase 6 piece 6) | an IOCP echo server on AcceptEx with 4 worker threads and 32 clients of 40 messages each: OpOS 5,368-6,510 round trips a second over its four builds, Windows on the host 109,501-113,270 (TCG emulation against the host's own CPU) |
| Piece 5's 10% on loopback TCP explained (`net_tcp_loopback` alone, piece 4 against piece 5, 2026-12-23) | Both kernels execute the same instructions: under QEMU's `-icount` (time counted in guest instructions, so the host's load does not matter) 41,575 against 41,578 µs of processor time per MB, twice each. In real time piece 4 is faster with 4 CPUs and with 1 (no `net` thread beside it) and with the buffers elsewhere in RAM (431, 512 and 700 MB). Padding put before the kernel's code, nothing else changed, moves it: on the host's fast cores with 1 CPU (five runs each, medians) piece 4 85.3 MB/s, 88.0 with 0x840 bytes of padding and 89.0 with 0x5000; piece 5 81.9, **91.8** and 83.1. So the difference is what QEMU's translator makes of the addresses the linker gave the code, as large as the 10% itself, and not a cost of the sockets. No hot loop crosses a page in either kernel; which address matters was not looked for. The host has fast and slow cores (i7-14700K): the same kernel gives 85-90 MB/s on the first and 54-57 on the second, which is the "fast mode" some runs above booted into |
| The App Store's install (`store_install`, Phase 6 piece 12) | the test package (14,717 bytes: `helloapp.exe` and a text file) downloaded from the harness over slirp, its size, SHA-512 and signature checked, unpacked into staging, moved into `C:\Program Files` and registered: 85-223 ms over five runs on a busy host (111 ms on virtio-gpu in the last one), moving with the host's load. It includes the package's SHA-512 and one Ed25519 verification (the catalogue's was checked when the store opened); it was not split further |
| TCP on loopback before and after piece 6 (`net_tcp`, `net_tcp_connect`, `net_udp_rr`; A B B A in one sitting, the host quieter, each a network step of two runs; A = piece 8, B = piece 6) | loopback TCP A 73.2-80.3 MB/s each way, B 73.5-85.8; connections A 6,071-6,224 a second, B 6,170-6,420; UDP round trips A 48-62 µs, B 47-49: no change within the noise. Piece 5's 10% against piece 4 was looked for again, on a busy host before the rebase onto piece 8: piece 6 against piece 7 the same (TCP A 59.8-76.3, B 60.9-68.6 MB/s), and with the `net` thread's `afd::service` switched off (B Y Y B) no faster (54.1-66.1 against 57.8-66.5), so the service is not the cost; `note_ready` alone was not switched off; not found |
| The network at the end of Phase 6 (piece 13; the network step run alone twice, each NIC on the peer's link once, the second machine under more host load) | 1514-byte frames: virtio-net received 88,600 a second (134 MB/s) and sent 87,600 (133 MB/s); the e1000e received 89,200 (135 MB/s) and sent 46,500 (70 MB/s: one register write per frame), at 7.7 and 14.8 interrupts per thousand frames received. TCP to the peer's sink (16 MiB, MSS 1460) 30.6 MB/s through virtio-net, 13.7 through the e1000e; through slirp to the host's service out 81 / in 140 MB/s (e1000e), 26 / 58 (virtio-net), IPv6 in 118 / 56; UDP round trips to the peer 116 µs / 590 µs; pings to the peer 214 / 435 µs, to slirp 526 / 92 µs; a DHCP lease 3.0 s (three ARP probes a second apart); a DNS lookup 470 µs, 250 µs from the cache. On loopback: TCP 76 MB/s each way at once on one CPU (48 on the busier machine), 8,900 connections a second (4,300), UDP round trips 30 µs, pings 24-26 µs. In the full runs, on a busier host, most figures were a half to two thirds of these |
| Loopback TCP before and after piece 13 (`net_tcp`, `net_tcp_connect`, `net_udp_rr`; A B B A in one sitting on a busy host, each a network step of two runs; A = piece 12, B = piece 13) | bulk TCP A 46.4-50.7 MB/s each way, B 43.8-45.9 (processor time 9,899-10,818 µs per MB against 10,943-11,417): the loopback ACK for a short segment once it is read, which Nagle's next short segment needs, splits the test's 16 KiB writes into segments of their own (on the host, 4,098 segments for 16 MiB each way against 2,053; the same speed there). An ACK at once for every loopback segment, tried first, cost 12% (40.2-45.2) and made connections 25% faster. Connections A 2,927-3,216 a second, B 2,990-3,221; UDP round trips A 65-87 µs, B 63-77. `afd::note_ready` switched off alone: 42.5-45.7 MB/s, no change. One A run booted into the host's "fast" mode (82 MB/s) and is left out |
| DHCP, link up or DISCOVER to a lease (`net_dhcp`, same runs) | peer 3,020-3,027 ms, slirp 3,017-3,023 ms, the same on either model: the three ARP probes a second apart before the address is used are 3 s of it |
| Idle CPU (shell waiting for input, 3 s) | 100.0 % on all 4 CPUs, 1 timer interrupt in total |
| QEMU host CPU while OpOS idles | 0.5-1 % of one host core |
| User-mode system call round trip (`NtGetCurrentProcessorNumber`) | ~0.33-0.34 µs on a quiet host since piece 14 times user and kernel mode exactly (two TSC reads a round trip; 0.28-0.30 µs before, measured back to back; ~0.34 before the quadword user copies and register arguments of Phase 5 piece 4); ~0.6 µs when the host is busy (0.51-0.52 before piece 14) |
| Thread wake-up latency (semaphore, IPI path) | ~5-6 µs same CPU, ~16-21 µs cross-CPU on average |
| Token ring, 8 threads, 16,000 hand-offs | ~2.2 µs per hand-off |
| Image section of a 392 KiB DLL on an OpFS disk: first, then while the first is alive | ~0.74 ms (laid out from the file) / ~0.02 ms (the template is shared) |
| Memory hog stopped (commit limit ~476 MiB of 512 MiB) | ~0.3 s from start to `STATUS_COMMITMENT_LIMIT` |
| Windows C programs, 120 builds started one after another by the runner | ~21-23 s in OpOS, including each process start and its DLL loading |
| Messages (`w32msg.exe`) | On a quiet host: SendMessage within a thread ~0.12 µs, to another thread ~11-15 µs (mostly two cross-CPU wake-ups), PostMessage + PeekMessage ~1.7-1.9 µs (before piece 4's faster message path, on the same host: 0.12, 24 and 3.2 µs); about twice these on a busy host. The same program on the host's Windows, natively: 0.033, 7.3-8.7 and 1.3 µs |
| Timer-driven wake-ups | up to ~1-2 ms late; this points to QEMU's host-timer granularity on Windows rather than the kernel. Not yet measured on hardware. |
| Raw input (PS/2): from the interrupt to a waiting kernel thread | ~40-60 µs on average, ~0.3-0.5 ms at most (18 injected steps) |
| Scheduler and system calls before and after Phase 7 (e6578cb and the review's end; the host at about 2% load when it was looked at, 4 CPUs, six runs each in turn, averages) | a system call and back 341 -> 349 ns; a token handed on around a ring of threads 2.7 -> 3.1 µs; waking a thread on the same CPU 11.0 -> 12.3 µs, on another 26.2 -> 30.1 µs. Counting instructions (QEMU's `-icount`, one CPU, 2 ns each: the host does not show) the system call is unchanged (412 ns) and a hand-over takes about 200 instructions more (1.5 -> 1.9 µs): Phase 7's priorities (lending to a lock's owner, the boost of a starved thread, the multimedia share). The review's fixes add none |
| A 1 ms high-resolution periodic timer (`hrtimer`, Phase 7 piece 3; four builds, the host at about 2% load when it was looked at; Windows beside it) | OpOS 1,379-1,417 µs on average, median 1,495-1,510, 99th percentile 2,505-2,969; Windows 1,362-1,441, 1,470-1,505 and 1,893-2,764. One-shot timers: OpOS 1,829-1,867 µs on average, Windows 1,484-1,541. No better than on a busy host (1,337-1,365): the host's timers set the limit |
| Waking a thread at priority 24 (`wake_latency`, Phase 7 piece 2; other tests running) | 14.5 µs on average on idle CPUs; 21.2 µs with hogs on every CPU, 88 µs at most |
| USB raw input: from the transfer's interrupt to a waiting kernel thread | ~50-70 µs on average, ~0.3-0.55 ms at most (36 injected steps through the USB keyboard, mouse and tablet) |
| USB enumeration (xHCI; keyboard, mouse, hub, a tablet behind it, a SuperSpeed storage adapter, a USB disk) | ~0.21-0.25 s from the controller's start until all five are configured (includes the hub's power-on wait and 100 ms debounce for its port); ~0.24-0.26 s with the USB disk as a sixth, its unit probed and found blank |
| xHCI command (No Op) / control transfer (GET_DESCRIPTOR, 18 bytes) | ~2.8-3.0 µs / ~3-4 µs (averages over 600 and 300; 6.8 / 8 µs on a busy host) |
| Input to present: a mouse move, from its interrupt to the end of the present that shows the cursor there | ~65-125 µs on average, ~0.12-0.18 ms at most, depending on host load (30 injected moves; ~14-23 µs to the raw input thread's routing, ~33-53 µs more until the compositor wakes, ~30-70 µs to draw and present; the move is presented when it arrives, not at the next frame tick). Before piece 5, when the compositor read the queue itself: ~50-90 µs |
| A window dragged by its caption: a mouse move, from its interrupt to the present that shows the window where it went | ~4.4-8.7 ms on average, ~10-23 ms at most, depending on host load (20 moves of the GUI test's drags): routing ~0.05-0.08 ms, then ~3.2-6.5 ms until the compositor sees the window moved (the program's move loop takes the message, sends WM_MOVING and moves the window, the kernel publishes the scene, and the test's compositor loop, which waits on the cursor, looks at the scene at least every 2 ms), the rest for composing and presenting the window's new place. Since piece 7 ~9-10 ms on average on a quiet host (~5.6-6.0 ms until the compositor sees the move: the program's window now has its theme frame and the compositor's loop composes its shadow and blurred caption) |
| A key sent with `SendInput` until the window has taken its WM_KEYDOWN and WM_KEYUP (`w32msg.exe`) | ~28 µs on a quiet host, ~41 µs on a busy one (Windows 11 natively on the same host: ~187 µs) |
| `GetKeyState` / `GetAsyncKeyState` | ~0.9 / ~0.7 µs, a system call each (~1.3 / ~1.1 µs on a busy host; Windows natively: ~1 / ~3 ns, reading memory it shares with the kernel) |
| Frame clock (virtual 60 Hz vblank on the TSC) | period 16,666 µs; waits wake ~0.9-1.0 ms late on average, ~1.6-2 ms at most (QEMU's host timers on Windows, as above) |
| Compositor animation, 1280x800, 120 frames (a 360x240 window moving, a glass panel fading, a progress bar growing: ~137 thousand damaged pixels per frame) | 60.0 fps with no tick missed; compose 1.8-3.2 ms and present 0.7-1.3 ms per frame on average, depending on host load |
| A whole 1280x800 frame, 6 layers (141 % overdraw) | compose 7.3-18.0 ms (80-200 million layer pixels per second, one thread, SSE2); present (a CPU copy into the framebuffer) 4.6-12.1 ms; the larger figures on busy hosts |
| Presenting on virtio-gpu, 1280x800 (a copy into the scan-out's backing, then TRANSFER_TO_HOST_2D and RESOURCE_FLUSH of each rectangle) | the compositor's animation (137 thousand damaged pixels a frame) 0.33-0.54 ms per frame on average, against 0.18-0.24 ms on the framebuffer in the same runs (the device's part 0.16-0.24 ms); a whole frame 1.2-2.0 ms (framebuffer 0.86-2.0 ms). With both desktop steps under the same host load (two runs): 0.34-0.36 against 0.18-0.19 ms a frame, a whole frame 1.21-1.27 against 0.86-0.92 ms. The device's part alone, in the kernel's test: a typical frame's damage (two rectangles, 120 thousand pixels) 72-152 µs, the whole screen 146-290 µs on average (five runs) |
| Hardware cursor plane (virtio-gpu): a mouse move, from its interrupt until the device has taken the MOVE_CURSOR the kernel's display thread sends | 141-252 µs on average, 1.3-2.3 ms at most (100-120 moves of the GUI test; nine runs); a MOVE_CURSOR alone 14-72 µs. The framebuffer's software cursor in the same runs: 84-114 µs to the end of its present |
| Text (`wintext.exe`, into a 32-bit memory DC): rasterizing a glyph of Op Sans at 14-24 pixels | ~315-325 µs on a busy host, ~200 µs on a quiet one (752 glyphs: the first TextOut of the printable ASCII characters at 8 sizes less the same TextOut again; Windows natively on the same host: ~33 µs) |
| Text: TextOut of a 44-character line with its glyphs cached / GetTextExtentPoint32 of it | ~73-75 µs (~1.7 µs per character) / ~9.3-9.5 µs (Windows natively: 6.8 / 0.17 µs). Both are float and lock work, which TCG emulates slowly |
| Composing a Windows program's windows, 1280x800 (three windows of `winpaint.exe`; one 300x170 window moving over another and a progress bar filling, ~51 thousand damaged pixels per frame; ~70 thousand since piece 7, with the moving window's shadow) | 2.4-3.0 ms per frame on average since piece 7 (its glass caption blurred again each frame, its shadow drawn), at most 3.3-5.2 ms, no tick missed (125 frames); the whole screen with the three windows 5.2-6.4 ms. Before piece 7's frames: 0.58-0.62 ms, the whole screen 3.0 ms |
| Window animations of the theme (`wintheme.exe`'s two windows, 600x380 and 560x380, over a 1280x800 wallpaper; compose time per frame of the frame clock) | on a quiet host: opening (both windows at once, 10 frames) 14-16 ms on average, a tick missed in 9-10; closing (8 frames) 14-16 ms, a tick missed in 7; minimizing (14 frames) 5.8-6.6 ms and restoring (14) 8.0-9.4 ms, none missed. Natively the same open frame takes ~0.7 ms (TCG is 15-25 times slower here, most for SSE2 and copies) |
| Animations of the desktop shell (`opshell.exe`, compose time per frame of the frame clock) | three runs: the dock rising 1.8-2.4 ms on average (18 frames, none missed); a toast sliding in 3.0-4.5 ms and out 2.8-3.4 ms (14 and 13 frames, none missed); a window minimizing into its dock icon 5.6-7.2 ms and restoring out of it 6.7-9.9 ms (14 and 15 frames, none missed); the launcher, a 560x358 glass panel scaled and blurred anew each frame, popping in 20-24 ms (2-3 of 10 ticks missed) and out 15-18 ms (1-2 of 8 missed). Piece 15's runs (`frame_time`, both back ends): on a busy host the pop in 33.7-37.6 ms a frame, 24-27 fps, and out 21.6-22.6 ms, 34 fps; in the quieter runs before the host got busy 21.6 ms and 40 fps in, 17.3 ms and 43-45 fps out |
| Frame-time tests of Phase 5's exit at 60 fps (`frame_time`; the GUI test's compositor at 1280x800; piece 15's four runs of the final code, a busy host, both back ends alike) | 60.0 fps with no tick missed, compose per frame on average: the compositor's animation 3.3-3.5 ms; the theme program's windows minimizing 9.4-9.7 ms and restoring 13.0-13.7 ms; the dock rising 5.2-5.6 ms, a toast in 4.1-5.5 ms and out 4.1-4.6 ms, a window minimizing into its dock icon 7.8-8.7 ms and restoring 10.7-12.0 ms; a real program's GDI animation (Orbits, four seconds) 2.8-3.3 ms, 57.5-57.7 new pictures from it a second; a window (Swatches) dragged by 60 moves 16 ms apart 7.8-10.0 ms, every frame showing it moved; Notepad scrolled by 40 wheel notches 16 ms apart 1.9-2.0 ms, a new picture every frame. Sizing Swatches by 60 moves: 54.6-57.9 fps (2-5 ticks missed, 7.1-8.8 ms), the program's pictures at each new size 30-34 a second (46-50 on a quieter host: it repaints the whole window each time) |
| Frame-time tests below 60 fps (the same runs, before Phase 8 piece 12; all reach 60.0 since) | Animations that draw a whole window scaled and faded each frame (its pixels sampled again, its shadow, its glass caption's backdrop blurred again, as the backdrop moves with it): the theme program's two windows opening 33-53 fps (15-27 ms; 53-54 fps on a quieter host) and closing 37.5 fps (20.1-21.3 ms; 51 fps); Orbits opening from the launcher (the launcher closing meanwhile, the process starting) 16-24 fps (30-45 ms) and closing 51-53 fps (12.9-14.5 ms); Swatches opening 24 fps (33 ms), minimized 51 fps (11.5-11.7 ms), restored from its dock icon 46 fps (21 ms), closing 34-37.5 fps (19.5-23.6 ms); the launcher as above (24-27 and 34 fps). Under TCG composing runs 15-25 times slower than natively (above); real hardware has not been measured |
| A real GDI program's own frame rate (Orbits: a 680x500 window, a 16 ms timer, each frame drawn whole into a DIB section and copied with BitBlt; `gdi_program`, over 120 frames) | 58.2-59.1 fps: the timer's messages 16.9-17.2 ms apart (QEMU's late timers, above), drawing a frame 10.7-11.2 ms, copying it 0.48-0.58 ms. With gdi32's blits and fills a pixel at a time (before piece 15; the same host load): 17.6-17.9 fps, drawing 29-30 ms, copying 26 ms (29 fps, 19 and 15 ms in a quieter run) |
| Kept glass backdrops (piece 15): compose time per frame where a program draws under its own glass caption, kept against blurred again each frame (same host load) | Orbits' animation 2.8-3.3 against 5.5-5.7 ms; Notepad scrolling 1.9-2.0 against 4.6-4.7 ms. No gain where what is below the glass moves: a window dragged (7.8-10.0 against 8.0-8.5 ms), or the launcher's pop, whose own shadow under its glass grows with it each frame (33.7-37.6 against 33.8-34.7 ms) |
| Terminal: a program printing 300 lines of 52 characters into a 100x30 Terminal window, from the Enter that starts it until the Terminal shows the end (`terminal_scroll`; the scene types the next command meanwhile and waits for the caption it sets) | ~100-146 ms in 2-4 frames composed (compose ~3-10 ms per frame on average): the Terminal takes at most one snapshot of the console per 16 ms frame, so the lines in between are never drawn; busy and quiet hosts alike |
| Terminal redraw, from the console's change to the end of the WM_PAINT that shows it (`terminal_redraw`) | typing: ~1.1-1.5 ms (median; the snapshot of the cells ~0.22 ms, drawing the cells that changed ~1.2 ms on average). A scroll or another change of the whole window: ~53-57 ms, nearly all of it gdi32's `SetDIBitsToDevice` copying the 916x586 picture pixel by pixel; before the Terminal painted only the rectangle that changed, every redraw cost that (~50 ms on average). Since piece 15 gdi32 copies such a picture a row at a time (SSE2): the copy 0.38-0.41 ms on average against 6.1-6.5 ms in the same runs without it, the slowest redraw 7-14 ms against 56-63 ms (busy host) |
| Image decoding, 1920x1080, natively on the host (i7-14700K, host CPU load 1 %; `decode_speed`, best of 15) | BMP 24-bit 2.2 ms, 32-bit BGRA 1.4 ms; PNG RGB (Windows's encoding, 2.0 MB) 22.3 ms, interlaced 23.6 ms (Windows's own decoder: 12.3 and 15.2 ms); JPEG q90 (Windows's encodings) 4:2:0 13.2 ms, 4:4:4 12.9 ms (Windows: 4.5 and 5.6 ms) |
| Backdrop blur: a 560x360 glass panel moving 5 pixels a frame over the wallpaper (~201 thousand pixels blurred per frame, radius 5) | 11-13 ms per frame on average on a quiet host, no tick missed in 120 (15-17 million blurred pixels per second). Natively ~0.9 ms |

TCG emulation dominates these numbers; real hardware has not been
measured.

## Works (covered by tests)

| Area | What works | Tests |
| --- | --- | --- |
| UEFI boot loader | Own UEFI bindings. Loads the kernel ELF and the initrd from the CD or from an installed disk, picks a GOP mode, collects the memory map and RSDP, builds page tables, exits boot services and hands over a versioned boot-info block (version 3) that names the GPT partition it was started from. | every QEMU boot, install test |
| Boot image | `build/opos.iso`: own ISO 9660 + El Torito writer around an own FAT16 EFI partition, plus an own initrd archive with the boot programs, the system DLLs and the Windows samples. Reproducible. | host tests, QEMU CD boot |
| CPU setup | Per-CPU GDT and TSS with IST stacks, IDT for all 256 vectors, NX, WP, global pages, PAT with write-combining, SMEP, SMAP, UMIP, XSAVE, on every CPU. No 32-bit user code segment. | `every_cpu_has_its_own_state`, `cpu_protection_features_enabled`, `cpu_hardening_enabled`, `syscall_entry_hardened` |
| Exceptions | Register dump, decoded page faults, backtrace, fault-recovering memory probes. On panic, the other CPUs are stopped with an NMI; other NMIs are counted and ignored. | `page_fault_reports_faulting_address`, `null_page_is_unmapped`, `stray_nmi_is_ignored` |
| Memory | Bitmap frame allocator with a kernel reserve and contiguous allocation below a limit (for 32-bit DMA), kernel page tables with exact permissions, direct map with 1 GiB/2 MiB pages, WC/UC MMIO, heap, kernel stacks with guard pages, TLB shootdowns. | 12 tests, incl. `tlb_shootdown_reaches_every_cpu`, `kernel_stack_has_guard_page`, `join_reclaims_thread_stacks` |
| Interrupt controllers | Local APIC in x2APIC mode (xAPIC MMIO fallback in the code), IO-APIC routing with MADT overrides, IPIs, device vectors for MSI/MSI-X. | `legacy_irqs_routed_through_ioapic`, `no_stray_interrupts`, `device_interrupt_vectors_dispatch` |
| Timer | Tickless per-CPU LAPIC timer. TSC-deadline mode is used when present and working, with a one-shot fallback. CMOS real-time clock for file times. | `sleep_is_accurate`, `idle_cpus_stay_asleep` |
| SMP | Every CPU in the MADT is started through a real-mode → long-mode trampoline. | `smp_all_cpus_online`, `threads_spread_across_cpus` |
| Scheduler | Preemptive, 32 priorities, per-CPU run queues, 3 ms time slices, priority preemption, work stealing, idle CPUs halt. Kernel and user threads share it. | `time_slices_share_a_cpu`, `higher_priority_wakeup_preempts`, `lower_priority_waiter_no_timer_storm`, `token_ring_across_cpus`, `sleepers_wake_in_deadline_order`, `wakeup_latency`, `user_cpu_hog_is_preempted_and_killed` |
| Synchronisation | Spinlocks (interrupt-safe), wait queues with timeouts, sleeping mutex, semaphore. | `mutex_counter_is_exact`, `semaphore_producer_consumer`, `spinlock_exclusion_and_irq_restore` |
| PCI | Enumeration through ECAM (ACPI MCFG) or ports 0xCF8/0xCFC, across bridges; BAR sizing; MSI and MSI-X with masked entries. | `pci_devices_enumerated`, `device_interrupt_vectors_dispatch` |
| Random numbers | `opos-crypto` (`crypto/`): ChaCha20 (RFC 8439), an entropy pool compressed with its block function and a fast-key-erasure generator. The kernel seeds it from RDSEED, RDRAND and TSC jitter and reseeds after every MiB; `OpGenRandom` (service 90) gives its bytes to `RtlGenRandom`, `rand_s` and `bcrypt.dll`'s `BCryptGenRandom` (preferred generator, provider handles and the RNG pseudo-handle, with Windows's errors); the installer's GUIDs come from it. | the crate's 15 host tests; `kernel_random_numbers`; `bcryptrng` and `cxxrt` (`rand_s`) compared with Windows |
| e1000e (Phase 6 piece 9) | Intel's 82574L from its datasheet: the reset sequence, the MAC address from the receive address registers (or the NVM), the link set up through the PHY's auto-negotiation and read from STATUS, rings of 256 descriptors (legacy receive, legacy and extended transmit) with 2 KiB buffers, the receive filter (own address, broadcast, all multicast), IPv4/TCP/UDP checksums filled in on transmit through context descriptors and checked on receive, MSI-X (receive, transmit, link change) with the receive interrupt throttled adaptively (none for a frame or two at a time, 8,000 a second for batches). Every descriptor the device writes back is checked (length, end of packet, frame errors). The interface gained checksum requests with a software fallback, checksum verdicts and the filter. | every network test on both devices, `net_checksum_offload`, `net_receive_filter`, `net_full_receive_ring_holds_frames`, `net_e1000e_interrupt_throttling` |
| Network devices (Phase 6 piece 1) | The network device interface (`drivers/net.rs`: receive and transmit rings of 2 KiB DMA buffers, borrowed received frames, frames written straight into transmit buffers and padded to 60 bytes, the MAC address, the link and its changes, counters, test hooks), the list of interfaces ("Ethernet", index 2 on), the `net` thread draining them with interrupts off while it works, and virtio-net (one receive and one transmit queue, MSI-X, VIRTIO_NET_F_MAC and F_STATUS) checking every length and buffer the device reports. `net` in the kernel shell. The harness's frame-level peer on QEMU's `-netdev stream`; every QEMU run names its network devices (`-nic none` otherwise). | `net_interface_is_listed`, `net_frames_of_every_length`, `net_frames_burst`, `net_link_down_and_up`, `net_device_reports_are_checked`; since Phase 6's leftovers `net_stopped_device_is_given_up_on`, `net_tx_watch_counts_looks`, `net_tx_sleepers_share_the_interrupt`, `net_link_speed_change_is_reported`, `net_busy_configuration_is_left_for_later`, `net_adapter_keys_fill_gaps`; the peer's host tests; `net` in the shell step |
| IPv4 stack (Phase 6 piece 2) | `opos-net` (`net/stack`, no_std, no unsafe code) in the kernel behind one lock, run by the `net` thread with its timers: Ethernet II; ARP (RFC 826: 512 entries per interface, three tries a second apart, three packets held per address and 64 in all, reachable 15-45 s then stale, the merge rule); conflict detection and defence (RFC 5227 with Windows's three probes a second apart); IPv4 (RFC 791 and 1122: every header field checked, martian sources dropped, source routes dropped, TTL 128, routing by longest prefix then metric, fragmentation, reassembly within 64 datagrams, 64 fragments each, 1 MiB and 60 s, overlaps dropping the datagram); ICMP (echo, destination unreachable, time exceeded, parameter problem, errors rate-limited and quoting at most 548 bytes; errors received reach the socket); UDP (RFC 768: 64 KiB receive buffers, ephemeral ports 49152-65535 at random, broadcast by option); the loopback interface (127.0.0.0/8, MTU 65535); UDP and echo sockets inside the kernel; `ping` in the kernel shell with Windows's output; `net` lists addresses, neighbours, routes, sockets and counters. | 60 `opos-net` host tests (a million mutated packets per protocol, two stacks on a lossy link); `net_stack_interfaces`, `net_loopback`, `net_arp_both_ways`, `net_ping_both_ways`, `net_udp_echo`, `net_fragments`, `net_icmp_errors`, `net_slirp` in the network step; `net` and `ping` in the shell step |
| TCP (Phase 6 piece 3) | `opos-net`'s TCP (`net/stack/src/tcp/`), written from RFC 9293: all eleven states with simultaneous open and close, TIME-WAIT of 120 s; RFC 5961's checks (RSTs exact or challenged, SYNs challenged, ACKs in range; challenge ACKs ten per 5 s per connection, since piece 13, under a stack-wide limit of random size); sequence numbers by RFC 6528 (ChaCha20 over the four-tuple and a 4 µs clock); ephemeral ports 49152-65535 at random (RFC 6056); RFC 6298's timer with Windows 11's 1 s initial and 300 ms minimum RTO, Karn's rule, SYN sent again four times, SYN-ACK twice, data five times; Reno with NewReno recovery behind a congestion-control interface (piece 4 adds CUBIC); the receive window never shrinking, silly-window avoidance both sides, zero-window probes; delayed ACKs every second segment or 40 ms; Nagle; keep-alives (two hours, then ten a second apart); MSS option (1460 on Ethernet, 536 by default); out-of-order data in up to 256 ranges; listeners with a backlog of up to 200 and 1,024 half-open connections; RST on close with unread data; ICMP unreachable ending a connect. Addresses of either family in every structure (IPv4 only until piece 8). TCP sockets inside the kernel (`net::TcpSocket`); `net` lists connections and counters. | 53 `opos-net` host tests (41 scripted exchanges, two stacks on a lossy link over 2,000 seeds, a million mutated segments); `net_tcp_loopback`, `net_tcp_connect_rate`, `net_tcp_states`, `net_tcp_peer_loss`, `net_tcp_peer_reorder`, `net_tcp_peer_zero_window`, `net_tcp_peer_rst`, `net_tcp_peer_refused`, `net_tcp_peer_syn_retries`, `net_tcp_slirp` in the network step |
| TCP throughput and recovery (Phase 6 piece 4) | Window scaling (our shift 8, a SYN's window never scaled) and timestamps answered but not offered (RFC 7323: PAWS, TS.Recent by Last.ACK.sent, RTT from TSecr); SACK (RFC 2018, D-SACK of RFC 2883 sent and read) on a scoreboard of segments, with RFC 6675's pipe and PRR (RFC 6937); NewReno with PRR for peers without SACK; RACK-TLP (RFC 8985: time-based loss detection, a reordering window widened by D-SACK, tail-loss probes at 2·SRTT); CUBIC (RFC 9438) in fixed point with HyStart++ (RFC 9406) and an initial window of ten segments (RFC 6928); path MTU discovery (RFC 1191 with RFC 5927's checks, DF on every TCP datagram, a cache per destination, segments in flight resplit); receive and send buffers auto-tuned to 16 MiB within 64 MiB for the stack (fixed when a program sets them); TCP's checksum left to the device (the e1000e; virtio-net when offered), not summed again when the device checked it, and not at all on loopback. virtio-net: VIRTIO_NET_F_CSUM, F_GUEST_CSUM (when offered) and F_MRG_RXBUF. `net` shows each connection's controller, phase, window, threshold, buffers and options, and the recovery counters. | 15 host tests of options and recovery steps (`tcp_recovery.rs`), 3 against a link model at three RTTs and two loss rates (`tcp_throughput.rs`), CUBIC and HyStart++ against the RFCs' equations (`cc.rs`), mutated SACK and timestamp segments; `net_virtio_merged_buffers`, short frames in `net_checksum_offload`; `net_tcp_peer_sink`, `net_tcp_peer_sack`, `net_tcp_peer_pmtu` and slirp in the network step |
| Sockets and Winsock (Phase 6 piece 5) | A socket is a kernel file object, `\Device\Afd\Endpoint` opened with an extended attribute naming family, type and protocol (AF_INET, TCP and UDP); OpOS's own control codes (device type 0x12): bind, connect, listen, accept, receive, send, shutdown, the two names, options, poll, close and the socket's kind, each checked for hostile arguments. Requests that wait are `Irp`s, so cancelling, completion ports and the file's event work as for pipes; NtReadFile and NtWriteFile work on sockets. The stack lists the sockets that changed and a service moves their requests on. Windows's behaviour as measured: SO_REUSEADDR and SO_EXCLUSIVEADDRUSE sharing, one ICMP error reported per datagram sent, a receive whose buffer cannot be written aborting the connection, data after SD_RECEIVE aborting it, a non-blocking connect's error kept in SO_ERROR, a send taken whole while less than SO_SNDBUF is held, and the held data sent after a graceful close. SO_RCVBUF and SO_SNDBUF are charged to the process's commit (all sockets together at most an eighth of memory). ws2_32.dll with Windows's ordinals: socket, bind, connect, listen, accept, send, sendto, recv, recvfrom, shutdown, closesocket, getsockname, getpeername, getsockopt and setsockopt (the common SOL_SOCKET and TCP options), ioctlsocket (FIONBIO, FIONREAD, SIOCATMARK), select, the byte-order and address conversions (inet_addr, inet_ntoa, inet_pton, inet_ntop and the W forms, IPv6 text included), WSAStartup, WSACleanup, WSAGetLastError, WSASetLastError; SO_RCVTIMEO and SO_SNDTIMEO. wsock32.dll forwards to it with its own ordinals. | 11 C programs (`sockconv`, `sockstart`, `socktcp`, `sockopt`, `socknb`, `sockselect`, `sockudp`, `sockclose`, `sockproc`, `socksvc` against the harness's services on the host, `sockperf`) in all builds; `sockets_refuse_hostile_arguments` (`w32afd.exe`); 5 `opos-net` host tests of the sharing rules, datagram errors and readiness |
| Name resolution (Phase 6 piece 7) | `opos-dns` (no_std, no unsafe code): DNS messages (RFC 1035, AAAA, EDNS(0)) parsed as hostile input, compression pointers only backwards; a stub resolver with a random id and source port per query, answers taken only from a server asked and for the question asked, Windows's retry schedule (1 s, 3 s, 7 s, timeout at 11 s), SERVFAIL moving to the next server, negative answers ruling out one interface's servers, TCP for truncated answers, CNAME chains within an answer, negative answers kept by RFC 2308; a per-process cache bounded by TTLs; the hosts file; RFC 6724's order. `dnsapi.dll`: DnsQuery_A, DnsQuery_W, DnsQuery_UTF8 (Windows's DNS_RECORD lists, its options, its answers for the empty name, numeric names, localhost, the computer's name and its reverse names, its errors), DnsRecordListFree, DnsFree. The servers, addresses, host name and DNS suffix from the kernel (`afd::RESOLVER`: the registry's `NameServer` and `Domain`, else DHCP's options 6 and 15). ws2_32 (Windows's ordinals): getaddrinfo, GetAddrInfoW, GetAddrInfoExW, freeaddrinfo, FreeAddrInfoW, FreeAddrInfoExW, getnameinfo, GetNameInfoW, gethostbyname, gethostbyaddr, gethostname, with Windows's hints, flags, services and errors as measured | 2 C programs (`dnsquery` with its own DNS server on 127.0.0.1, `dnsgai`) in all builds; `net_dns_peer` (`w32dns.exe` against the peer's DNS server: A, AAAA, CNAME, NXDOMAIN, SERVFAIL and the next server, a lost reply, TCP, spoofed replies, the cache, getaddrinfo with the lease's server and suffix); 27 `opos-dns` host tests and 1 of the peer's server |
| Winsock's asynchronous calls and mswsock (Phase 6 piece 6) | Overlapped I/O on sockets: WSASocketA/W (WSA_FLAG_OVERLAPPED, WSA_FLAG_NO_HANDLE_INHERIT, FROM_PROTOCOL_INFO), WSARecv, WSARecvFrom, WSASend, WSASendTo and WSASendMsg with scatter and gather, events (a low bit keeping the port's packet away), completion routines and completion ports (FILE_SKIP_COMPLETION_PORT_ON_SUCCESS), WSAGetOverlappedResult, CancelIo and CancelIoEx (cancelling one receive cancels every receive, as measured), a socket closed under its requests; WSAConnect; WSACreateEvent, WSASetEvent, WSAResetEvent, WSACloseEvent, WSAWaitForMultipleEvents, WSAHtonl and the rest of the byte-order calls. WSAEventSelect and WSAEnumNetworkEvents with the record kept by the kernel by Windows's rules (FD_READ and FD_ACCEPT again after a call that leaves more, FD_WRITE after a send that would block once all is acknowledged, FD_CONNECT and FD_CLOSE with their errors, accepted sockets inheriting the selection); WSAAsyncSelect, its messages posted by a helper thread of ws2_32 in Windows's order, each re-enabled by its call; WSAPoll; WSAIoctl (the extension functions, SIO_KEEPALIVE_VALS, FIONBIO, FIONREAD, SIOCATMARK, SIO_BASE_HANDLE and the BSP handles, SIO_ADDRESS_LIST_SORT in RFC 6724's order on an IPv6 socket, WSAEINVAL on an IPv4 one as on Windows); WSADuplicateSocketA/W into this or another process; WSAEnumProtocolsA/W (TCP and UDP over IPv4 and IPv6, with Windows's provider GUIDs); SO_UPDATE_ACCEPT_CONTEXT, SO_UPDATE_CONNECT_CONTEXT, SO_CONNECT_TIME. All of it over IPv4, IPv6 and dual-stack sockets (an IPv4 peer as an IPv4-mapped address). `mswsock.dll`: AcceptEx (always pending, the first data and both addresses in the buffer), GetAcceptExSockaddrs, ConnectEx (with data), DisconnectEx (TF_REUSE_SOCKET: the socket used again by AcceptEx or ConnectEx), TransmitFile (head, file from an offset, tail, TF_DISCONNECT), WSARecvMsg, WSASendMsg and WSARecvEx (MSG_PARTIAL), the extension functions apart from the named exports as on Windows; wsock32 forwards AcceptEx, GetAcceptExSockaddrs, TransmitFile, WSARecvEx and WSAAsyncSelect. Kernel control codes EVENT_SELECT, ENUM_EVENTS, ACCEPT_INTO, CONNECT_EX, DISCONNECT and KEEPALIVE_VALS, checked for hostile arguments | 7 C programs (`sockovl`, `sockevent`, `sockasync` with a window's log, `sockpoll`, `sockioctl` with a child process, `sockmsx`, `sockiocp` with an echo server on AcceptEx serving 32 clients at once, OPOS-METRIC `sockiocp_echo`) in all builds; `sockets_refuse_hostile_arguments` (`w32afd.exe`, the new codes); 1 `opos-net` host test (keep-alive times per connection) |
| iphlpapi and the network tools (Phase 6 piece 11) | `iphlpapi.dll`: GetAdaptersAddresses, GetAdaptersInfo, GetNetworkParams, GetIfTable2(Ex), GetIfEntry2(Ex), FreeMibTable, GetIpForwardTable2, GetBestRoute2, GetExtendedTcpTable and GetExtendedUdpTable (every table class, sorted or not, with the owning process), if_nametoindex and if_indextoname, ConvertInterfaceLuidToIndex/Name(A/W)/Guid/Alias, ConvertInterfaceIndexToLuid, ConvertInterfaceNameToLuid(A/W), ConvertInterfaceGuidToLuid, ConvertInterfaceAliasToLuid, IcmpCreateFile, Icmp6CreateFile, IcmpCloseHandle, IcmpSendEcho, IcmpSendEcho2(Ex) and Icmp6SendEcho2 (synchronous, with an event, with an APC), IcmpParseReplies, Icmp6ParseReplies, NotifyIpInterfaceChange and CancelMibChangeNotify2, with Windows's measured buffer-size rules, errors and last-error values; the kernel's control codes NET_STATE, NET_SOCKETS, NET_ECHO, NET_WAIT_CHANGE and NET_CONFIGURE (80-84), checked for hostile arguments. OpOS's own `ping.exe` (-t -a -n -l -f -i -w -4 -6, Ctrl+Break and Ctrl+C), `ipconfig.exe` (and `/all`) and `netstat.exe` (-a -n -o -p -r -e, an interval) on those calls. Settings' Network page: the first adapter's state, Automatic (DHCP) or Manual (address, mask, gateway) and DNS servers, checked, written where Windows keeps them, saved at once and applied at once; `settings /network dhcp` and `settings /network static ...` the same from a command line | 5 C programs (`iphlpadapt`, `iphlpif`, `iphlproute`, `iphlpsock`, `iphlpicmp`) matching Windows in all their builds; `sockets_refuse_hostile_arguments` (`w32afd.exe`, the five codes); 1 `opos-net` host test (a closed connection still recognised by its old id) and 4 more (echo TTL and hop limit, DHCP turned off and on); the GUI test (`terminal-ping`, `terminal-ipconfig`, `terminal-netstat`, `settings-network`, `settings-network-static`); the install test (a static address set through `settings /network static` is in use at once and again after a reboot) |
| IPv6 (Phase 6 piece 8) | `opos-net`'s IPv6 (`net/stack/src/ip6.rs`, `frag6.rs`, `nd.rs`, `stack/v6.rs`): RFC 8200's header chain and fragments (RFC 5722 overlaps dropped, RFC 7112's whole chain in the first fragment, atomic fragments), ICMPv6 (RFC 4443, errors rate-limited, never about an error), neighbour discovery (RFC 4861: the cache's five states with unreachability detection, routers, prefixes, redirects from the router only), SLAAC with DAD (RFC 4862; three probes as Windows, RFC 7217 identifiers from a secret kept in the registry, formed again up to three times), RDNSS (RFC 8106) to the resolver, MLDv2 reports, path MTU (RFC 8201), RFC 6724's source and destination selection, ::1; TCP and UDP over both families; AF_INET6 sockets through AFD and ws2_32, IPV6_V6ONLY on by default, IPv4-mapped addresses on dual-stack sockets; `ping` and `net` in the shell. `DisabledComponents` bit 0x10 turns it off | 37 `opos-net` host tests (18 scripted exchanges, IPv6 TCP between two stacks over a bad link, a million mutated packets each of ND/ICMPv6, extension headers and fragments), 10 network-step tests against the peer and slirp in both device orders, `sock6.c` in all builds, `dnsgai.c`'s IPv6 lines |
| DHCP client (Phase 6 piece 2) | RFC 2131 and 2132: DISCOVER with back-off (4, 8 ... 64 s, ±1 s), REQUEST, the offered address probed before use and DECLINEd on a conflict (ten seconds before trying again), renewal at T1 to the server and rebinding at T2 by broadcast (half the time left, at least 60 s), expiry, NAK, INIT-REBOOT with the last address when the link comes back or at boot; the subnet mask, routers, DNS servers, domain and lease times taken; the lease written where Windows writes it (`Tcpip\Parameters\Interfaces\{GUID}`: `DhcpIPAddress`, `DhcpSubnetMask`, `DhcpServer`, `DhcpDefaultGateway`, `DhcpNameServer`, `Lease`, `LeaseObtainedTime`, `T1`, `T2`, `LeaseTerminatesTime`), static `IPAddress`, `SubnetMask` and `DefaultGateway` read from there when `EnableDHCP` is 0. Each interface's identity as Windows keeps it: a key under the network class with `NetCfgInstanceId` (a random GUID), `NetLuidIndex` and `*IfType`, the connection's name, the LUID (type 6, indices from 32768; loopback type 24, index 0), the host name "OPOS". | DHCP host tests on simulated time; `net_dhcp_lease`, `net_arp_conflict`, `net_dhcp_lease_times`, `net_dhcp_init_reboot`, `net_slirp` in the network step |
| Disk drivers | AHCI (SATA), NVMe and virtio-blk. Interrupt completion, a 30 s timeout that stops the device before the buffer is released, scatter lists from any kernel buffer (unaligned ones bounced), 32-bit DMA bounce buffers, FLUSH. | `disks_read_write_flush` on each controller type |
| Partitions | GPT read and write with CRC checks and a fallback to the backup when the primary is damaged or unreadable; protective MBR; bounds on everything a table claims. | storage host tests, `volumes_partition_format_mount` |
| OpFS | The project's own file system: extents, NT times and attributes, case-insensitive case-preserving names, CRC-32C on metadata, an ordered-mode metadata journal, orphan list, bounded transaction steps with undo, read-only after a failed commit, torn-write-safe superblocks, recount and repair of free counts on mount, `fsck`. | storage host tests (model test, crash and torn-write tests, fault injection, crafted images), `files_on_every_volume`, `parallel_file_stress_and_remount`, `file_throughput`, power-cut test |
| FAT | FAT12, FAT16 and FAT32 with long names, read and write, formatting. Incremental table writes, 8.3 aliases, rename that cannot lose a file, bounded against damaged volumes. | storage host tests, `files_on_every_volume`, ftest on FAT |
| Volumes | OpFS and FAT volumes mounted at boot; drive letters with the boot disk's OpFS as `C:`; EFI system partitions without a letter; remount. | `volumes_partition_format_mount`, `parallel_file_stress_and_remount`, install test |
| File system calls (NT semantics) | `NtCreateFile`, `NtReadFile`, `NtWriteFile`, `NtQueryInformationFile`, `NtSetInformationFile`, `NtQueryDirectoryFile`, `NtFlushBuffersFile`. NT paths and relative opens, the six dispositions, share access, delete-pending and delete-on-close, rename (with replace), append-only handles, read-only files, DOS wildcards, information classes 4-9, 14, 16-18, 34, 35 (query) and 4, 10, 13, 14, 19, 20, 64, 65 (set). | ftest (12 groups) on OpFS and FAT |
| Installing and booting from disk | `install diskN yes` writes a GPT, a FAT32 EFI system partition with the boot files and an OpFS volume with the programs; the firmware boots the disk; the kernel makes that disk's OpFS `C:`. | install test |
| Executable images | PE32+ executables and DLLs (x64) from the initrd or from a disk, laid out into copy-on-write page templates, relocated when they cannot go at their preferred base (also images without a relocation table, unless RELOCS_STRIPPED). Every process that runs a program or loads a DLL shares its template: initrd images for the kernel's lifetime, disk images while any process or section uses them. Malformed images are rejected. A disk image's file cannot be written while it runs; once nothing uses it, it can be replaced and the next start reads the new file. | `user_hello_runs`, `image_pages_shared_between_processes`, `malformed_images_rejected`, `programs_run_from_disk`, `disk_program_released_while_volume_busy`, `disk_images_shared_between_processes`, loader.c |
| Processes and threads | Isolated address spaces, ring 3 through `syscall`/`sysret`, TEB at `gs:[0x30]` and PEB as on Windows, per-thread FPU/SSE/AVX state starting clean, exit codes, termination of processes and threads from inside or outside. Everything a process owned is freed when it exits, including its open files. | `address_spaces_are_isolated`, `user_memory_released_on_exit`, `exited_processes_are_freed`, `kill_before_first_run_is_not_lost`, `kill_reaches_waiting_threads`, `exit_status_never_still_active`, utest |
| Virtual memory (NT semantics) | Reserve (64 KiB granularity), commit, decommit, release and protect; demand paging; `PAGE_NOACCESS`; stacks that grow on demand with a guard page; a commit limit (`STATUS_COMMITMENT_LIMIT`). | utest, `memory_exhaustion_kills_only_the_process` |
| Shared memory and mapped files | Sections of memory (SEC_COMMIT, SEC_RESERVE committed through a view) and of files, named in `\BaseNamedObjects` (`Local\`; `Global\` is a separate name) or unnamed, shared between processes by name, by inherited and by duplicated handles; views with an offset, a size, a protection and a requested address; handle access and section protection limit the views as on Windows; copy-on-write views; `VirtualQuery` reports MEM_MAPPED views and SEC_RESERVE pages; `VirtualProtect` and `VirtualAlloc(MEM_COMMIT)` inside views. A file's mappings, `ReadFile` and `WriteFile` see each other's bytes at once; what views write reaches the file on `FlushViewOfFile`, `UnmapViewOfFile` and when the last mapping goes; a read-write mapping larger than the file extends it, a mapped file cannot shrink, the mapping keeps the file open with its share access. kernel32's `CreateFileMapping`, `OpenFileMapping`, `MapViewOfFile(Ex)`, `UnmapViewOfFile`, `FlushViewOfFile` with Windows's error codes. Memory sections and file pages are charged against the commit limit. | `memory_sections_shared_and_charged`, `file_sections_coherent_with_file_io`, shmem.c, filemap.c |
| System calls | 89 services with NT semantics and NTSTATUS results: processes and threads (create, suspended start, terminate, query), handles (close, duplicate across processes, flags), virtual memory, image, memory and file sections and their views (also flushing them), events, mutants, semaphores, timers, waits (single, multiple, signal-and-wait, thread alerts), files, volumes, devices, anonymous and named pipes, I/O completion ports, cancelling I/O, registry keys, system information and time, `NtContinue`/`NtRaiseException`. Every user pointer is checked and copied with SMAP enforced. | utest, ftest, the kernel object tests, the C programs (`duphandle.c` for handles across processes) |
| Handles and objects | NT-style handle tables (multiples of 4, pseudo-handles -1 and -2, the two low tag bits ignored) for processes, threads, events, mutants, semaphores, timers, files, devices, consoles, pipes, completion ports, sections and registry keys; inheritance and protection from closing; `NtDuplicateObject` between processes. | utest, ftest, sync.c, handletags.c, edges.c |
| User faults | Access violations, NX and W^X violations, privileged and illegal instructions, divide by zero, breakpoints, stack overflow, compatibility-mode attempts and memory exhaustion end only the faulting process, with the NTSTATUS Windows uses, when no handler takes them (next rows; boot programs, which have no ntdll, always end). | `user_faults_kill_only_their_process` (15 kinds), `memory_exhaustion_kills_only_the_process` |
| Windows programs | Unmodified console `.exe` files built with MSVC (`/MT`, `/MD`) and MinGW-w64 (MSVCRT, UCRT) run and print byte for byte what they print on Windows, with the same exit code. | 65 C and C++ programs, 252 builds |
| Software exceptions | `RaiseException` and `RtlRaiseException` with vectored exception handlers and vectored continue handlers (first/last order, a handler that continues ends the search, removing, also from inside a handler, raising inside a handler, other threads) and the top-level filter (`SetUnhandledExceptionFilter`). Handlers see the record and context as on Windows: only EXCEPTION_NONCONTINUABLE of the flags kept, EXCEPTION_SOFTWARE_ORIGINATE added, at most 15 arguments, the raiser's address and registers. Continuing resumes the raiser with its registers intact; continue handlers also run after the filter continues; an exception nothing takes ends the process with its code. | raise.c |
| `__try`/`__except` filters | After the vectored handlers, the frame search walks the stack from the raiser outwards and calls each function's language handler with a DISPATCHER_CONTEXT, before the top-level filter. ntdll's `__C_specific_handler` (exported by msvcrt, ucrtbase and vcruntime140 as forwarders) runs the `__except` filters around the frame's pc, innermost first: in nested `__try` blocks of one function, across functions, through frames without handlers, 41 levels of recursion, on other threads. Filters see the exception's record and context, reach their function's variables through the establisher frame, and may fix something and continue (EXCEPTION_CONTINUE_EXECUTION: continue handlers run, registers kept) or pass the exception on (EXCEPTION_CONTINUE_SEARCH); `__try` blocks that have ended are not asked, a filter's own `__try` takes an exception the filter raises. A filter continuing a noncontinuable exception gets STATUS_NONCONTINUABLE_EXCEPTION raised, which goes through the handlers again, as on Windows. The same holds with Microsoft's own `__C_specific_handler` linked into `/MT` programs. A filter that answers EXCEPTION_EXECUTE_HANDLER unwinds to its `__except` block (next row). | seh.c |
| Unwinding | `RtlUnwindEx`, `RtlUnwind`, `RtlRestoreContext` and `_local_unwind` in ntdll (kernel32, msvcrt, ucrtbase and vcruntime140 forward to them): the frames from the caller to the target frame are undone, each frame's unwind handler gets a DISPATCHER_CONTEXT (TargetIp, history table, ScopeIndex) and the record marked EXCEPTION_UNWINDING (EXCEPTION_TARGET_UNWIND at the target, EXCEPTION_EXIT_UNWIND for a null target), then the target frame resumes at the target address with RAX set and its registers intact. So an `__except` block runs after `GetExceptionCode()`/`GetExceptionInformation()` in its filter, with the stack unwound (100 levels of recursion, 2000 exceptions in a row, other threads); `__finally` blocks run on a normal exit, with `__leave`, on `return`, `goto`, `break` and `continue` (through `_local_unwind`), and while an exception unwinds, innermost first, with `AbnormalTermination()` as on Windows, across functions and several to a function; a `__try` inside a `__finally` takes its own exception; an exception nothing takes unwinds the frames (their `__finally` blocks run after the top-level filter) before the process ends with its code. The same holds with Microsoft's own `__C_specific_handler` in `/MT` programs (it calls kernel32's `RtlUnwindEx`). `setjmp`/`longjmp` work with all four toolchains: values (0 becomes 1), registers kept in callee-saved registers, the stack and the SSE control register, out of 1000 levels of recursion, to an outer one of two buffers; with MSVC `longjmp` unwinds, running `__finally` blocks in between. | unwind.c, longjmp.c |
| CPU exceptions | The processor's exceptions reach the program's handlers as on Windows: the kernel writes the CONTEXT and EXCEPTION_RECORD on the thread's stack and continues it at ntdll's `KiUserExceptionDispatcher`, whose unwind information (the same codes as Windows', a machine frame below the saved context) leads the frame search and the unwinder back into the faulting code. Vectored handlers, `__except` filters, `__except` blocks, `__finally` blocks and the top-level filter see the faulting instruction's record and context: access violations (read, write, execute in a data page, a call through a null pointer, with ExceptionInformation 0/1/8 and the address), integer divide by zero, `ud2`, `__debugbreak` (one parameter, BREAKPOINT_BREAK, rip at the `int3`), single-step traps (the trap flag is clear in the context the handlers see; a handler sets it again for another step), in the faulting function or below it, across `__finally` blocks (AbnormalTermination() true), on other threads, with the registers kept across the unwind. A filter or vectored handler may change the context and continue (point a register at valid memory, step over a divide or a breakpoint). A fault nothing takes unwinds the frames and ends the process with the fault's status, also with no filter set. | faults.c (MSVC), faultvec.c (all four builds) |
| C++ exceptions | `throw` and `catch` work in MSVC `/MT` programs (`/EHsc`: Microsoft's own `__CxxFrameHandler4` and `_CxxThrowException` linked into the program), MinGW g++ `-static` programs (libgcc's SEH unwinder with `__gxx_personality_seh0` and libstdc++), which need only ntdll's exception functions, and MSVC `/MD` programs, which use OpOS's `vcruntime140.dll` (`_CxxThrowException`, `__CxxFrameHandler3`, run-time type information, the exception classes the runtime throws itself) and `vcruntime140_1.dll` (`__CxxFrameHandler4`, which forwards to vcruntime140's one copy) with Microsoft's `msvcp140.dll`: the programs are tested built both with the current table layout (FH4) and the older (`/d2FH4-`, FH3), against the same output. `RtlRestoreContext` with a STATUS_UNWIND_CONSOLIDATE record runs the callback in ExceptionInformation[0] on the current stack (the unwound frames stay, so the exception object is intact) behind a machine frame holding the resumed context's rip and rsp and with its non-volatile registers loaded: that is how a catch block runs, and an exception thrown in it continues the search in the resumed function (40 catch blocks active at once, a throw leaving through all of them). `RtlUnwindEx` keeps the record's code while the frames' handlers run, as Windows does (libgcc's handlers run cleanups only for their own codes). Covered, byte for byte against Windows: catch by value, reference, base class (also the second base of multiple inheritance and a sliced copy), pointer and `...`; the first matching handler; `throw;` and `throw e;`; a throw in a catch block, with and without an inner try; nested functions with handlers for other types; 2000 throws in a row; 150 frames deep; destructor order while unwinding (locals, members, array elements, base classes, `new` with `operator delete`, temporaries, function-try-blocks, a destructor that throws and catches inside while unwinding, `std::uncaught_exceptions`); the exception object's copies and its lifetime; the standard exceptions (`bad_alloc`, `bad_cast`, `bad_typeid`, `out_of_range`, `length_error`); `std::exception_ptr`, `rethrow_exception`, `make_exception_ptr`, nested exceptions; `std::thread`, `std::mutex`, `std::promise` and `std::packaged_task` carrying exceptions between threads (MSVC through `_beginthreadex`, MinGW through winpthreads), and `std::async` (MSVC on the Windows thread pool, MinGW on threads) with exceptions thrown deep in the task, nested, rethrown and carried by `exception_ptr` through the future, deferred tasks, shared futures and a hundred tasks at once; exceptions in several threads at once; `std::terminate` for an uncaught exception, a `noexcept` violation and a throw during unwinding, with the default handler (exit code 3 with MinGW's msvcrt, 0xC0000409 otherwise) and with `std::set_terminate`; with MSVC, a C++ exception through `__try`/`__finally` (abnormal termination) and `__except` (code 0xE06D7363, the C++ runtime's four arguments) and a `__try` in a catch block. What the runtimes needed besides: the per-thread terminate handler (`set_terminate`, `_get_terminate`; the UCRT's default handler is `abort`), `_callnewh` and `_set_new_handler`, the functions msvcp140.dll imports of the C runtime (`lgamma`, `_dclass`, `powf`, `wcscpy_s`, `_fsopen` and so on; the ones that need support OpOS has not got, such as wide file names and locale time names, fail with ENOSYS) and of kernel32 (links, `GetFileInformationByHandle`, ... fail with ERROR_CALL_NOT_IMPLEMENTED, `GetCurrentProcessorNumber` answers 0), and for the two runtimes that carry their own C++ code: `_beginthreadex`, `_endthreadex`, `mbrtowc`, `wcrtomb`, `mbsrtowcs`, `_assert`, `_wassert` and `rand_s` in the C runtimes (`rand_s` through advapi32's `SystemFunction036`), and in kernel32 `LocalAlloc`/`LocalReAlloc`/`LocalSize`/`LocalFree`, `FormatMessageA` for 38 common system errors (texts measured on Windows), `OpenProcess` for the process itself, `GetProcessAffinityMask`, `GetThreadPriority` and `FreeLibraryAndExitThread`. | cxxthrow.cpp, cxxunwind.cpp, cxxptr.cpp, cxxthread.cpp, cxxasync.cpp (MSVC `/MT` and `/MD` both ways, MinGW MSVCRT and UCRT), cxxseh.cpp (MSVC), cxxterminate.cpp, cxxnoexcept.cpp, cxxhandler.cpp, cxxmsvcp.cpp (`/MD`), cxxrt.c, assertfail.c, k32cxx.c |
| DLL loader (ntdll) | Imports by name and ordinal, API set names, export forwarders (target initialised), static TLS in every thread (also for DLLs loaded later), TLS callbacks, `DllMain` in dependency order, `LoadLibrary`/`FreeLibrary` with reference counts and unloading, failed loads undone, `GetProcAddress`, `LoadLibraryEx` flags (data file, image resource, no references, altered and `LOAD_LIBRARY_SEARCH_*` search paths), `AddDllDirectory`, `SetDllDirectory`, the PEB's module lists. | `windows_program_with_imports_runs`, loader.c, ldrpaths.c, tlsslots.c |
| Process start | `CreateProcessW/A` with program search, command line and environment checks as on Windows, inherited handles, standard handles given or inherited from the parent, `WaitForSingleObject` on processes, exit codes; `ExitProcess` ends the other threads before DLL detach. | pipes.c, stdhandles.c, cmdline.c, args.c, edges.c, loader.c |
| Process information | Every thread's processor time is exact, split into user and kernel time at the mode changes (TSC); process and thread ids from one counter in steps of 4 as Windows's; handles keep the access they were granted. `OpenProcess` (any process, query, terminate and synchronize rights checked as Windows checks them, ids 0 and 4 refused as there), `TerminateProcess` on another process, `GetProcessTimes`, `GetThreadTimes`, `GetSystemTimes`, `K32EnumProcesses`, `K32GetProcessMemoryInfo`, `K32GetPerformanceInfo`, `GlobalMemoryStatusEx`, `QueryFullProcessImageName` (Win32 and native paths), `K32GetProcessImageFileName`, `K32GetModuleFileNameEx`; `psapi.dll` forwarding to them; `NtQuerySystemInformation` SystemBasicInformation, SystemPerformanceInformation, SystemProcessInformation (Windows's entries, thread entries and extension, its order, the idle and System processes) and SystemProcessorPerformanceInformation with the lengths Windows accepts; `NtQueryInformationProcess` times, VM counters, image names and the image's information (SECTION_IMAGE_INFORMATION, from its headers); `NtQueryInformationThread` times. | `procinfo`, `cputimes`, `procimage` (compared with Windows) |
| Synchronisation objects | Events, mutants (recursive, abandoned), semaphores, waitable timers, process and thread objects, file objects (disk files, pipe ends, console output, NUL: signaled when an I/O on them completes), completion ports (signaled while packets wait); waits on one or up to 64 objects (any or all, atomically), signal-and-wait, timeouts; named objects in `\BaseNamedObjects` with Windows's errors. Threads (suspended at creation too), `TerminateThread`, TLS and fiber-local slots. | 9 kernel object tests, sync.c, tlsslots.c |
| APCs and suspension | `QueueUserAPC` and `NtQueueApcThread` queue a routine and three arguments to a thread of the calling process. They run when that thread waits alertably (`SleepEx`, `WaitForSingleObjectEx`, `WaitForMultipleObjectsEx`, `SignalObjectAndWait`: WAIT_IO_COMPLETION, and before the objects are looked at, as on Windows 10), in `NtTestAlert`, and for a thread created suspended before its start routine; in order, with the CONTEXT as the routine's fourth argument, in ntdll's `KiUserApcDispatcher` (a stack walk from the routine goes on into the waiting code). Waitable timers take a completion routine (queued to the thread that set the timer, one at a time, after the timer is signaled: a thread waiting alertably for the timer takes it, and the routine runs at its next alertable wait). `SuspendThread` and `ResumeThread` count up to `MAXIMUM_SUSPEND_COUNT` (127) for threads of the calling process: a suspended thread gets no processor time (also one that was running), takes no object or completion packet in a wait until it is resumed (another thread waiting at the port gets the packet), does not time out meanwhile (once resumed it takes an object signaled while it was suspended), and can be killed, which resumes it; `CREATE_SUSPENDED` works for `CreateThread` and for `CreateProcess` (resumed through the thread handle it returns). | 2 kernel tests (a suspended busy thread, a Windows program's APCs), apc.c, suspend.c |
| Thread pool | The user-mode pool of ntdll (`Tp*`) behind kernel32's `CreateThreadpool`, `CreateThreadpoolWork`/`SubmitThreadpoolWork`/`WaitForThreadpoolWorkCallbacks` (with and without cancelling)/`CloseThreadpoolWork`, `TrySubmitThreadpoolCallback`, `QueueUserWorkItem`, timers (one-shot, periodic, stopped, a due time in the past, `SetThreadpoolTimerEx`), waits (signaled, timed out, cancelled, more than 64 at once, `SetThreadpoolWaitEx`), cleanup groups (members closed with and without cancelling, the cancel callback), callback environments (pool, group, priority) and what a callback leaves to the pool (`SetEventWhenCallbackReturns`, `ReleaseSemaphoreWhenCallbackReturns`, `ReleaseMutexWhenCallbackReturns`, `LeaveCriticalSectionWhenCallbackReturns`, `FreeLibraryWhenCallbackReturns`, `DisassociateCurrentThreadFromCallback`, `CallbackMayRunLong`). Work objects take turns and run in the order Windows runs them (three priorities); a pool starts a worker per processor at once and one more whenever its queue makes no progress for 40 ms (callbacks that wait for each other finish), up to 500. MSVC's `std::async` runs on it, with an exception crossing the future. | tpool.c, cxxasync.cpp |
| Calendar time | `FileTimeToSystemTime`, `SystemTimeToFileTime` (the first and last days, leap days, dates that do not exist), `GetSystemTime`, `GetLocalTime` (there are no time zones: UTC) and `GetSystemTimeAdjustment`. | caltime.c |
| Pipes | Named pipes (`CreateNamedPipe`, byte and message pipes, several instances, `ConnectNamedPipe`, `DisconnectNamedPipe`, `WaitNamedPipe` (which fails with ERROR_FILE_NOT_FOUND if the pipe goes away meanwhile; its name is then free for a new pipe), clients opening `\\.\pipe\name`, `PeekNamedPipe`, `TransactNamedPipe`, `CallNamedPipe`, `GetNamedPipeInfo`, `Get`/`SetNamedPipeHandleState`) in one process and between processes, with each state's errors as on Windows (listening, connected, closing, disconnected), message and byte read modes, and the buffer quota (writes wait until what is queued up to their end fits; their data is readable at once). Anonymous pipes are unnamed instances of the same kind, as on Windows: blocking reads and writes, the end of the data, writes without a reader, inherited ends. | `anonymous_pipes_quota_and_end`, `named_pipes_messages_and_states`, npipes.c, pipeproc.c, pipes.c, filter.c, crtedges.c |
| Overlapped I/O | `ReadFile`/`WriteFile` with an OVERLAPPED on handles opened with FILE_FLAG_OVERLAPPED (disk files: done at once but reported pending, as Windows reports them; pipes: pending until data or room comes), completion through the OVERLAPPED's event or the file handle, `GetOverlappedResult(Ex)` (with Windows's alertable waits), `HasOverlappedIoCompleted`, `ReadFileEx`/`WriteFileEx` completion routines (APCs to the thread that started the I/O), `CancelIo` (the calling thread's I/O), `CancelIoEx`; a thread's I/O is cancelled when it ends, unless its file is bound to a completion port. An error returned at once (a read past the end of a file or of NUL) is no completion: no routine runs and no packet is queued; the status block and the event are written on a handle opened for synchronous I/O only. | `file_objects_signal_on_completion`, overlapped.c, ioapc.c, npipes.c |
| Completion ports | `CreateIoCompletionPort` (for handles opened for overlapped I/O, as on Windows), `GetQueuedCompletionStatus(Ex)` (several threads, alertable waits), `PostQueuedCompletionStatus`, `SetFileCompletionNotificationModes` (skip on success, skip the file event), events with their low bit set, and Windows's order of notifications: an I/O that completes later on a file bound to a port without an event has its OVERLAPPED written and its file signaled when the packet is taken; a short message read reports pending. | `completion_ports_queue_packets`, iocp.c, overlapped.c |
| Windows console | Consoles are kernel objects (`kernel/src/wincon`) whose screen buffers follow Windows's rules (`opos-console`, shared with kernel32): output (`WriteConsole`, also of more than 32,768 characters, and `WriteFile` on console handles) with Windows's wrapping, processed and raw output, VT sequences (ENABLE_VIRTUAL_TERMINAL_PROCESSING: cursor movement, erasing, inserting and deleting, SGR matched to the 16 colours as Windows matches it, scroll margins, the saved cursor, titles, the alternate screen, which a Terminal's resizing resizes, and the main screen with it); `SetConsoleCursorPosition`, `Get`/`SetConsoleCursorInfo`, `FillConsoleOutputCharacter`/`Attribute`, `Read`/`WriteConsoleOutput(Character|Attribute)` (since Phase 6 piece 10c the rectangles `ReadConsoleOutput` and `WriteConsoleOutput` take and refuse as Windows does: 1074 of 1082 measured cases, the rest listed under limitations), `ScrollConsoleScreenBuffer` (clipping, fills), `SetConsoleScreenBufferSize`, `SetConsoleWindowInfo`, `GetLargestConsoleWindowSize`, `Get`/`SetConsoleScreenBufferInfo(Ex)`, `SetConsoleTextAttribute`, more screen buffers (`CreateConsoleScreenBuffer`, `SetConsoleActiveScreenBuffer`), titles (`Get`/`SetConsoleTitle`), `GetConsoleProcessList`, `GetConsoleWindow`; input (`ReadConsole`, `ReadConsoleInput`, `PeekConsoleInput`, `WriteConsoleInput`, `FlushConsoleInputBuffer`, line, echo and raw modes, `CONIN$`/`CONOUT$`); `AllocConsole` while attached (refused), `FreeConsole`, `AttachConsole` (by process id and to the parent); CreateProcess's CREATE_NEW_CONSOLE (a new console in a Terminal window), CREATE_NO_WINDOW, DETACHED_PROCESS and CREATE_NEW_PROCESS_GROUP; Ctrl+C and Ctrl+Break to handlers on a new thread (from the Terminal or `GenerateConsoleCtrlEvent`, to the console or one process group; ignoring Ctrl+C is inherited by children) or ending the process with STATUS_CONTROL_C_EXIT. | 6 C programs compared with Windows (`conout`, `conscroll`, `convt`, `conbufs`, `conctrl`, `conattach`), 23 `opos-console` host tests, `console_input_modes`, shell session (`w32conin.exe`), stdin.c, GUI test (the Terminal scenes) |
| Registry | Windows-format hive files on the installed disk (saved atomically, lazily and on flush), volatile when booted from the ISO; `Nt*Key` services; advapi32's `Reg*` functions, ANSI and wide, with Windows's sizes, terminators and error codes; predefined keys; shell command `reg`. | registry kernel tests, registry.c, hive host tests (with Windows), install and power-cut test |
| kernel32 | Files and directories (`CreateFile`, `ReadFile`/`WriteFile` also with an OVERLAPPED, `FindFirstFile` with DOS wildcards, attributes, `SetFilePointer`, `MoveFileEx` (across volumes with MOVEFILE_COPY_ALLOWED), `CopyFile(Ex)` with its progress routine, `SetFileTime`, `GetFileTime`, `DeleteFile`), paths and DOS device names, environment, command line (code page 1252), heaps and virtual memory, code page conversion (1252, 437, 850, 20127, 28591, UTF-8), `CompareString` and `LCMapString` sort keys as Windows makes them (weights measured; French, Spanish and Swedish orders), system time and system information, error codes as Windows maps them. | files.c, findfiles.c, fileattrs.c, filepointer.c, copyfile.c, filetime.c, handletags.c, edges.c, moreedges.c, sysinfo.c, memory.c, `opos-rtl` host tests |
| Resources | ntdll's `LdrFindResource_U`, `LdrFindResourceDirectory_U`, `LdrAccessResource`; kernel32's `FindResource(Ex)`, `LoadResource`, `SizeofResource`, `LockResource`, `FreeResource` and `EnumResourceTypes`/`Names`/`Languages` (A, W, Ex) on the program, on DLLs and on modules loaded as data files or image resources: names without case, `"#123"` as Windows reads it, language fallbacks, enumeration order, Windows's error codes. user32.dll's `LoadStringW`/`LoadStringA` (also the read-only pointer of a buffer size 0); version.dll's `GetFileVersionInfoSize(Ex)`, `GetFileVersionInfo(Ex)` and `VerQueryValue` (A and W, the ANSI copies, short buffers). C test programs may carry an `.rc` file (rc.exe, windres). | resources.c (with resdll.dll, resnone.dll), `opos-rtl` host tests against the real ntdll, kernel32 and version.dll |
| C runtimes | `msvcrt.dll`, `ucrtbase.dll` (with the `api-ms-win-crt-*` names), `vcruntime140.dll` (its C++ runtime is in the row above) and `vcruntime140_1.dll`: start-up and argv as each runtime splits it, stdio with text mode and both runtimes' FILE layouts, printf (msvcrt and UCRT output, legacy and standard rounding), the scanf family (msvcrt's variadic functions with their `_s` and `_l` forms, the UCRT's `__stdio_common_v*scanf` with its option bits: each runtime's EOF results, overflow, size prefixes, float syntax and rounding, `_s` buffer sizes), strtod and strtol, the math library (also the C99 functions and the float and long double forms the UCRT exports, with each runtime's errno, `_matherr` and NaN rules), strings, locales (eleven: `setlocale` names, aliases and composite strings, `localeconv`, the code page's character classes and case maps, collation and `strxfrm` keys as Windows makes them, multibyte conversions with best fit, the decimal point in printf, scanf and strtod, `_create_locale` and the `_l` functions), qsort/bsearch, malloc, environment, errno as each runtime sets it. | format.c, numbers.c, math.c, math99.c, scanf.c, locale.c, strings.c, memory.c, files.c, stdin.c, crtedges.c, moreedges.c, hello.c, `opos-rtl` differential host tests |
| Input | PS/2 and USB keyboards (US layout, shift, caps, ctrl) and COM1 serial, merged into one input stream for the shell; while a compositor owns the display the keyboard's keys go only to the raw input queue. | `keyboard_scancode_translation`, `injected_input_arrives_in_order`, `usb_injected_input_arrives_in_order` and the shell session |
| PS/2 mouse | The i8042's auxiliary port (IRQ 12): the controller's second port found by its configuration, the mouse reset and switched into the IntelliMouse mode (device ID 3, four-byte packets with the wheel), 100 reports per second, 1:1 scaling. Packets are decoded into motion (nine-bit deltas with overflow, positive down), button transitions (left, right, middle) and wheel turns (120 per notch, positive away from the user); after a lost byte the driver finds the start of the next packet. | `raw_input_ring_and_ps2_decoding`, `injected_input_arrives_in_order`, GUI test |
| USB (xHCI) | `kernel/src/drivers/usb/`: xHCI controllers found by PCI class, taken over from the firmware (USB Legacy Support), reset and started with a command ring, one event ring on MSI-X (MSI if there is none) and one-page transfer rings; USB 2 and USB 3 ports told apart by the Supported Protocol capabilities. Ports reset (USB 2) or trained (USB 3), devices given slots and addresses, EP0's packet size corrected from the device descriptor, strings read, the first configuration set. Control transfers (stalls reset the endpoint), bulk transfers (one TD each, cut at 64 KiB boundaries, ended by a short packet; halts cleared on both sides), interrupt IN pipes re-armed from the interrupt handler and restarted by the `usb` thread after three errors in a row (CLEAR_FEATURE(ENDPOINT_HALT) after a stall). USB 2 hubs: hub descriptor, port power, status change pipe, port reset with debounce, route strings and transaction translators for full and low speed devices behind high speed hubs. Devices unplugged (also behind a hub) are detached with everything behind them and their slots freed; plugged-in devices are enumerated. | `usb_devices_enumerated`, `usb_devices_come_and_go` |
| USB mass storage | `kernel/src/drivers/usb/storage.rs` and `scsi.rs`: interfaces of class 8, subclass 6 (SCSI), protocol 50h (bulk-only). CBW, data and CSW, one command at a time per device through a 128 KiB bounce buffer, with the transport's error handling (a stalled data stage or CSW cleared, the reset recovery for everything else); GET MAX LUN, INQUIRY, TEST UNIT READY, READ CAPACITY (10) and (16), READ and WRITE (10) and (16), SYNCHRONIZE CACHE, REQUEST SENSE after a failed command (UNIT ATTENTION retried, NOT READY waited for, addresses past the end refused). Each unit is a block device whose volumes are mounted when the device is enumerated; unplugged, it fails its requests at once and its volumes leave the list; plugged back in, it takes its old disk number with a new object and its volumes are mounted again. | every disk test on QEMU's `usb-storage`, `usb_storage_commands`, `disk_speeds_compared`, `usb_disk_unplugged_and_back` |
| USB HID | Boot keyboards (reports compared with the last one and turned into set 1 make and break codes with E0 and E1 prefixes, as the PS/2 keyboard gives them; typed into the shell while no compositor owns the display); mice and tablets through their report descriptor (a parser for main, global and local items, push and pop, report IDs, usage ranges and extended usages; up to five buttons, X and Y, relative or absolute, and the wheel), boot-protocol mice when the descriptor cannot be used. Absolute positions are scaled to 0..65535 and queued as absolute moves; events carry the USB device tag. | `usb_hid_reports_decode`, `usb_injected_input_arrives_in_order`, GUI test (moves through the USB mouse) |
| Raw input queue | Every key (set 1 scan code, make or break, E0/E1 prefixes) and every mouse packet or USB pointer report becomes a 32-byte event with a TSC time stamp and a sequence number, in a ring of 1,024 that drivers push into from their interrupt handlers. Readers keep their own positions and see lost events as gaps. `SendInput`, `keybd_event` and `mouse_event` add injected events to it. | `raw_input_ring_and_ps2_decoding`, `injected_input_arrives_in_order`, `usb_injected_input_arrives_in_order`, `compositor_owns_and_presents_to_the_display`, GUI test |
| Windows and messages | The kernel half of the window manager (`kernel/src/gui/wm.rs`, `queue.rs`, `atom.rs`) and `user32.dll` over `win32u.dll` (28 `NtUser*` services). Window classes: `RegisterClass(Ex)`, `UnregisterClass`, `GetClassInfo(Ex)`, class longs and words with extra bytes, `GetClassName`, local and `CS_GLOBALCLASS` classes, class names sharing numbers with `RegisterWindowMessage`. Windows with global HWNDs: `CreateWindowEx` (A and W) with Windows's message order (WM_GETMINMAXINFO, WM_NCCREATE, WM_NCCALCSIZE, WM_CREATE, WM_SIZE/WM_MOVE, WM_PARENTNOTIFY, WM_SHOWWINDOW), the styles Windows adds, default and clamped sizes, message-only windows, failing WM_NCCREATE/WM_CREATE; `DestroyWindow` (owned windows first, WM_DESTROY parents first, WM_NCDESTROY children first, from the owning thread only). `GetWindow`, `GetParent`, `GetAncestor`, `IsChild`, `GetDlgItem`, `SetParent`, owners, `EnumWindows`/`EnumChildWindows`/`EnumThreadWindows`, `FindWindow(Ex)`; the `Get`/`SetWindowLong(Ptr)` family with WM_STYLECHANGING/WM_STYLECHANGED and subclassing (procedures of the other character set shown as handles, `CallWindowProc`); window text (sent as WM_GETTEXT/WM_SETTEXT within a process, read directly across processes), properties (`SetProp`, `GetProp`, `RemoveProp`, `EnumProps(Ex)`); rectangles, `MoveWindow`/`SetWindowPos` with their WM_WINDOWPOSCHANGING/WM_NCCALCSIZE/WM_WINDOWPOSCHANGED, z-order of siblings, `ClientToScreen`, `MapWindowPoints`, `AdjustWindowRectEx` and the frame metrics of 96 DPI (also the older frames of pre-Vista programs); since piece 7 minimizing, maximizing and restoring (`ShowWindow`'s commands, WM_SYSCOMMAND SC_MINIMIZE, SC_MAXIMIZE and SC_RESTORE from the caption buttons, a double click on the caption) in Windows's message order with WM_GETMINMAXINFO, WM_QUERYOPEN and WM_SIZE's kind, `IsIconic`, `IsZoomed`, `Get`/`SetWindowPlacement`, and the non-client metrics of `GetSystemMetrics` and `SystemParametersInfo`; since piece 8 the topmost band of the z-order (WS_EX_TOPMOST, HWND_TOPMOST, HWND_NOTOPMOST), `RegisterHotKey` and `UnregisterHotKey` (checked before a key reaches the foreground thread; the Win key alone), `RegisterShellHookWindow` and `DeregisterShellHookWindow` (HSHELL_WINDOWCREATED, HSHELL_WINDOWDESTROYED, HSHELL_WINDOWACTIVATED, HSHELL_REDRAW), the work area (SPI_SETWORKAREA, SPI_GETWORKAREA, the metrics that follow it, maximizing into it), the foreground for the thread that got the last input event, and snap tiling in DefWindowProc for every top-level window with a sizing frame: a caption dragged to an edge or corner (a preview shows where), a maximized or snapped window dragged back out, Win+arrow keys (WM_SYSCOMMAND SC_SNAP, OpOS's own code), `GetWindowPlacement` of a snapped window as on Windows. Per-thread queues: `PostMessage`, `PostThreadMessage`, `PostQuitMessage`, `GetMessage`/`PeekMessage` with Windows's filters and order (WM_QUIT last), `GetQueueStatus`, timers (`SetTimer`/`KillTimer`, TIMERPROC through `DispatchMessage`), `SendMessage`, `SendMessageTimeout`, `SendNotifyMessage`, `SendMessageCallback`, `InSendMessage(Ex)`, `ReplyMessage`, sent messages handled only in `GetMessage`/`PeekMessage`/`SendMessage` as on Windows, `MsgWaitForMultipleObjects(Ex)`, `WaitMessage`; between processes the data lParam points at is copied both ways. `DefWindowProc` for the messages these send. | 13 C programs compared with Windows (`wndclass`, `wndcreate`, `wndtree`, `wndlong`, `wndpos`, `msgqueue`, `msgsend`, `msgproc`, `msgsetting`, `msgwake`, `ncmetrics`, `wndminmax`, `wndtopmost`), `atom_tables_count_and_compare`, `windows_and_messages_from_user_mode`, `gui_calls_touch_only_their_own`, 4 `opos-winabi` host tests and the GUI test's shell scenes (snap tiling) |
| Window surfaces and painting | Each visible top-level window has a surface (`kernel/src/gui/paint.rs`): a memory section of 32-bit pixels the size of its window, mapped into its process; a resize gives a new one, into which user32 copies the pixels that stay; child windows draw into their top-level window's surface, clipped. Update regions per window in the kernel with Windows's rules: `InvalidateRect`, `InvalidateRgn`, `ValidateRect`, `ValidateRgn`, `GetUpdateRect` and `GetUpdateRgn` (also erasing), `UpdateWindow` (children too, parents first), `RedrawWindow` (RDW_INVALIDATE, VALIDATE, ERASE, NOERASE, FRAME, NOFRAME, INTERNALPAINT, NOINTERNALPAINT, ALLCHILDREN, NOCHILDREN, ERASENOW, UPDATENOW); WM_PAINT from `GetMessage`/`PeekMessage` after posted messages and before timers; `BeginPaint`/`EndPaint` with WM_NCPAINT and WM_ERASEBKGND, `fErase`, `rcPaint` and the clip region; children invalidated through their parent with their frames and erasing; what showing, hiding, moving and sizing windows invalidate and erase at once (a moved child keeps its pixels, its parent erases what it uncovered). DCs: `GetDC`, `GetDCEx` (DCX_WINDOW, CACHE, CLIPCHILDREN, CLIPSIBLINGS, PARENTCLIP, EXCLUDERGN, INTERSECTRGN, EXCLUDEUPDATE, INTERSECTUPDATE, USESTYLE; the region given is the system's), `GetWindowDC`, `ReleaseDC` with Windows's results and errors, `WindowFromDC`, CS_OWNDC, CS_CLASSDC and CS_PARENTDC (the parent's whole client area, also under a parent with WS_CLIPCHILDREN, as the standard controls need); `GetDCOrgEx` and `GetRandomRgn` on window DCs. DefWindowProc's WM_ERASEBKGND (the class brush, `COLOR_*` + 1 values) and WM_PAINT; `GetSysColor` and `GetSysColorBrush` with Windows 11's colours; `FillRect`, `FrameRect`, `InvertRect` and the rectangle functions (`SetRect`, `InflateRect`, `IntersectRect`, `UnionRect`, `SubtractRect`, `PtInRect` and the rest). What gdi32 draws into a surface goes to the kernel as damage rectangles in batches (at `ReleaseDC`, `EndPaint`, `GdiFlush` and message calls), and on to the compositor with the scene. | `wndpaint` (compared with Windows, also the pixels), `wndparentdc`, GUI test (`windows`, `windows-moved`) |
| Input routing | The raw input thread (`kernel/src/gui/router.rs`) routes every event of the raw input queue in order: keys as virtual keys of the US layout to the foreground thread's focus window (WM_KEYDOWN/WM_KEYUP, WM_SYSKEYDOWN/WM_SYSKEYUP with Alt and for F10, to the active window when there is no focus), with Windows's lParams and the asynchronous key state; mouse moves, buttons (left, right, middle, X1, X2) and both wheels to the window that captured the mouse, else to the window under the cursor; a move replaces one still waiting for the same window, and a key repeat adds to the repeat count of its key-down still waiting, as on Windows. user32 finishes each mouse message when the thread takes it, in Windows 11's order: WM_NCHITTEST (HTTRANSPARENT passes it to the window below), WM_PARENTNOTIFY, WM_MOUSEACTIVATE and activation by a click, WM_SETCURSOR, then the client or non-client message, double clicks with CS_DBLCLKS. DefWindowProc's hit test for every frame style (with fixed frames' HTCLIENT islands and the size box), its WM_SETCURSOR and WM_MOUSEACTIVATE answers, WM_RBUTTONUP to WM_CONTEXTMENU, moving and sizing windows by caption, borders and corners (WM_SYSCOMMAND SC_MOVE/SC_SIZE, WM_ENTERSIZEMOVE, WM_MOVING/WM_SIZING, WM_EXITSIZEMOVE, the window's contents following, Esc), caption buttons, Alt+F4 (for real input only), SC_KEYMENU for Alt, F10 and WM_SYSCHAR. `SetCapture`, `ReleaseCapture`, `GetCapture`, `TrackMouseEvent` (leave and hover, client and non-client), `WindowFromPoint`, `ChildWindowFromPoint(Ex)`, `RealChildWindowFromPoint`, `GetCursorPos`, `SetCursorPos`, `GetCursorInfo`, `GetLastInputInfo`, `GetDoubleClickTime`, `SystemParametersInfo`'s input values. Keys: `TranslateMessage` (WM_CHAR, WM_SYSCHAR, VK_PACKET), `GetKeyState`, `GetAsyncKeyState`, `Get`/`SetKeyboardState`, `MapVirtualKey(Ex)`, `ToUnicode(Ex)`, `ToAscii(Ex)`, `VkKeyScan(Ex)`, `GetKeyNameText`, `GetKeyboardLayout(List/Name)`, `GetKeyboardType`, `keybd_event`; `SendInput` and `mouse_event`. | `inhit`, `inkeys`, `insend` (compared with Windows), `indrag` (compared on a host that drags whole windows), `raw_input_ring_and_ps2_decoding`, `windows_and_messages_from_user_mode`, GUI test (`wininput`) |
| Activation and focus | The kernel keeps each thread's active and focus window and the foreground window; user32 sends WM_NCACTIVATE, WM_ACTIVATE, WM_ACTIVATEAPP (to every top-level window of the threads concerned, in z-order), WM_SETFOCUS and WM_KILLFOCUS in Windows 11's order from `ShowWindow` and `ShowWindowAsync` (SW_HIDE, SW_SHOWNORMAL, SW_SHOW, SW_SHOWNOACTIVATE, SW_SHOWNA, and since piece 7 the commands that minimize, maximize and restore: the activation handed on and back as Windows does), `SetWindowPos`, `SetActiveWindow`, `SetForegroundWindow`, `BringWindowToTop`, `SetFocus` (refused for another thread's window), `DestroyWindow` and hiding the active window (activation goes to its owner, else to the next activatable window below it in the z-order); `GetActiveWindow`, `GetFocus`, `GetForegroundWindow`. SW_SHOWNA brings the window to the top without activating it, SW_SHOWNOACTIVATE leaves its place. The z-order of top-level windows; WM_WINDOWPOSCHANGED's flags as Windows reports them (0x10000000 when a top-level window appears, 0x20000000 when it goes, SWP_NOCLIENTSIZE and SWP_NOCLIENTMOVE). DefWindowProc's WM_ACTIVATE gives the focus to the window; its WM_NCACTIVATE redraws the caption in the state it is given. | `wndshow` (compared with Windows) |
| Standard controls | user32's `Button` (push buttons, default, check boxes, three-state, radio buttons with their groups, group boxes, owner-drawn, BS_NOTIFY), `Static` (text with its alignments and ellipses, icons and bitmaps from resources, rectangles, frames, etched lines, owner-drawn, SS_NOTIFY), `Edit` (single and multi-line, word wrap, the format rectangle and margins, selections by keys and mouse, scrolling with its bars and, since piece 15, the mouse wheel as measured (three lines a notch, 40 units a line with the rest kept, up at most a page at a time, Ctrl and Shift passed to the parent), password, read-only, upper and lower case, numbers only, the text limit, one level of undo, EM_FMTLINES, tab stops), `ListBox` (single, multiple and extended selection, sorting, owner-drawn fixed and variable, LBS_NODATA, several columns, LBS_WANTKEYBOARDINPUT, finding by prefix and typing ahead, the scroll bars) and `ComboBox` (simple, drop-down and drop-down list, owner-drawn, the drop-down list a child of the desktop with the capture) and `ScrollBar` controls, as system classes with an ANSI and a Unicode procedure each; notifications, WM_CTLCOLOR*, the owner-draw messages and return values in Windows's order; windows' own scroll bars (WS_HSCROLL, WS_VSCROLL: `SetScrollInfo`, `GetScrollInfo`, `SetScrollPos`, `SetScrollRange`, `ShowScrollBar`, `EnableScrollBar`, `GetScrollBarInfo`, `ScrollWindow(Ex)`, `ScrollDC`, the bars tracked by the mouse); the caret (`CreateCaret` and the rest, blinking by the system timer at the desktop's blink time, which `SetCaretBlinkTime` sets for every process as on Windows); `GetComboBoxInfo`, `GetDialogBaseUnits`, `DrawFocusRect`; the controls drawn with the theme. | 8 C programs compared with Windows (`ctlbutton`, `ctlstatic`, `ctledit`, `ctllist`, `ctlcombo`, `ctlscroll`, `ctlbounds`, `ctlsuper`), GUI test (`controls`, `controls-light`, `controls-dropped`) |
| Menus and accelerators | user32's menus as Windows 11 has them (`win/user32/src/menu/`): `CreateMenu`, `CreatePopupMenu`, `AppendMenu`, `InsertMenu`, `InsertMenuItem`, `ModifyMenu`, `DeleteMenu`, `RemoveMenu`, `DestroyMenu`, `IsMenu`, `GetMenuItemCount`, `GetMenuItemID`, `GetSubMenu`, `GetMenuState`, `GetMenuString`, `Get/SetMenuItemInfo`, `CheckMenuItem`, `EnableMenuItem`, `CheckMenuRadioItem`, `HiliteMenuItem`, `Get/SetMenuDefaultItem`, `SetMenuItemBitmaps`, `GetMenuCheckMarkDimensions`, `Get/SetMenuInfo`, `Get/SetMenuContextHelpId` (A and W), `LoadMenu(Indirect)` from MENU and MENUEX templates, a class's menu for a window made without one; the menu bar in the non-client area (`GetMenu`, `SetMenu`, `DrawMenuBar`, `GetMenuBarInfo`, `GetMenuItemRect`, `MenuItemFromPoint`; wrapping rows, owner-drawn and right-justified items, WM_MEASUREITEM/WM_DRAWITEM), HTMENU; popup menus (`TrackPopupMenu(Ex)` with the TPM_ alignments, TPM_RETURNCMD, TPM_NONOTIFY, MNS_NOTIFYBYPOS; `EndMenu`) as `#32768` windows with Windows's layout, columns and owner-drawn items; the menu loop with the keyboard (arrows over separators, submenus, mnemonics, WM_MENUCHAR and its answers, WM_NEXTMENU, Return, Escape) and the mouse, sending WM_ENTERMENULOOP, WM_INITMENU, WM_INITMENUPOPUP, WM_MENUSELECT, WM_UNINITMENUPOPUP, WM_ENTERIDLE, WM_EXITMENULOOP and then WM_COMMAND, WM_MENUCOMMAND or WM_SYSCOMMAND in Windows's order; the bar from Alt, F10, Alt+letter, Alt+Space and clicks (SC_KEYMENU, SC_MOUSEMENU); the system menu (`GetSystemMenu`, its states from the window's, a right click on the caption, a double click on the icon). Accelerators: `LoadAccelerators`, `CreateAcceleratorTable`, `CopyAcceleratorTable`, `DestroyAcceleratorTable`, `TranslateAccelerator` (A and W) with Windows's WM_INITMENU/WM_INITMENUPOPUP and the cases that send no command. | `menudata`, `menutrack`, `accel` (compared with Windows), GUI test (`menus`, `menus-system`) |
| Dialogs and MessageBox | user32's dialogs (`win/user32/src/dialog.rs`): DLGTEMPLATE and DLGTEMPLATEEX from resources and memory, `DialogBox(Param)`, `CreateDialog(Param)` and the `Indirect` forms (A and W), `EndDialog`, `DefDlgProc`, the `#32770` class with its extra bytes; dialog units from the template's font as Windows computes them (`MapDialogRect`); creation in Windows's order with WM_SETFONT, WM_INITDIALOG and the focus rule; the modal loop with WM_ENTERIDLE; the dialog manager (`IsDialogMessage`: Tab, arrows in groups, Return, Escape, mnemonics, the default button's look; nested DS_CONTROL dialogs), `GetNextDlgTabItem`, `GetNextDlgGroupItem`, `Get/SetDlgItemText`, `Get/SetDlgItemInt`, `CheckDlgButton`, `IsDlgButtonChecked`, `CheckRadioButton`, `SendDlgItemMessage`, DM_GETDEFID/DM_SETDEFID/DM_REPOSITION, WM_NEXTDLGCTL; the UI state messages; `MessageBox(Ex)` and `MessageBoxIndirect` (A and W) with every button set, MB_DEFBUTTONn, MB_HELP, the icons, MB_TASKMODAL. | `dlgcreate`, `dlgkeys`, `dlgmodal`, `msgbox` (compared with Windows), GUI test (`dialog`, `msgbox-info`, `msgbox-question`, `msgbox-error`) |
| Clipboard | The clipboard in the kernel's window manager (one per desktop), user32's calls: `OpenClipboard`, `CloseClipboard`, `EmptyClipboard`, `SetClipboardData`, `GetClipboardData`, `IsClipboardFormatAvailable`, `CountClipboardFormats`, `EnumClipboardFormats`, `GetPriorityClipboardFormat`, `GetUpdatedClipboardFormats`, `RegisterClipboardFormat`, `GetClipboardFormatName`, `GetClipboardOwner`, `GetOpenClipboardWindow`, `GetClipboardSequenceNumber`, `Add/RemoveClipboardFormatListener`, `SetClipboardViewer`, `GetClipboardViewer`, `ChangeClipboardChain`; CF_TEXT, CF_OEMTEXT and CF_UNICODETEXT made from one another and CF_LOCALE at close, delayed rendering (WM_RENDERFORMAT, WM_RENDERALLFORMATS when the owner goes), WM_DESTROYCLIPBOARD, WM_DRAWCLIPBOARD, WM_CLIPBOARDUPDATE, between processes; kernel32's moveable memory (`GlobalAlloc` and the `Global*`/`Local*` family with handles, locks and flags as Windows's); the edit control's WM_CUT, WM_COPY and WM_PASTE (and the combo box's). | `globalmem`, `clipbrd` (two processes), `ctlclip` (compared with Windows) |
| Text and fonts | OpOS's own fonts, Op Sans (regular, bold) and Op Mono (`desktop/fonts`, 18.1-18.3 KB each, 231 glyphs for ASCII, Latin-1 and the rest of Windows-1252; since piece 12 Op Mono also has the 160 box-drawing, block and shade characters U+2500-U+259F: 391 glyphs, 29.3 KB), designed as strokes and written as TrueType by `desktop/fontgen`. `opos-font` (`desktop/font`, no_std): a TrueType reader (cmap formats 0, 4, 6, 12; simple and composite glyphs; bounds-checked), grid fitting from zones and stems found in the outlines (no bytecode), and a rasterizer that computes each pixel's exact covered area (non-zero winding, overlaps as their union); synthetic bold and italic, bi-level output. gdi32: font mapping (Windows's font names to Op Sans and Op Mono, the face for a weight and italic as Windows chooses, synthetic bold and italic), metrics as Windows reports them for the same files, a glyph cache per process; `TextOut`, `ExtTextOut` (alignment and the current position, ETO_OPAQUE, ETO_CLIPPED, caller advances with ETO_PDY, ETO_GLYPH_INDEX, character extra, `SetTextJustification`, underline and strikeout, anti-aliased blending into every DIB format), `GetTextExtentPoint(32)`, `GetTextExtentExPoint`, `GetTextExtentPointI`, `GetCharWidth(32)`, `GetCharWidthI`, `GetCharABCWidths(I)`, `GetGlyphIndices`, `GetTextMetrics`, `GetTextFace`, `GetTextCharset(Info)`, `GetFontData`, `AddFontResource(Ex)`, `AddFontMemResourceEx` and their Remove calls (A and W forms); since piece 11 `EnumFontFamilies(Ex)` (A and W: by family and character set, with the names, metrics and font signature Windows gives). user32: `DrawText(Ex)` (A and W) with word breaks, tabs, alignments, prefixes, the three ellipses, DT_MODIFYSTRING, DT_CALCRECT, margins. | `textmetrics`, `textout`, `drawtext`, `fontenum` (compared with Windows), 11 host tests (`opos-font`, `opos-fontgen`), GUI test (`text`) |
| Image decoders | `opos-image` (`desktop/image`, no_std, OpOS's own, written from the specifications): BMP (`BITMAPCOREHEADER`, `BITMAPINFOHEADER` and V2-V5; 1, 2, 4, 8, 16, 24 and 32 bits; BI_RLE4, BI_RLE8, BI_BITFIELDS, BI_ALPHABITFIELDS; top-down and bottom-up), PNG (every colour type and bit depth, PLTE, tRNS, the five filters, Adam7) over its own inflate (stored, fixed and dynamic blocks) with the zlib header, Adler-32 and every chunk's CRC checked, and baseline JPEG (SOF0 and 8-bit SOF1, Huffman coding, any sampling factors that divide the largest: 4:4:4, 4:2:2, 4:2:0 and others, restart markers, interleaved and separate scans, greyscale, YCbCr and Adobe RGB). Output: straight BGRA, premultiplied for `opos-gfx` on request. Windows's choices where the formats leave one (measured with WIC): 5- and 6-bit fields widened by repeating their bits, 16-bit PNG samples keep their high byte, RLE's skipped pixels and indices past the colour table are black, linear chroma upsampling. Untrusted input: errors for truncated and damaged files, 16384 pixels each way and 2^25 in all by default (`Limits`), the size checked against the header and against what the data could hold before the image is allocated, allocations with `try_reserve`. | 23 host tests (with 40 files Windows encoded from known pixels and Windows's decoding of 14 JPEG files, in `desktop/image/testdata`) |
| gdi32 | `gdi32.dll` in the program's own process (`win/gdi32`) on `opos-gdi` (`win/gdi`: regions as bands of spans, which pixels lines, polygons and rectangles cover, pixel formats and colour conversion, raster operations, all measured on Windows 11 with probe programs). One handle table with Windows's handle layout; stock objects; pens (`CreatePen`, `CreatePenIndirect`, `ExtCreatePen`), brushes (solid, hatched, pattern, DIB pattern), regions (`CreateRectRgn`, `CreatePolygonRgn`, `CreatePolyPolygonRgn`, elliptic and round-rectangle regions, `CombineRgn` in every mode, `GetRegionData` with Windows's rectangles in Windows's order, `ExtCreateRegion`, `OffsetRgn`, `EqualRgn`, `PtInRegion`, `RectInRegion`, `SetRectRgn`, `GetRgnBox`), palettes, `GetObject`, `GetObjectType`, `SelectObject` (and what it refuses), `DeleteObject` (also while selected, and of stock objects). Memory, window and screen DCs: attributes, `SaveDC`/`RestoreDC`, `GetDeviceCaps`, MM_TEXT viewport and window origins, `LPtoDP`/`DPtoLP`, clipping (`SelectClipRgn`, `ExtSelectClipRgn`, `IntersectClipRect`, `ExcludeClipRect`, `OffsetClipRgn`, `GetClipBox`, `GetClipRgn`, `PtVisible`, `RectVisible`). Drawing: `MoveToEx`, `LineTo`, `Polyline`, `PolylineTo`, `PolyPolyline`, `Rectangle`, `Ellipse`, `RoundRect`, `PolyBezier` and `PolyBezierTo` (since Phase 6 piece 10a the polygons Windows makes of them, in sixteenths of a pixel, with Windows's line and fill rules), `Polygon` and `PolyPolygon` in both fill modes, `FillRgn`, `FrameRgn`, `PaintRgn`, `InvertRgn`, `SetPixel`, `GetPixel`, the 16 binary raster operations of `SetROP2`. Bitmaps: `CreateBitmap`, `CreateCompatibleBitmap`, `CreateDIBSection` and `CreateDIBitmap` of 1, 4, 8, 16, 24 and 32 bits (colour tables, bit fields, bottom-up and top-down), `GetDIBits` and `SetDIBits` in every format, `StretchDIBits`, `SetDIBitsToDevice`, `GetBitmapBits`/`SetBitmapBits`, `BitBlt` and `PatBlt` with the 256 ternary raster operations, `StretchBlt` in every stretch mode (also mirrored), colour conversion between depths (monochrome through the DC's text and background colours, palettes to the nearest colour); since piece 15 plain copies between bitmaps of one format and solid fills of 32-bit bitmaps a row at a time with SSE2. | `gdirgn`, `gdiobj`, `gdidraw`, `gdiblt`, `gdisurface` (compared with Windows, pixel for pixel), `apporbits` (a real program's frames, every pixel), 20 `opos-gdi` host tests |
| Kernel shell | `help`, `echo`, `version`, `cpus`, `threads`, `mem`, `uptime`, `sleep`, `stat`, `lat`, `ls`, `run` (also `run C:\path.exe`), `ps`, `kill`, `disks`, `vol`, `dir`, `type`, `fsck`, `sync`, `install`, `stress`, `verify`, `reg`, `clear`, `reboot`. While `run` runs a Windows program, what is typed goes to its console input. | shell session, install test |
| ACPI | RSDP/XSDT, MADT (CPUs, IO-APICs, overrides), FADT (reset register, 8042 flag), MCFG. | `acpi_tables_valid`, `acpi_cpu_count_matches_harness` |
| Console | Framebuffer text console with the project's own 5x8 font, mirrored to serial. Stops drawing while a compositor owns the display; clears the screen and continues when it is given back. On virtio-gpu it draws into the scan-out's backing and the display thread flushes the rows it touched; a panic flushes the whole screen by polling. | `glyph_rendering_matches_font`, `compositor_owns_and_presents_to_the_display`, GUI test (both back ends) |
| Display device | The UEFI GOP framebuffer as a device that one process at a time owns: GUI system calls (numbers from 0x1000, as on Windows) through `win32u.dll`'s `OpOpenDisplay`, `OpQueryDisplay`, `OpWaitForFrame` and `OpPresentDisplay`. Any process may open the display to query its mode, statistics and frame clock; the owner presents up to 256 rectangles per call from its own memory, which the kernel clips to the screen and copies, row by row with user access checked, into the write-combining framebuffer (no process maps it). A second owner gets STATUS_SHARING_VIOLATION, a present without ownership STATUS_ACCESS_DENIED. When the owner's handle goes (closed, or its process ended: the handle table is freed however a process ends; the test covers a normal exit) the console gets the screen back. Two back ends behind the same calls: the firmware's framebuffer, or virtio-gpu (below) when there is no framebuffer or it lies in the virtio-gpu's BARs (`virtio-vga`); a virtio-gpu beside another adapter leaves the screen where it is. On virtio-gpu a present returns once the device has transferred and flushed each rectangle; its hardware cursor plane (`OpSetCursorPlane`, `OpQueryDisplay(PLANE)`) is moved by the kernel where the raw input thread puts the cursor. Each ownership's present times are printed when it ends. | `compositor_owns_and_presents_to_the_display` (with `opcomp.exe selftest`), `virtio_gpu_scanout_and_cursor`, GUI test (both back ends) |
| virtio-gpu | 2D mode over modern virtio-pci (the transport shared with virtio-blk): the control queue in batches of up to 64 commands (the last fenced) and the cursor queue, MSI-X (three vectors, or one), GET_DISPLAY_INFO, RESOURCE_CREATE_2D in B8G8R8X8 and B8G8R8A8, ATTACH_BACKING (one physically contiguous buffer), SET_SCANOUT, TRANSFER_TO_HOST_2D and RESOURCE_FLUSH of rectangles, UNREF, UPDATE_CURSOR and MOVE_CURSOR on a 64x64 cursor resource; error responses reported with the command and its place in the batch; display events acknowledged, counted and logged; a device that stops answering for 30 s is reset and dead. | `virtio_gpu_commands_and_errors`, `virtio_gpu_scanout_and_cursor`, GUI test on `virtio-gpu-pci` |
| Frame clock | A virtual 60 Hz vblank on the TSC: frame n begins at a fixed epoch plus n periods. `OpWaitForFrame` sleeps on the scheduler's deadline timer until the frame after a given one (or the next), and returns its number, start time and how many frames were skipped; a timeout or the process being killed ends the wait. Nothing ticks while nobody waits. | `frame_clock_paces_waiters`, GUI test (animation) |
| Pointer | The compositor's cursor: an arrow of OpOS's own design (a polygon in `opos-gfx`, white with a dark rim, anti-aliased by coverage), the topmost layer of the scene, raised again when windows are restacked. The raw input thread moves the hot spot one pixel per count of relative moves, scales absolute ones to the screen and keeps it on the screen, and publishes it with the buttons and wheel turns; opcomp waits for it to move (`OpReadCursor`) until the next frame tick and presents a move when it arrives. `SetCursor(NULL)` and `ShowCursor` hide it. | GUI test (five cursor scenes, the harness's model, `gui_input_latency`), `opos-gfx` host tests |
| Compositor | `opcomp.exe`, a user-mode program, with `opos-gfx` (`desktop/gfx`, no_std): layers (solid colour, image or soft shadow) with z-order, opacity, visibility, rounded corners, a glass area (drawn over the blurred backdrop: half resolution, three box sums each way, defined on the whole screen so any rectangle agrees with the rest), a destination rectangle it is drawn scaled into (bilinear) and a part declared opaque (anti-aliased by coverage masks from 16x16 samples per pixel); premultiplied BGRA "source over" with exact rounding, SSE2 code identical to the scalar code bit for bit; damage tracked as regions of up to 32 disjoint rectangles; each damaged rectangle drawn from the topmost layer that covers it opaquely, so what opaque layers hide is not drawn; only damaged rectangles presented, one present per frame. Windows of other processes (`desktop/compositor/src/windows.rs`): the kernel's scene (`OpReadScene`, which waits for it to change) lists the visible top-level windows with surfaces, bottom first, with the damage gdi32 reported for each; the compositor maps each surface read-only (`OpMapSurface`), keeps one image layer per window, copies only damaged rectangles (alpha made opaque), moves and restacks layers as windows move and change order, shows a window once it has been drawn into, and keeps the old surface of a resized window on the screen until the new one is drawn. The glass theme, dark or (since Phase 6 piece 10b) light (`desktop/compositor/src/theme.rs`, the two palettes and the timings in `opos_winabi::theme`, the mode from the desktop settings' `DS_LIGHT_APPS`; the shell's floating windows' shadows follow `DS_LIGHT_SYSTEM`): each window's body layer holds its frame (rim, rounded corners, a translucent caption over the blurred backdrop with its icon, its title in Op Sans and its caption buttons, lit under the cursor and drawn pushed while held) around the surface, with a shadow layer below; frame sizes shared with user32 (`opos_winabi::frame`); windows open, close, minimize (to the dock's place) and restore with eased animations counted in frames of the frame clock, closing windows' last pixels kept for theirs. Since piece 8 `opcomp desktop` runs the desktop with the shell (sleeping in `OpWaitDesktop` while nothing moves), and each top-level window can carry compose attributes (its pixels' own alpha, glass behind it, a corner radius, a shadow of that radius, and how it appears and goes: rising from the bottom edge, sliding in from the right, popping, or at once); windows minimize into the place the dock gives them; a snap preview is drawn under the dragged window, growing out of it. | 30 `opos-gfx` host tests, GUI test (with five Windows programs' windows and the shell), `opcomp selftest` |
| Desktop shell | `opshell.exe` (`desktop/shell`, no_std Rust, its windows drawn with `opos_gfx::paint` and Op Sans): the wallpaper and accent colour chosen in Settings (`HKCU\Software\OpOS\Desktop`, read when it starts and again on WM_SETTINGCHANGE) and since Phase 6 piece 10b its windows in the light or dark mode (`SystemUsesLightTheme` under `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize`, written as dark when missing; `opshell mode light|dark` switches both modes as Settings does); a glass dock in the middle of the bottom edge with the launcher's button, the pinned programs, the running programs and windows (a dot under each that runs, a bar under the active one, also while one of its dialogs or message boxes is active) and the notifications' bell; a click starts a program, activates or restores its window, or minimizes it if it is in front; the launcher (the Win key alone, or the dock's button), which filters the programs registered under `HKLM\SOFTWARE\OpOS\Shell\Programs` (`Command`, `Pinned`) as one types and starts the chosen one with Enter or a click; toasts raised with WM_COPYDATA to the shell (`opshell notify TITLE BODY`), sliding in at the top right for four seconds; the notifications panel (the bell or Win+N); the work area set above the dock; Win+arrow hot keys forwarded to the foreground window; Ctrl+Alt+End or `opshell exit` ends it. The kernel's shell makes the keys on the way for `reg set`, and CreateProcess finds the boot programs by their bare names last. | GUI test (18 shell scenes, four of them light, `winsnap`, `settings-restarted`), `wndtopmost` |
| Windows GUI programs | Ordinary Win32 GUI programs, built with MSVC (`/MT`, `/MD`) and MinGW-w64 (MSVCRT, UCRT) and nothing of OpOS in them (`desktop/tests/apps`): Orbits, a GDI animation on a timer drawn into a DIB section and copied to its window; Swatches, a window with a menu, accelerators, a status line, an About box and a question before it closes with changes; Order, a dialog with edit, radio, list box, combo box and check box controls, mnemonics and a message box. They start from the launcher and from opsh, open their windows, take menu commands, accelerators, mnemonics, clicks, drags and sizes, and do and draw what they do on Windows (Orbits' frames pixel for pixel but for its ellipses). | `apporbits`, `appswatches`, `apporder` (each built four ways, driven by messages from another program, compared with Windows byte for byte); the GUI test's real programs' scene (6 reference images on both display back ends, their log lines checked) |
| Terminal and command shell | `terminal.exe` (`desktop/terminal`, no_std Rust) hosts a console in a themed window: 100x30 cells of Op Mono at 16 pixels in the console's colours, the cursor as a bar as high as its size, only the cells that changed drawn again (a scroll moves the picture), at most one redraw per frame; keys as KEY_EVENT records with virtual-key codes, scan codes, characters and control states; the wheel scrolls back through the buffer; selecting with the mouse (along the lines, a block with Alt, Shift+click to extend, a double click for a word) and the keyboard (mark mode, Ctrl+Shift+M), the caption "Select - " or "Mark - " meanwhile as on Windows; copying (Enter, Ctrl+C with a selection, Ctrl+Shift+C, the right button) and pasting (Ctrl+V, Ctrl+Shift+V, Shift+Insert, the right button) through the clipboard; only the cells it shows come in a snapshot, however wide the buffer; resizing the window resizes the console's window; the caption follows the console's title; closing it sends CTRL_CLOSE_EVENT and ends the processes still there after 3 s, and it closes when the last process leaves. CreateProcess starts it for CREATE_NEW_CONSOLE; started alone it opens opsh; the launcher and the dock know it as the built-in program "Terminal". `opsh.exe` (`desktop/opsh`): the built-ins `cd`, `dir`, `type`, `echo`, `set`, `cls`, `copy`, `del`, `md`, `rd` (`/s`), `title`, `exit`, `help`; programs with arguments quoted as Windows parses them, `>`, `>>`, `<`, `2>`, `2>&1`, pipelines of programs and built-ins, `%VAR%` and `%ERRORLEVEL%`, `opsh /c`; a Windows GUI program alone on its line runs on by itself (opsh does not wait, as cmd does not) and, since piece 10c, comes to the front with the keyboard, as from cmd in a Windows console. Op Mono has the box-drawing, block and shade characters U+2500-U+259F. | GUI test (`terminal-start`, `terminal-files`, `terminal-select`, `terminal-mark`, `terminal-colors`, `terminal-scrolled`: text selected and copied to Notepad, saved and read back, pasted back and run; `opsh /c notepad` in the Notepad scenes), 2 `opos-fontgen` host tests |
| Common dialogs | `comdlg32.dll` (`win/comdlg32`): `GetOpenFileName`, `GetSaveFileName`, `GetFileTitle`, `FindText`, `ReplaceText`, `ChooseFont`, `ChooseColor`, `PrintDlg`, `PageSetupDlg` (A and W), `CommDlgExtendedError`, on user32's dialog manager with Windows's control ids. The file dialog (OpOS's own design: drives and the folder's path, Up, the folder's list, the name, the type filter, read-only, Open or Save, Cancel, Help) with Windows's rules for what is typed (patterns, folders, relative names), the default extension, OFN_FILEMUSTEXIST, OFN_PATHMUSTEXIST, OFN_CREATEPROMPT, OFN_NOREADONLYRETURN, OFN_OVERWRITEPROMPT (message boxes over the dialog), OFN_HIDEREADONLY, OFN_NOCHANGEDIR, lpstrInitialDir, nFileOffset and nFileExtension, lpstrFileTitle, nFilterIndex and lpstrCustomFilter, OFN_EXTENSIONDIFFERENT, a buffer too small (FNERR_BUFFERTOOSMALL with the size needed), the errors before the dialog and their order; several files at once (OFN_ALLOWMULTISELECT: names typed or chosen in the list, the old style's and the Explorer style's results); the old style's hook (FILEOKSTRING, LBSELCHSTRING) and quirks; the Explorer style's hook dialog with the program's template under the dialog's controls, CDN_* notifications and CDM_* messages. Find and Replace control for control as Windows's, with FINDMSGSTRING and its flags. The Font dialog control for control as Windows's: the faces, their styles (simulated ones too), sizes, effects, colours and scripts, the limits, the hook's messages, the LOGFONT, nFontType and flags it returns. The Color dialog as Windows's, compact and fully open: the basic and custom colours, the spectrum and luminosity bar, HSL and RGB boxes (Windows's conversions), Add to Custom Colors, COLOROKSTRING and SETRGBSTRING. PrintDlg and PageSetupDlg answer as Windows does with no printer installed: the errors and their order, the box offering to install one. kernel32's `GetLogicalDrives`, `GetLogicalDriveStrings`, `GetDriveType`, `lstrcpyn` (as far as Windows reads). | `cdlgfile`, `cdlgfind`, `cdlgfont`, `cdlgcolor`, `cdlgprint`, `lstrcpyn` (compared with Windows), GUI test (`notepad-saveas`, `notepad-open`, `notepad-find`, `notepad-font`, `notepad-font-chosen`, `notepad-pagesetup`, `comdlg-color`, `comdlg-font`, `comdlg-open-several`, `comdlg-print`) |
| Notepad | `notepad.exe` (`desktop/notepad`): the multi-line EDIT control under Windows Notepad's menus and keys: New, New Window, Open, Save, Save As (with an Encoding box), Page Setup and Print (comdlg32's, which say there is no printer), Exit; Undo, Cut, Copy, Paste, Delete, Find, Find Next, Find Previous, Replace, Go To, Select All, Time/Date; Word Wrap, Font (comdlg32's Font dialog); zoom and the status bar (line and column, zoom, line endings, encoding); the title with the file's name and an unsaved-changes marker; the question before unsaved changes are lost (Save, Don't Save, Cancel). Reads UTF-8 with or without a byte order mark, UTF-16 LE and BE, the ANSI code page, with CR LF, LF or CR line endings; saves a file as it was found, new files as UTF-8 with CR LF. `notepad PATH` opens a file or offers to make it. Pinned in the dock, listed in the launcher. | GUI test (`notepad-start`, `notepad-typed`, `notepad-saveas`, `notepad-open`, `notepad-find`, `notepad-edited`, `notepad-prompt`, `notepad-font`, `notepad-font-chosen`, `notepad-pagesetup`, `notepad-create`; the files' bytes checked) |
| Task Manager and Settings | `taskmgr.exe` (`desktop/taskmgr`): the processes in an owner-drawn list box (name, id, CPU, working set, threads), sorted by any column, sampled once a second; CPU and memory graphs of the last minute drawn with gdi32; typing a name selects a process; End task or Delete asks (a message box, No by default) and ends it. `settings.exe` (`desktop/settings`): the wallpaper (four, drawn by `opos_gfx::wallpaper`), the accent colour (six), animations on or off, kept under `HKCU\Software\OpOS\Desktop` and applied at once: the shell redraws, user32's controls in every program take the accent, the compositor stops animating; since Phase 6 piece 10b the light or dark mode (Light, Dark; neither checked for a mix, Windows's "Custom"), kept where Windows keeps it (`AppsUseLightTheme`, `SystemUsesLightTheme`) and applied at once with WM_SETTINGCHANGE "ImmersiveColorSet": the compositor draws every frame, caption and shadow in it, the shell its windows, the Image Viewer its surfaces; the display's size (read-only) and the system's processors, memory, version and up time; since Phase 6 piece 11 a Network page (see iphlpapi and the network tools). Both are pinned in the dock and listed in the launcher. | GUI test (`taskmgr`, `taskmgr-confirm`, `taskmgr-ended`, `settings-wallpaper`, `settings-accent`, `settings-restarted`, `settings-light`, `settings-network`, `settings-network-static`) |
| File Manager, Image Viewer and Calculator | `files.exe` (`desktop/files`): drives and folders in a list sorted by name, size, type or date (folders first, natural order), Back, Up and an address box, typing to find a name; opens files by a small table (images in the Image Viewer, text in Notepad, programs run); New folder, Rename in place, Delete (asked first; no Recycle Bin), Copy, Cut and Paste through the clipboard as Explorer's CF_HDROP with "Preferred DropEffect" ("NAME - Copy" in the same folder; cut files move). `viewer.exe` (`desktop/viewer`): BMP, PNG and JPEG fit to the window (never enlarged; shrunk by exact area averaging) or at 100 % with scroll bars, the folder's next and previous images, File > Open through comdlg32 (all pictures, BMP, PNG, JPEG or all files), transparency over a checkerboard, a message box saying why a file cannot be opened. `calc.exe` (`desktop/calc`): standard mode in OpOS's own layout, left to right, exact decimal arithmetic (32 significant digits inside, 16 shown), keyboard, copy and paste. All three pinned in the dock. What they decide is `opos-applib` (`desktop/applib`), tested on the host; the list's drawing (`opos_winapp::listview`) is shared with Task Manager. | Host tests (`opos-applib`: the decimals against 128-bit integers, long division and known roots, the Calculator's keys, sorting, sizes, dates, names, paths, shrinking against a direct reference); GUI test (`files-drives`, `files-pictures`, `files-new-folder`, `files-renamed`, `files-pasted`, `files-notepad`, `files-delete`, `viewer-fit`, `viewer-actual`, `viewer-next`, `viewer-error`, `viewer-alpha`, `viewer-light`, `viewer-open`, `calc-result`, `calc-functions`; the programs' log; the test disk read after OpOS shut down) |
| App Store and installer (Phase 6 piece 12) | `store.exe` (`desktop/store`): a repository's signed catalogue in an owner-drawn list (name, version, installed / update available / not installed, publisher), a search box that filters as it is typed in, the chosen app's description, Install, Update, Remove and Refresh with a progress bar, refusals in red and in a message box; `oppkg.exe` (`desktop/oppkg`): `list`, `search`, `installed`, `install NAME|FILE.zip`, `update [NAME]`, `remove`, `recover`, `keys`, `/repo URL`. Packages are ZIP files (stored and deflated) with a manifest (`opos-package.txt`); the catalogue and every package are signed with Ed25519 over SHA-512 (`opos-crypto`, OpOS's own, RFC 8032 and FIPS 180-4), by a key the registry (`HKLM\SOFTWARE\OpOS\Store\TrustedKeys`) or the built-in release key trusts; a package must also have the size and SHA-512 the catalogue gives, and a catalogue must not be older than the last one accepted from its repository. Repositories over HTTP (`opos-http`: HTTP/1.1 GET, Content-Length, chunked and to-the-close bodies, redirects on the same host, over Winsock) or in folders. `opos-pkg` installs into `C:\Program Files\<name>` through a staging folder renamed into place, updates through `.opos-old`, removes through `.opos-removing`, and recovers from an interruption at any step; it registers each app under `HKLM\...\CurrentVersion\Uninstall` with Windows's values and in the launcher (`HKLM\SOFTWARE\OpOS\Shell\Programs`). The inflate moved to `opos-inflate` (`desktop/inflate`), which `opos-image` uses | host tests: `opos-crypto` (RFC 8032's five vectors, NIST's SHA-512 examples and Windows's digests, every altered bit refused), `opos-inflate`, `opos-http` (scripted exchanges, 200,000 mutated responses), `opos-pkg` (ZIP corner cases, an archive Windows made, mutated archives, signatures over altered bytes, a power cut after every operation of an install, update and removal); the desktop step's `store-*` scenes (install, start from the launcher, update, a tampered package and a catalogue signed by another key refused, removal, the launcher without it; since Phase 6's leftovers an app that runs neither updated nor removed, an older catalogue refused by the store and by `oppkg`, the window closing while a catalogue loads), the store's log lines, and the disk read back (`C:\Program Files` empty); OPOS-METRIC `store_install` |
| Ordinary Winsock programs and the fuzzing campaign (Phase 6 piece 13) | Three programs with nothing of OpOS in them (`net/tests/apps`, built beside their drivers by the C step's `// app:` lines): `echoserv` (an echo server on a completion port with AcceptEx, WSARecv and WSASend), `chatsrv` and `chatcli` (a chat server on select with its client) and `httpget` (an HTTP/1.1 downloader on getaddrinfo and WSAPoll: keep-alive, Content-Length, chunked with extensions and trailers, to the close, redirects, `-o`). The C step's QEMU has the harness's peer on an e1000e beside slirp's virtio-net: the peer leases 192.0.2.15 and its DNS server answers `http.peer.test` with the host's address, and the harness serves a small web site (`netsvc::HttpSite`, on 127.0.0.1 and ::1). `opos-fuzz` (`net/fuzz`): a campaign of our own over Ethernet, ARP, IPv4 with fragments, ICMP, UDP, TCP, IPv6 with extension headers, ICMPv6 with NDP and MLD, DHCP, DNS, HTTP, ZIP and inflate, with generators that know each format, mutations of bytes and of lists of packets, the inputs that reach new drop reasons, counters, events or errors kept, and every input checked for a panic, a hang (5 s) and memory beyond its limit; failing inputs saved in `build/fuzz`, `--replay` to run one again | `netecho.c`, `netchat.c` and `nethttp.c` in all four builds; the fuzzer's own 6 host tests (a panic and memory beyond the limit are caught, records survive damage, checksums by RFC 1071, the generators make mostly valid inputs); `cargo xtask test` runs every target for 2 s with a fixed seed; `cargo xtask fuzz [SECS] [SEED]` |
| GUI tests | QMP client in the harness, screenshots compared exactly with reference images, difference images on a mismatch, `OPOS_GUI_BLESS=1` to write references; the harness's own PNG reader and writer (zlib-compatible deflate); input injected with `input-send-event` (keys, relative and absolute moves, buttons, wheel; to the PS/2 devices, or to a USB keyboard or tablet bound to the display, or to the USB mouse made current with `mouse_set`) when the guest asks for it with `OPOS-INJECT` lines, and USB devices unplugged and plugged in with `device_del`/`device_add`. | GUI test, kernel input test, xtask host tests |
| Build | One command, stable Rust, zero third-party crates. User programs and the system DLLs are linked with Rust's bundled `rust-lld`. | every run |

## Partial

| Area | What is missing |
| --- | --- |
| Real hardware | OpOS has only booted in QEMU. The xAPIC path, TSC-deadline mode, a real i8042, real SATA/NVMe and xHCI controllers, real USB devices and USB boot have never run. |
| Timer precision | Not measured on real hardware. In QEMU on Windows, timer-driven wake-ups land up to ~2 ms late. |
| TSC | Assumed invariant and synchronised across CPUs. Neither is checked yet. |
| Scheduler | No CPU affinity masks (only "pinned to one CPU"), no load balancing beyond stealing by idle CPUs and moving a preempted thread to a CPU that runs something lower; the only CPU-time limit is the share of multimedia threads (80 % of each CPU). |
| Network devices | virtio-net without offloads (checksums, merged receive buffers: piece 4) and without its control queue, so it passes every frame (no receive filter). The e1000e lets every multicast frame through (the stack names no groups yet), has no receive-side scaling, segmentation offload or VLANs, takes one MMIO write per frame sent (no batching), and counts no transmit errors the device reports (excess or late collisions) or missed frames (MPC). The classic `e1000` (82540EM) needs legacy interrupts and so ACPI's `_PRT` (an AML interpreter). A device that stops answering is given up on until the next boot (no reset and restart). A frame is refused while the link is down rather than queued. `RtlGenRandom`'s callers in other DLLs reach the kernel once per call (no per-process buffer). |
| Disk drivers | One command in flight per queue (no queue depth). Device interrupts all go to the boot CPU (no interrupt remapping). A timed-out device goes offline instead of being reset and retried. No ATAPI (the CD drive is not usable after boot), no TRIM, no hot-plug of PCI disks (USB disks come and go). |
| OpFS | No shared page cache: each volume has its own block cache, and every write goes through it. `fsck` checks but does not repair. Programs cannot create hard links; on a volume crafted to have them, deleting or renaming through one name can act on another name of the same file. A write longer than 1 MiB that fails with "too many extents" after its first step keeps the steps already written. File data overwritten in place is not journaled (ordered mode, as ext4 by default). No online resize, quotas, compression, alternate streams or security descriptors. |
| FAT | No journal: a crash can lose or leak clusters. Volumes that need more than 64 MiB of allocation table in memory (more than 16 million clusters) are not mounted, and all FAT volumes together keep at most an eighth of RAM for their tables. FileInternalInformation changes when a file is renamed (as with Windows' FAT driver). |
| File system calls | No oplocks, byte-range locks, change notifications, extended attributes or security descriptors (overlapped I/O, completion routines and completion ports have rows of their own). FileBothDirectoryInformation reports no 8.3 short names. Programs see `\??\X:` paths only (no `\Device\` or volume GUID paths). A rename whose target is given relative to a RootDirectory handle still finds that handle's directory by its path (opens find it by identity). |
| System calls | The services have OpOS's own numbers (programs reach them through ntdll, as on Windows). Only the calling process can be the target of the memory and section calls. APCs and suspension work for threads of the calling process only (the target of `NtQueueApcThread` and `NtSuspendThread` is a thread handle of this process; `NtResumeThread` also starts the thread of a child created suspended). `GetThreadContext` and `SetThreadContext` fail with ERROR_CALL_NOT_IMPLEMENTED. `NtQuerySystemInformation` answers classes 0, 1, 3 and 35 only (no process list); `NtSetInformationProcess` and `NtSetInformationThread` know only the classes ntdll and kernel32 use. |
| Executable images and DLLs | A disk image's template is read whole when the first process or section needs it (pages are not read on demand, and it is not kept once unused: the next start reads the file again). `LOAD_LIBRARY_AS_DATAFILE` copies the file into memory rather than mapping it, and a system DLL that is not loaded cannot be opened as a data file. A 32-bit DLL cannot be loaded with `LOAD_LIBRARY_AS_IMAGE_RESOURCE` (the kernel makes x64 image sections only; as a data file it works). |
| Resources | No `.mui` files: a neutral language query tries US English, then English, then the first language (Windows tries the user's UI language list, which differs between machines). 16-bit (ANSI) version resources are not read. `UpdateResource`, `VerLanguageName`, `VerFindFile` and `VerInstallFile` do not exist. Where Windows crashes (NULL buffers, negative `LoadString` sizes) OpOS returns a failure. user32 has only `LoadString`. In a file loaded as data, a resource's data must lie within one section's raw data and inside the file (Windows converts only its start; for data placed in earlier sections or in the first page its results follow a rule not worked out), and `SizeofResource` of an entry whose data lies past the file's end fails with ERROR_BAD_EXE_FORMAT where Windows returns the size (only `LoadResource` fails there). `GetModuleHandle` of a path does not strip a trailing dot or accept the `\\?\` prefix. Where `VerQueryValueA` puts its text in a buffer without the "FE2X" signature was measured on a single-byte code page only. |
| Virtual memory | Reserving and committing in one call at an address the system chooses commits, and charges against the commit limit, the whole reservation rounded up to 64 KiB, and reports that size; Windows reserves and commits only the pages asked for (the rest of the 64 KiB is free). No page file: the commit limit is the RAM not held by the kernel, minus the kernel reserve. Kernel memory used after a commit can still make a committed page fail on first touch (the process then ends with `STATUS_NO_MEMORY`; the kernel is protected by its reserve). Per-page state takes one byte of kernel memory per reserved page, so a process can reserve at most 64 GiB. |
| Shared memory and mapped files | Section pages are never paged out: they stay in RAM while the section lives, and a file's pages are charged against the commit limit as they are read (Windows charges file pages to nobody), so a process can only touch as much of a mapped file as fits in memory; a page that no longer fits ends it with `STATUS_NO_MEMORY`. There is no lazy writer: what views write reaches the file on a flush, an unmap or when the file's last mapping goes (Windows also writes it back within seconds), so a power cut loses what was not flushed. A section page takes 9 bytes of kernel memory. Views can be mapped, unmapped and flushed in the calling process only. A file may shrink as soon as its last mapping goes (Windows may still refuse for a while, as its cache keeps the section). Not there: `NtExtendSection`, `NtQuerySection`, `NtAreMappedFilesTheSame`, `GetMappedFileName`, large pages, placeholders (`MapViewOfFile3`, `VirtualAlloc2`), `CreateFileMapping2` and the `FromApp` functions, security descriptors on sections. SEC_NOCACHE and SEC_WRITECOMBINE mean nothing for files (on Windows they do for one that nobody has read, written or mapped yet). A view mapped without access can be made readable later, which Windows refuses. |
| Limits | 1,024 processes, 1,024 threads per process and 16,384 handles per process at a time. |
| Output | Boot programs print through a debug system call that goes to the kernel log (at most 32 lines of 240 characters per call); Windows programs use the console. The serial port is written by polling with interrupts off. |
| User-mode locks | Critical sections are exercised by the C runtimes' stream locks under threads; what waits on them at a process's end is compared with Windows (`exitlock.c`); condition variables, `WaitOnAddress` and run-once have no test of their own. `RtlWakeAddressAll` wakes in batches of 32 from the head of the list, so threads that wait again can be woken more than once (no lost wake-up was found). |
| Pipes | Local pipes only (no `\\server\pipe\name`), no security descriptors, impersonation or client process queries (`GetNamedPipeClientProcessId`), no collection settings; `FlushFileBuffers` on a pipe fails. PIPE_NOWAIT handles never wait (empty reads give ERROR_NO_DATA, writes take what fits) but this is not tested against Windows. A read's data goes into the caller's buffer, which is checked before the data is taken; memory freed or protected meanwhile loses it. |
| Overlapped I/O | Disk I/O is done in the call that starts it (and reported pending), so it cannot run in parallel with the program. Completion ports do not limit how many threads run at once (the concurrency value is ignored) and wake waiting threads in no particular order. When kernel memory runs out, a completion packet or a completion routine's APC that cannot be allocated is dropped (the status block and the event are still written); Windows sets them aside when the I/O starts. |
| Thread pool | A timer set again after it was closed, and a pool wait set on a mutex, are not refused: Windows raises STATUS_INVALID_PARAMETER for the first and ends the process with STATUS_THREADPOOL_HANDLE_EXCEPTION for the second. |
| Windows console | Typed input has the US layout only (no IME or dead keys). Lines are not wrapped again when a buffer's width changes (Windows re-wraps them), and where Windows moves the window when a buffer loses rows is not reproduced in every case (`conscroll` leaves one out). Each cell holds one UTF-16 unit: no characters beyond the BMP, no double-width East Asian characters, no combining marks. Read/WriteConsoleOutput: 8 of the 1082 measured cases differ, all with a place or an array height of about -32768 rows (Windows's read then succeeds writing outside the caller's array, where OpOS refuses it; with a place 5 or more rows into an array -32768 high Windows refuses both calls, where OpOS does not); and when an array has exactly 32767 cells of room right of or below the place, Windows's read succeeds but copies no cells, where OpOS copies them (`conscroll` leaves that case out). No console fonts (`GetCurrentConsoleFont(Ex)`), `GetConsoleSelectionInfo` (the Terminal selects text itself), command history or aliases, `SetConsoleDisplayMode`, pseudoconsoles (`CreatePseudoConsole`) or VT input (ENABLE_VIRTUAL_TERMINAL_INPUT). `AllocConsole`'s new console always opens a Terminal window (the startup information's SW_HIDE is not looked at) and has no test; neither have `GetConsoleOriginalTitle` and the console code page functions. A Ctrl+Z inside a typed console line has not been compared with Windows. |
| Registry | No symbolic-link keys (`REG_OPTION_CREATE_LINK` fails; `CurrentControlSet` is a plain key, not a link to `ControlSet001`). No `HKLM\HARDWARE`, no `Windows NT\CurrentVersion` values, no `RegNotifyChangeKeyValue`, `RegSaveKey`/`RegLoadKey` or key security functions; `RegQueryInfoKey` reports the same 76-byte security descriptor for every key, and there is no access control. `HKEY_PERFORMANCE_DATA` and its relatives give ERROR_INVALID_HANDLE. Key names are compared with Rust's Unicode case tables, not Windows's (the same for ASCII and Latin-1; not compared beyond). The hive reader does not validate the root key's name or the contents of security descriptors. |
| Process information | No I/O counters, handle or GDI object counts per process beyond the handle count, page-file and quota figures are the commit charge. No `NtQuerySystemInformation` classes beyond 0, 2, 5 and 8 (and the ones Phase 4 had). |
| kernel32 | Covers what the test programs and the C runtimes import; many less common functions do not exist yet. `LocalAlloc` and `LocalReAlloc` give fixed memory only (LMEM_MOVEABLE fails with ERROR_NOT_SUPPORTED). `MoveFileEx` cannot move at the next boot, and its move across volumes is not compared with Windows (the build PC has one volume). `CopyFileEx` copies the unnamed stream only, has no restartable mode (COPY_FILE_RESTARTABLE is accepted and ignored) and keeps no security descriptor. `GetVersionEx` reports 6.2, build 9200, as Windows does for programs without a compatibility manifest; it has no test. |
| NLS | kernel32 has one locale (English, United States; ANSI code page 1252, OEM 437; also 850, 20127, 28591 and 65001): `GetLocaleInfo` answers for it whatever locale is asked (the C runtimes have their own data for eleven locales). Character types and case outside Latin-1 come from Rust's Unicode tables, not Windows's (symbols outside Latin-1 have no class). Sort weights were measured for U+0001-U+017F and code page 1252; other characters sort after the Latin letters by code unit, where Windows has its own order (and ignores unassigned code points). `WideCharToMultiByte` makes no best-fit mappings (the C runtimes make those of Latin letters). |
| C runtimes | Locales: no UTF-8 (`.utf8`) or double-byte locales, the locale is the same for every thread (`_configthreadlocale` only records what is asked), no LC_TIME names, best fit only for Latin letters, and a locale object is kept after `setlocale` moves on (programs may still read it), so a program that changes the locale endlessly grows. MSVC `/MT` programs carry the static UCRT, whose locale code builds its data from kernel32's NLS functions, which know English only. scanf: msvcrt's handling of a width that ends inside a `0x` prefix is reproduced only in part (`"05"` read with `%1i` takes the 5 on Windows); there is no `_cscanf` (no console functions). Math: no complex or Bessel functions and no floating-point environment (`fe*`, `_controlfp`, `_statusfp`...); `_matherr` behaviour not compared with MinGW, and where the UCRT passes `_matherr` garbage arguments OpOS passes the real ones. msvcrt's `printf` of a double whose exact value has 18 significant digits ending in 5 always rounds down, where msvcrt itself rounds about one in twenty of those up (the host tests skip them). `strtod` is correctly rounded in both DLLs, so OpOS's msvcrt differs from Windows's where that one is not (for example the smallest subnormal's halfway point). Transcendental functions agree with Windows within the UCRT's own error, which is one unit in the last place for most functions and more for some of the C99 ones (2 for `cbrt` and the inverse hyperbolic functions, 3-5 for `erf`/`erfc`, up to 8 for `tgamma` and 4 for `lgamma` on positive arguments, far more near their poles and zeros); where they differ, OpOS's result is nearly always the correctly rounded one. Under QEMU, statically linked code (MSVC `/MT`, MinGW's own math library) can give different NaN choices and `fma`/`fprem1` results from the real processor; math99.c checks those cases only where the calls reach the DLL. `div(x, 0)` ends the process through the DLL's panic handler (status 0xE0000002), where Windows's runtimes divide and raise STATUS_INTEGER_DIVIDE_BY_ZERO; not compared by a test. `rand_s` uses RDRAND and, on a processor without it, a generator that is not secure. msvcrt's `frexp` and `modf` rules are checked by the `opos-rtl` host tests only (MinGW's msvcrt builds link their own). `_isctype` and `_isctype_l` give 0 for values outside -1..255 (and for negative ones in the C locale), where Windows classifies the low byte in the locale's code page (the UCRT's `_isctype(0x161, 0x1FF)` is 0x182 in 1252). The UCRT's `_s` scanf functions end a scan with a bad format (an unknown conversion, a width of 0, a size prefix that does not fit the conversion, a `%[` without `]`) quietly, as the other functions do, where Windows reports an invalid parameter (by default the program ends). |
| Build | `opos-rtl`'s host tests are not part of `cargo xtask test`; they run with `cargo test --release -p opos-rtl`. |
| Kernel heap | Small-object pages are never returned to the frame allocator. Large allocations need contiguous memory. No per-CPU caches. |
| Input | Never tried with a real i8042, mouse or USB device. A PS/2 mouse has the wheel and buttons 4 and 5 (IntelliMouse, ID 3 and 4) but no horizontal wheel; no WM_APPCOMMAND from media keys and those buttons; no keyboard LEDs, typematic or scan-code-set commands. The pointer has no acceleration curve and one shape (the arrow); the compositor scales absolute moves (tablets) to the screen, but no screenshot test drives it with the tablet. Keyboard and mouse bytes waiting together are delivered keyboard first (the i8042's order), so two events of different devices microseconds apart can be queued in the other order; each is stamped when the driver takes it. |
| USB | Only QEMU's devices have been tried. No SuperSpeed hubs (refused), streams or isochronous transfers, one interrupter, no power management (suspend, link power states), only the first configuration and alternate setting 0. Keyboards use the boot protocol: no LEDs, typematic or keys beyond the boot report's six; no HID output reports but for the motors of controllers, no buttons beyond five on a mouse, and one pointer per interface. Mass storage is bulk-only: a USB Attached SCSI device (it needs streams) is left unclaimed. One command at a time per device; no media change on removable units (a unit without a medium, as in an empty card reader, is left out), write protection not reported, no booting from a USB disk (its volumes come after boot, so none gets `C:`); a handle still open on an unplugged volume reads what the file system has cached (writes fail). Boot does not wait for USB, so a USB keyboard is usable a fraction of a second after the shell starts. |
| Console | ASCII only. Scrolling reads back from video memory, which is slow on real GPUs. What the kernel prints while a compositor owns the display does not appear on the screen (it still goes to serial). |
| Display | The firmware framebuffer (GOP), in the mode the loader picked (1280x800 in QEMU), or virtio-gpu in 2D mode in its preferred mode at boot; no mode setting (virtio-gpu's display events are logged and the screen keeps its size), one display. BGRX and RGBX framebuffers only (other bitmask layouts are reported, and opcomp.exe refuses them). The frame clock is virtual: there is no real vblank, so on real hardware presents can tear (QEMU copies the framebuffer on its own schedule; virtio-gpu has no vblank either). Presenting copies with the CPU (a full 1280x800 frame took 4.6-12 ms in QEMU; not yet measured on a quiet host). Frame waits wake ~1-2 ms late in QEMU on Windows, as other timers do. virtio-gpu: no 3D (virgl), blobs or EDID, one scan-out used, the scan-out's backing must be physically contiguous (4 MiB at 1280x800), a dead device is not replaced by the framebuffer while the system runs, the cursor plane shows only the arrow the compositor gives it (no program cursors yet), and while the console shows, its display thread wakes four times a second to flush rows printed with interrupts off (once a second while a compositor owns the screen). One of six GUI runs on virtio-gpu, before the driver looked at the used ring itself after a missed interrupt, left the console unflushed for more than 5 s after the compositor ended and moved the cursor plane up to 0.3 s late; the cause was not found. The six runs since passed with `gpu_polled=0` in `display_present` (the number of waits that ended without their interrupt), and the harness lists the kernel's threads if the console check fails again. QEMU's screenshots cannot show a hardware cursor or whether a transfer was flushed (the GUI test draws the plane from the kernel's report, the self-tests count the flushes). The display event path is not tested (QEMU raises it only when a window of its own display is resized). Not measured on hardware. |
| Compositor | Nothing starts the desktop at boot: the kernel shell's `run opcomp desktop` does. The theme's look is OpOS's own, not Windows 11's (Mica, its glyphs and shadow); captions of child windows (MDI) have no buttons; no system menu. Under TCG the open and close animations miss ticks (on a busy host 33-53 fps for the theme program's windows, 16-24 fps for a real program opening while the launcher closes), and the launcher's pop five or six of its ten (24-27 fps; see Measurements): every frame of them draws whole windows scaled and faded and blurs their glass backdrops again. A glass layer's kept backdrop cannot serve the launcher's pop, as its own shadow, under its glass, changes every frame. When a window is sized, the program's new pictures come 30-50 times a second (it repaints itself at each size). The blur's radius is at most 9. `opcomp` alone runs a ten-second animation with the pointer, which Esc ends; no test runs it, though it uses the same code as the test scenes. Composition runs on one thread. Damage regions with more than 32 rectangles are merged into bounding boxes, which redraws a little more than needed. More than 8 damage rectangles of one window between two reads of the scene merge into their bounding box. |
| Desktop shell | The launcher lists only the programs registered under `HKLM\SOFTWARE\OpOS\Shell\Programs`: its table of OpOS's own programs holds the Terminal, Task Manager, Settings, Notepad, the File Manager, the Image Viewer and the Calculator. The dock's icons are coloured tiles with the first letter of the program's name or window title (the first letters of its first two words), not the programs' own icons; no window titles, previews, jump lists or context menus on the dock, no dragging to pin or reorder. Toasts come only through WM_COPYDATA to the shell (no `Shell_NotifyIcon` or Windows's toast notifications). The notifications panel has no test. One monitor; sizes for 96 DPI. A drag snaps at the screen's edges without Windows 11's snap layouts or groups; Win+arrow does nothing to a program that does not pass WM_SYSCOMMAND codes it does not know to DefWindowProc. Any program may register MOD_WIN hot keys (Windows keeps many for Explorer). |
| Terminal and command shell | The selection is drawn in reverse video (no colour of its own) and dragging past the window's edge does not scroll the view; a paste types at most 64K characters, as key events (no bracketed paste: no VT input). No settings, tabs, fonts or colour schemes of its own, no wrapping again on resize. A scroll or a change of colours redraws the whole window through gdi32's `SetDIBitsToDevice`, which copies pixel by pixel (~55 ms under TCG; typing redraws in about 1.4 ms, see Measurements). Characters Op Mono lacks, such as most of code page 437's pictures of control characters, show its missing glyph. opsh has no batch files, `&`, `&&`, `||`, `if`, `for`, `goto`, `call`, `start`, `pushd`, `ren` or `move`, and no command history (lines are edited by the console's own line input); ARCHITECTURE lists its differences from cmd. |
| Common dialogs | Windows's file dialog can be driven on the host without writing the registry only in its old style, so only that style is compared with Windows; the Explorer style follows the documentation. The Explorer style's several files are not compared with Windows (as above), and names with spaces in the old style are given whole (Windows gives their short names, which OpOS's disks do not have). Not built: the old style's own templates (OpOS's dialog is used), the places bar, sizing, shortcuts, network paths, Windows 11's "Show more fonts" link in the Font dialog, printers (PrintDlg and PageSetupDlg have none to offer; Yes in their box is taken as No). The Font dialog's lists are drawn by OpOS (each face in itself). The prompts' texts are OpOS's own (Windows 11 shows task dialogs whose texts a program cannot read); their captions and buttons are Windows's. The look is the theme's. |
| Notepad | No printing (OpOS has no printers: Page Setup and Print say so), no font colour or effects (as Windows's Notepad), no drag and drop, no right-to-left reading order; the settings last as long as the window (not kept in the registry). Large files are slow: the EDIT control lays out every line again after each change. |
| Task Manager and Settings | One page each: no tabs, no per-process disk, network or GPU columns, no tree of apps and background processes, no priorities or affinity; Settings' mode is one choice for programs and the shell (a mix can be set only in the registry; Windows's "Custom" sets each), no display modes (the display keeps the firmware's), no sounds, mouse or keyboard settings. Wallpapers are OpOS's own four; no picture files. |
| File Manager, Image Viewer and Calculator | The File Manager has one view (details) without a folder tree, file icons or thumbnails, drag and drop, search, properties or a Recycle Bin; File associations are its own table (images in the Image Viewer, text in Notepad), not the registry's. A copy keeps its original's last-write time and a move keeps every time, as Explorer's do. The Image Viewer zooms only to fit and 100 %, does not rotate or print and reads whole files (256 MB at most). The Calculator has only the standard mode, without memory keys or history. Dates are UTC (no time zones). |
| App Store and installer | No release key yet: `desktop/pkg/keys/release.pub` holds no key, so only keys in the registry are trusted. To add it: run `cargo xtask store-key new <file outside the repository>` (it refuses a path inside it) and keep that file offline; `cargo xtask store-key public <file>` prints the public key's 64 hex digits; put them on a line of `release.pub` (every build then trusts it) or, for one system, `reg set HKLM\SOFTWARE\OpOS\Store\TrustedKeys OpOS-release <hex>`; sign with `cargo xtask store-sign` (`desktop/pkg/keys/README.md` has the steps). Never commit the private file. The test key (`desktop/pkg/keys/TEST-KEY-NOT-SECRET.seed`) is public by design and trusted only by the images the harness tests. Plain HTTP only (every byte is checked against a signature; HTTPS waits for TLS in Phase 11). One repository at a time; no dependencies between packages, no per-user installs, no downloads resumed, no icons in the list; `.msi` files and setup programs are not run. The first catalogue from a location is taken as it comes, and catalogues do not expire: a server that goes on serving the last one accepted hides updates unnoticed (an older one is refused). Older versions are refused too (`oppkg /force` allows one). An app that runs is not updated or removed until it is closed |
| Windows and messages | No dialogs, menus, hooks, MDI (WS_EX_MDICHILD is refused), `BroadcastSystemMessage`. Frames and metrics are those of 96 DPI only. A `SendMessage` within a thread makes a system call to find the window's procedure (Windows reads it from memory shared with the kernel): see Measurements. `HWND_BROADCAST` sends with a 5-second timeout per window. Atom names compare without case for ASCII and Latin-1 only. kernel32 has no `GlobalAddAtom` family yet (the global atom table exists for property names). At most 65,533 windows at a time. |
| Window surfaces and painting | A program that paints its own frame in WM_NCPAINT on a top-level window is not shown doing so (the compositor draws frames), except in the room WM_NCCALCSIZE gave its client area. Window tests compare client areas' pixels only. No `ScrollWindow(Ex)`, `ScrollDC`, `LockWindowUpdate`, `ExcludeUpdateRgn`, WM_SYNCPAINT or WM_PRINT. A class or own DC is rebuilt when it is fetched again, not when the window moves under it. BeginPaint on a child whose class has CS_PARENTDC clips to the update region, as Windows does while part of the child is invalid; when the whole child is, Windows gives it the parent's whole client area (measured: with and without WS_CLIPCHILDREN) and OpOS still the child's; `GetDCEx` without DCX_USESTYLE still takes out a window's siblings or children when its style says so (Windows does not). `GetDC(NULL)` gives a DC with no pixels (programs never draw on the screen; the compositor does). The surface is the window's size at 32 bits whatever the program asks; DPI is 96. A window's old surface stays mapped in its process for two resizes. |
| Input routing | The US keyboard layout only: no other layouts, dead keys, IMEs or `LoadKeyboardLayout` (`ActivateKeyboardLayout` keeps the US one). No hooks (`SetWindowsHookEx`), `AttachThreadInput` or `BlockInput`. Programs' own cursors and every system cursor but the arrow are recorded, not drawn (the compositor draws the arrow, or nothing). DefWindowProc does not track the mouse leaving the frame itself (Windows posts WM_NCMOUSELEAVE after a click on the caption); no WM_MOUSEMOVE is made up when a window moves under a still cursor; outline dragging is not done. `indrag`'s moves and sizes have not been compared with Windows (the build PC drags outlines). `GetKeyState` and `GetAsyncKeyState` are system calls (~0.9 µs; Windows reads shared memory in ~1-3 ns). |
| Activation and focus | Only the rules measured with OpOS's own windows: when the active window hides or goes and neither its owner nor the next window below it in the z-order is one of the thread's windows that can take it, the foreground goes to nobody (Windows gives it to that window or another program's, at its own pace); `SetForegroundWindow` for another thread's window changes the state only (no messages to that thread); no foreground lock (any program may take the foreground with `SetForegroundWindow`; a window that activates itself takes it only if its thread has it, nobody has it, its thread got the last input or the foreground process started its process), no `AllowSetForegroundWindow`, `LockSetForegroundWindow`, `AttachThreadInput` or flashing. There is no topmost band: HWND_TOPMOST and HWND_NOTOPMOST act as HWND_TOP. |
| Standard controls | An edit control's margins are a third and a half of the font's average width, which is Windows's rule for OpOS's own fonts only: Windows takes them from each font's own data (measured: 0 for "MS Shell Dlg" and bitmap fonts, 3 for Segoe UI at 12 pixels, 2 and 1 for Courier New at 16), so in dialogs that ask for "MS Shell Dlg" OpOS's text starts 1-2 pixels further right (ChooseColor's three-digit boxes cut their last digit). `GetScrollInfo(SB_CTL)` of a window that is no scroll bar answers 1 on Windows, 0 on OpOS. Not done: `EM_SETHANDLE`/`EM_GETHANDLE` (the edit keeps its text itself), `LB_DIR`/`CB_DIR` (LB_ERR), the edit control's IME and right-to-left text, the combo box's `WM_MOUSEWHEEL`, ComboBoxEx and the common controls (comctl32). The look is the theme's, not Windows's (ARCHITECTURE lists the differences); an edit control draws the DEL character as the font's glyph, where Windows's falls back to another font. Some edges are not measured: whether BM_SETCHECK moves WS_TABSTOP between radio buttons, a drop-down combo box's selection while its list is dragged over, its notifications for CB_SHOWDROPDOWN FALSE. |
| Menus and accelerators | Left out: MNS_AUTODISMISS, MNS_DRAGDROP, MNS_MODELESS, menus that scroll (`cyMax`, a popup taller than the screen), WM_MENURBUTTONUP, WM_MENUDRAG and WM_MENUGETOBJECT, TPM_RECURSE, the menu animations, `TrackPopupMenuEx`'s exclusion rectangle (accepted, not used) and MDI's window menu. The mouse in menus (hovering, clicks on the bar and in popups, a click outside) is not compared with Windows: the C programs drive menus with keys. A popup's owner-drawn items get ODS_NOACCEL unless the keyboard opened the menu; on Windows it varies with the host's keyboard cues (two runs of `menutrack` on the build PC differed), so the test leaves the bit out. A program's own bitmaps in items are drawn plainly (no checked or disabled looks). The look is the theme's (a light panel with a border, rounded highlights), not Windows's; one keyboard-cue flag for all menu bars instead of each window's UI state. |
| Dialogs and MessageBox | `GetWindowLongPtr(DWLP_DLGPROC)` from the other kind (A or W) gives the procedure itself, where Windows gives a thunk. A multi-line edit's Escape in a dialog is not handled (not measured). UIS_INITIALIZE always hides focus rectangles and underlines (Windows decides by the last input and SPI_GETKEYBOARDCUES). `EndDialog` from another thread takes effect when the dialog's thread next gets a message. Focus saved and restored on activation is built but not compared (activation depends on the host). `GetNextDlgTabItem` and `GetNextDlgGroupItem` given a nested dialog itself are not measured. A message box is laid out with Windows 11's margins but OpOS's fonts, so its pixel size differs; no sounds (`MessageBeep` does nothing). |
| Clipboard | No CF_DIB, CF_DIBV5 or CF_BITMAP made from one another, no metafile formats (refused as Windows refuses bad ones), no CF_OWNERDISPLAY messages (WM_PAINTCLIPBOARD and the rest), no clipboard history; a bitmap on the clipboard is only a handle value (useful in the process that put it there). A paste into a single-line edit without ES_AUTOHSCROLL is not cut to its width; no multi-byte ANSI code pages. The copies made for another process's data live until the item leaves the clipboard. |
| Text and fonts | No kerning or other OpenType layout (GPOS, GSUB), no font fallback (characters a font lacks get its missing glyph; Windows takes them from another font), no `GetOutlineTextMetrics`, `GetGlyphOutline` or `GetKerningPairs` pairs (it returns none); `EnumFontFamilies(Ex)` lists OpOS's faces only (not the Windows names gdi32 maps to them), and no `EnumFonts`, no escapement or orientation (text is drawn level), no ClearType (coverage is grey), fonts with CFF outlines and font collections are refused. Fonts a program adds are its own, even with `AddFontResource` (Windows shares those with the session). The glyphs' pixels differ from Windows's own rasterizer and hinting (only metrics and placement are compared). DrawText draws control characters other than tab, CR and LF as the font's glyphs (Windows's depend on Uniscribe and font fallback), does not hide DT_EDITCONTROL's partly visible last line, and has no right-to-left reading. The fonts cover Windows-1252's characters only. |
| Image decoders | Used by the Image Viewer only: gdi32 has no `LoadImage` from files (user32's `LoadImage` and `LoadBitmap` read resources only). No progressive, arithmetic-coded, lossless, 12-bit or CMYK JPEG (refused with an error), no Exif orientation, no colour management (gAMA, cHRM, sRGB, iCCP and ICC profiles are ignored: samples are taken as sRGB), no 16-bit output, no GIF, ICO, TIFF or WebP, no decoding of only a part or a smaller version of an image. Windows's greyscale 16-bit PNG conversion rounds differently from its colour one (within 1; OpOS takes the high byte for both). JPEG decoding is about 3 times slower than Windows's (13 ms against 4.5 ms for 1080p 4:2:0 on the host; no SIMD), PNG about twice (22 against 12 ms). |
| gdi32 | No paths, arcs, chords, pies, `PolyDraw`, metafiles, printing, world transforms or map modes other than MM_TEXT, `MaskBlt`, `PlgBlt`, `TransparentBlt`, `AlphaBlend`, `GradientFill`. Ellipses, round rectangles and Bézier curves are Windows's polygons in sixteenths, exactly for every ellipse up to about 60 pixels and all of Orbits'; of large ones (500 pixels, at random) about 4% have one point 1/16 pixel off, from Windows's own fixed point, which is not reproduced. Not measured against Windows (close, but their pixels can differ): wide pens on curves, hatch patterns, slanted wide lines and their joins. GetDIBits's 256-colour table for a bitmap of more than 8 bits is Windows's in its first 10 entries only (so its 8-bit pixels differ). Colours missing from an 8 bpp palette take the nearest entry (Windows uses an approximate table); the bounding box of a polygon region ending in a spike too thin to hold a pixel is the rectangles' (Windows's reaches further). No halftone stretching (HALFTONE behaves as COLORONCOLOR). Run-length-encoded DIBs are refused. |
| ACPI | Tables are only discovered. There is no AML interpreter, so no power-off, no ACPI device enumeration and no power management. |
| Shell | A diagnostic tool inside the kernel; the user's shell is opsh in the Terminal (above). |
| Volumes | Drive letters follow disk order and are not remembered. No mount manager; USB disks' volumes are mounted when the device comes and dropped when it goes (their letters free again), and there are no other removable media. At most 128 volumes are mounted from one disk, and partitions that overlap one already mounted are skipped. |

## Missing

Everything else in the specification is not started. Planned phases are in
[docs/ROADMAP.md](docs/ROADMAP.md).

| Area | Items | Planned phase |
| --- | --- | --- |
| Structured exception dispatch | Software exceptions, the processor's exceptions, `__try`/`__except`/`__finally`, unwinding, the top-level filter and `longjmp` work (see Works). A stack overflow still ends the process at once: the kernel keeps no room below the stack for the handlers (Windows raises STATUS_STACK_OVERFLOW while a guard page's worth is left), so no handler sees it. The x87/SSE floating-point exceptions are delivered but not tested. The CONTEXT handlers get holds the x87 and SSE registers only: a handler that continues the thread after a processor exception, if it uses AVX instructions itself, can change the upper halves of the YMM registers (Windows saves the extended state with the context). An exception a handler raises and does not take itself is not marked EXCEPTION_NESTED_CALL as on Windows, and one that leaves a `__finally` block while an unwind runs it is not handled as a collided unwind (the new unwind starts afresh at the raise point); the C++ runtimes tested do not depend on either (libgcc raises its own exception from inside an unwind handler, which works). **C++ in `/MD` programs** (the runtime in `vcruntime140.dll` and `vcruntime140_1.dll`, with Microsoft's `msvcp140.dll`): exceptions work (see Works). Not done: an SEH exception taken by `catch (...)` in code compiled `/EHa`, `_set_se_translator` (recorded, never called), exception specifications beyond `noexcept` and `throw()` (the list is checked, `bad_exception` is not thrown and no `unexpected` handler is called), an SEH exception leaving a destructor while unwinding (only C++ ones end the program), C++/CLI and WinRT, the readable names `type_info::name()` makes for templates (the decorated name comes back), and iostreams: msvcp140.dll starts, but its `cin` and `cout` buffers read the C streams' buffer pointers, which OpOS's FILE has none for (they get cells of no meaning), and locale time names, wide file names and `std::filesystem` fail. `type_info::name()` gives the readable names of built-in, class, union, enum, pointer, reference, array, function, member-pointer and template types; local classes, lambdas, templates with pointer, floating-point or member-pointer arguments, and noexcept function types still come back decorated. An MSVC `/MT` program that calls `type_info::name()` (the static runtime's own copy) usually hangs when it is the process's only thread; the cause is not found. `GetLogicalProcessorInformationEx` answers RelationGroup, RelationProcessorPackage (one package holding every processor; the real topology is not read) and RelationNumaNode (one node); the other relations fail with ERROR_CALL_NOT_IMPLEMENTED. Programs that ship their own MinGW runtime DLLs (`libstdc++-6.dll`, `libgcc_s_seh-1.dll`) were not tried. `std::async` works (MSVC runs it on the Windows thread pool; see Works). winpthreads' `GetThreadContext`, `SetThreadContext`, `SetProcessAffinityMask` and `SetThreadPriority` (other than normal) exist and fail with ERROR_CALL_NOT_IMPLEMENTED, as does `SetSystemTime` (`GetProcessTimes` and `GetThreadTimes` work since piece 14); `FormatMessageA` knows 38 system errors. | 4 (first item: handlers on a stack overflow) |
| Windows, beyond Phase 4 | Thread pool I/O (`CreateThreadpoolIo`), `BindIoCompletionCallback`, console I/O functions of the C runtimes (`_getch`, `_cscanf`...), services, security (tokens, ACLs), COM between processes | 4-6 |
| Networking | Phase 6 is built (see Works). IP-level socket options (IP_TTL, IP_TOS, IP_MULTICAST_*, IP_HDRINCL, IP_PKTINFO and the like: getsockopt and setsockopt answer WSAENOPROTOOPT), which the roadmap's piece 13 did not include, are not planned in a phase yet. Not in piece 6: layered service providers, WSAPoll over more than 1,024 entries, TransmitFile of more than 64 MiB in one call, TransmitPackets, WSAIoctl's routing and multicast codes; a refused connection is tried twice more, 500 ms apart (Windows took 2 s on 127.0.0.1 on the build PC); GetAddrInfoExW with an OVERLAPPED finishes before it returns. Not in piece 8: scope ids in programs' addresses are not read (a link-local destination goes out of the interface that knows the neighbour, else the first), IPv6 checksum offload, DHCPv6, temporary addresses (RFC 8981), IPv6 static addresses and routes from the registry, multicast sockets. Not in piece 7: a cache shared by processes (no DNS client service), DnsQuery's other functions (DnsQueryEx, DnsModifyRecordsInSet...), GetHostNameW, the services file read from disk (a built-in table), LLMNR, mDNS and NetBIOS names. Not in piece 5: out-of-band data (SIOCATMARK always says none; MSG_OOB sends are refused). Not in piece 4: virtio-net's checksum offloads run only over a tap backend (not in the harness), the control queue and its receive filter, TCP segmentation offload, ECN, timestamps offered on active opens (Windows does not offer them either). Not in piece 2: DHCPRELEASE and DHCPINFORM, ICMP redirects (ignored), forwarding between interfaces, joining multicast groups. Not in piece 11: GetAdaptersAddresses lists no multicast or anycast addresses and no WINS servers; the routes iphlpapi reports are drawn in Windows's shape from the stack's addresses and gateways, not read from its table; the module table classes carry no module information; IcmpSendEcho's TOS is not sent; NotifyIpInterfaceChange's thread looks for changes every 100 ms; `ipconfig` has no `/release`, `/renew` or DNS cache options, `netstat` no `-s`, and without `-n` netstat names only remote addresses; OpOS's `ping.exe` run on Windows from the build folder cannot open an ICMP handle (error 8): Windows loads OpOS's own `iphlpapi.dll` beside it (it is not one of Windows's KnownDLLs), whose AFD open fails on Windows's AFD. TLS (Schannel, WinHTTP) is planned for the first pieces of Phase 11 | 6 |
| Audio & input | Done (Phase 7, above). Not in the plan: recording from microphones, HDMI audio, USB headsets, MIDI, exclusive mode | 7 |
| GPU | GPU drivers beyond the firmware framebuffer, own graphics layer | 8 |
| Gaming | Direct3D 9/10/11/12 translation, Game Mode | 9 |
| Drivers | NT-compatible kernel-mode driver model | 10 |
| Op Browser | HTML/CSS engine, JavaScript engine with JIT, DOM, Canvas, WebGL, WebAssembly, test262 and Web Platform Tests, browser UI | 11+ |

## Spec targets vs. measurements

| Target | Status |
| --- | --- |
| Idle RAM < 200 MB | Not re-measured with storage mounted (~2.4 MiB after boot in Phase 2). Not meaningful until there is a desktop. |
| Idle CPU < 1 % | Guest CPUs 100 % idle with no timer ticks. QEMU itself uses ~0.5-1 % of a host core. |
| Disk < 2 GB | 16 MiB ISO. |
| Boot < 5 s | ~1.8 s from the ISO and ~1.4 s from an installed disk, in QEMU/TCG including firmware. Real hardware not measured. |
| GUI at 60 fps (Phase 5's exit) | Reached under QEMU/TCG since Phase 8 piece 12, on a quiet host: all 21 frame-time tests at 60.0 fps with 8 processors and with 4 (above, "Phase 8"). On a busy host some still miss a tick or two. Fewer than 4 processors were not measured since. OpOS has not run on real hardware to show it there. |
