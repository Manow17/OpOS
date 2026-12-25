//! In-kernel self-tests.
//!
//! Run when the command line contains `opos.test` (the QEMU harness passes it
//! through fw_cfg, so the tests boot the exact image that ships). Results go
//! to the serial port; QEMU's isa-debug-exit device reports the verdict as
//! the emulator's exit code.

use crate::arch::{apic, cpu, idt, ioapic, port, vectors};
use crate::console::{self, Surface};
use crate::drivers::ps2;
use crate::mm::{HHDM, PAGE_SIZE, heap, kstack, pmm, vmm};
use crate::sched::{self, Mutex, Semaphore, bench};
use crate::{acpi, boot, font, fwcfg, percpu, probe, registry, shell, smp, sync::SpinLock, time};
use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use opos_bootinfo::MemoryKind;

type TestResult = Result<(), String>;

mod asyncio;
mod audio;
mod chain;
mod devmem;
mod display;
mod gamemode;
mod gpu;
mod hda;
mod input;
mod modes;
mod net;
mod netdns;
mod netstack;
mod nettcp;
mod netv6;
mod objects;
mod pads;
mod priority;
mod rawinput;
mod sections;
mod timers;
mod usb;
mod usb_storage;
mod virtio_gpu;
mod windows;
mod xbox;
mod xe;
mod xe_display;

macro_rules! check {
    ($cond:expr) => {
        if !$cond {
            return Err(format!("check failed: {}", stringify!($cond)));
        }
    };
    ($cond:expr, $($msg:tt)+) => {
        if !$cond {
            return Err(format!($($msg)+));
        }
    };
}

static RUNNING: AtomicBool = AtomicBool::new(false);

pub fn is_running() -> bool {
    RUNNING.load(Ordering::Relaxed)
}

/// Reports the result through QEMU's isa-debug-exit device (iobase 0xf4).
/// QEMU exits with (value << 1) | 1: 33 = success, 35 = failure. On other
/// machines the write does nothing and the CPU halts.
pub fn exit_qemu(success: bool) -> ! {
    // SAFETY: port 0xf4 is the debug-exit device under the test harness.
    unsafe { port::outl(0xF4, if success { 0x10 } else { 0x11 }) };
    cpu::halt_forever();
}

type Tests = &'static [(&'static str, fn() -> TestResult)];

/// Phase 7's tests: a list in each piece's own file.
const PHASE7: &[Tests] = &[priority::TESTS, timers::TESTS, hda::TESTS, audio::TESTS, pads::TESTS, xbox::TESTS, rawinput::TESTS];

/// Phase 8's tests, which run in a start of their own (`opos.gpustep`).
const PHASE8: &[Tests] = &[gpu::TESTS, devmem::TESTS, display::SCREENS, display::PRESENTS, chain::TESTS, modes::TESTS, xe::TESTS, xe_display::TESTS];

/// Phase 9's, in the same start.
const PHASE9: &[Tests] = &[gamemode::TESTS];

const TESTS: Tests = &[
    ("boot_memory_map_is_sorted_and_disjoint", boot_memory_map_is_sorted_and_disjoint),
    ("cpu_protection_features_enabled", cpu_protection_features_enabled),
    ("kernel_sections_have_exact_permissions", kernel_sections_have_exact_permissions),
    ("direct_map_covers_all_usable_ram", direct_map_covers_all_usable_ram),
    ("kernel_text_is_write_protected", kernel_text_is_write_protected),
    ("null_page_is_unmapped", null_page_is_unmapped),
    ("page_fault_reports_faulting_address", page_fault_reports_faulting_address),
    ("breakpoint_exception_returns", breakpoint_exception_returns),
    ("no_stray_interrupts", no_stray_interrupts),
    ("pmm_frames_are_unique_and_reusable", pmm_frames_are_unique_and_reusable),
    ("pmm_contiguous_alignment", pmm_contiguous_alignment),
    ("vmm_map_translate_unmap", vmm_map_translate_unmap),
    ("uncached_mapping_sets_cache_bits", uncached_mapping_sets_cache_bits),
    ("mmio_mapping_is_write_combining", mmio_mapping_is_write_combining),
    ("heap_box_vec_string", heap_box_vec_string),
    ("heap_mixed_size_stress", heap_mixed_size_stress),
    ("heap_large_aligned_allocations", heap_large_aligned_allocations),
    ("spinlock_exclusion_and_irq_restore", spinlock_exclusion_and_irq_restore),
    ("colored_print_waits_for_the_console", colored_print_waits_for_the_console),
    ("tsc_calibration_plausible", tsc_calibration_plausible),
    ("glyph_rendering_matches_font", glyph_rendering_matches_font),
    ("acpi_tables_valid", acpi_tables_valid),
    ("acpi_cpu_count_matches_harness", acpi_cpu_count_matches_harness),
    ("fw_cfg_command_line", fw_cfg_command_line),
    // Phase 1: interrupts, SMP, scheduler, input.
    ("smp_all_cpus_online", smp_all_cpus_online),
    ("every_cpu_has_its_own_state", every_cpu_has_its_own_state),
    ("legacy_irqs_routed_through_ioapic", legacy_irqs_routed_through_ioapic),
    ("sleep_is_accurate", sleep_is_accurate),
    ("sleepers_wake_in_deadline_order", sleepers_wake_in_deadline_order),
    ("threads_spread_across_cpus", threads_spread_across_cpus),
    ("time_slices_share_a_cpu", time_slices_share_a_cpu),
    ("higher_priority_wakeup_preempts", higher_priority_wakeup_preempts),
    ("lower_priority_waiter_no_timer_storm", lower_priority_waiter_no_timer_storm),
    ("token_ring_across_cpus", token_ring_across_cpus),
    ("mutex_counter_is_exact", mutex_counter_is_exact),
    ("semaphore_producer_consumer", semaphore_producer_consumer),
    ("wakeup_latency", wakeup_latency),
    ("join_reclaims_thread_stacks", join_reclaims_thread_stacks),
    ("kernel_stack_has_guard_page", kernel_stack_has_guard_page),
    ("tlb_shootdown_reaches_every_cpu", tlb_shootdown_reaches_every_cpu),
    ("tlb_shootdown_waits_for_a_slow_cpu", tlb_shootdown_waits_for_a_slow_cpu),
    ("idle_cpus_stay_asleep", idle_cpus_stay_asleep),
    ("clock_calibration", clock_calibration),
    ("long_command_line", long_command_line),
    ("keyboard_scancode_translation", keyboard_scancode_translation),
    // Phase 2: user mode.
    ("cpu_hardening_enabled", cpu_hardening_enabled),
    ("user_hello_runs", user_hello_runs),
    ("user_memory_released_on_exit", user_memory_released_on_exit),
    ("user_test_suite_passes", user_test_suite_passes),
    ("user_faults_kill_only_their_process", user_faults_kill_only_their_process),
    ("user_cpu_hog_is_preempted_and_killed", user_cpu_hog_is_preempted_and_killed),
    ("image_pages_shared_between_processes", image_pages_shared_between_processes),
    ("address_spaces_are_isolated", address_spaces_are_isolated),
    ("malformed_images_rejected", malformed_images_rejected),
    // Phase 2 security review regressions.
    ("syscall_entry_hardened", syscall_entry_hardened),
    ("interrupt_entry_clears_ac", interrupt_entry_clears_ac),
    ("fpu_initial_state_is_clean", fpu_initial_state_is_clean),
    ("wait_rechecks_kill_after_blocking", wait_rechecks_kill_after_blocking),
    ("stray_nmi_is_ignored", stray_nmi_is_ignored),
    ("kill_before_first_run_is_not_lost", kill_before_first_run_is_not_lost),
    ("kill_reaches_waiting_threads", kill_reaches_waiting_threads),
    ("exit_status_never_still_active", exit_status_never_still_active),
    ("exited_processes_are_freed", exited_processes_are_freed),
    ("timed_waits_leave_no_timer_entries", timed_waits_leave_no_timer_entries),
    ("kernel_writes_to_image_pages_copy_first", kernel_writes_to_image_pages_copy_first),
    ("memory_exhaustion_kills_only_the_process", memory_exhaustion_kills_only_the_process),
    // Phase 3: storage.
    ("pci_devices_enumerated", pci_devices_enumerated),
    ("device_interrupt_vectors_dispatch", device_interrupt_vectors_dispatch),
    ("disks_read_write_flush", disks_read_write_flush),
    ("volumes_partition_format_mount", volumes_partition_format_mount),
    ("files_on_every_volume", files_on_every_volume),
    ("file_locks_are_bounded", file_locks_are_bounded),
    ("parallel_file_stress_and_remount", parallel_file_stress_and_remount),
    ("file_throughput", file_throughput),
    ("user_file_syscalls", user_file_syscalls),
    ("programs_run_from_disk", programs_run_from_disk),
    ("disk_program_released_while_volume_busy", disk_program_released_while_volume_busy),
    ("disk_images_shared_between_processes", sections::disk_images_shared_between_processes),
    ("memory_sections_shared_and_charged", sections::memory_sections_shared_and_charged),
    ("file_sections_coherent_with_file_io", sections::file_sections_coherent_with_file_io),
    ("windows_program_with_imports_runs", windows_program_with_imports_runs),
    ("fat_alias_paths_are_bounded", fat_alias_paths_are_bounded),
    ("overlapping_partitions_are_not_mounted", overlapping_partitions_are_not_mounted),
    // Phase 4: registry.
    ("registry_keys_values_and_handles", registry_keys_values_and_handles),
    ("registry_hive_file_saved_and_loaded", registry_hive_file_saved_and_loaded),
    ("registry_names_the_system_sounds", registry_names_the_system_sounds),
    ("registry_names_the_version", registry_names_the_version),
    // Phase 4: synchronisation objects, pipes, console input.
    ("events_semaphores_and_mutants", objects::events_semaphores_and_mutants),
    ("wait_all_is_atomic", objects::wait_all_is_atomic),
    ("mutant_abandonment", objects::mutant_abandonment),
    ("timers_expire_and_repeat", objects::timers_expire_and_repeat),
    ("waits_time_out_cleanly", objects::waits_time_out_cleanly),
    ("named_objects_share_a_namespace", objects::named_objects_share_a_namespace),
    ("process_and_thread_objects_signal", objects::process_and_thread_objects_signal),
    ("console_input_modes", objects::console_input_modes),
    // Phase 4: APCs and thread suspension.
    ("suspended_threads_run_no_user_code", suspended_threads_run_no_user_code),
    ("windows_apcs_and_suspension", windows_apcs_and_suspension),
    ("mutex_waiter_survives_a_foreign_wake", mutex_waiter_survives_a_foreign_wake),
    // Phase 4: waitable file objects, completion ports, pipes.
    ("file_objects_signal_on_completion", asyncio::file_objects_signal_on_completion),
    ("completion_ports_queue_packets", asyncio::completion_ports_queue_packets),
    ("anonymous_pipes_quota_and_end", asyncio::anonymous_pipes_quota_and_end),
    ("named_pipes_messages_and_states", asyncio::named_pipes_messages_and_states),
    ("requests_done_only_when_written", asyncio::requests_done_only_when_written),
    // Phase 5: desktop.
    ("frame_clock_paces_waiters", display::frame_clock_paces_waiters),
    ("compositor_owns_and_presents_to_the_display", display::compositor_owns_and_presents_to_the_display),
    ("virtio_gpu_commands_and_errors", virtio_gpu::virtio_gpu_commands_and_errors),
    ("virtio_gpu_scanout_and_cursor", virtio_gpu::virtio_gpu_scanout_and_cursor),
    ("raw_input_ring_and_ps2_decoding", input::raw_input_ring_and_ps2_decoding),
    ("injected_input_arrives_in_order", input::injected_input_arrives_in_order),
    ("atom_tables_count_and_compare", windows::atom_tables_count_and_compare),
    ("windows_and_messages_from_user_mode", windows::windows_and_messages_from_user_mode),
    ("clipboard_limits_and_rendering", windows::clipboard_limits_and_rendering),
    ("gui_calls_touch_only_their_own", windows::gui_calls_touch_only_their_own),
    ("usb_hid_reports_decode", usb::usb_hid_reports_decode),
    ("usb_controller_that_does_not_answer", usb::usb_controller_that_does_not_answer),
    ("usb_devices_enumerated", usb::usb_devices_enumerated),
    ("usb_injected_input_arrives_in_order", usb::usb_injected_input_arrives_in_order),
    ("usb_devices_come_and_go", usb::usb_devices_come_and_go),
    ("usb_storage_commands", usb_storage::usb_storage_commands),
    ("disk_speeds_compared", usb_storage::disk_speeds_compared),
    ("usb_disk_unplugged_and_back", usb_storage::usb_disk_unplugged_and_back),
    // Phase 6: networking.
    ("kernel_random_numbers", net::kernel_random_numbers),
    ("net_interface_is_listed", net::net_interface_is_listed),
    ("net_frames_of_every_length", net::net_frames_of_every_length),
    ("net_frames_burst", net::net_frames_burst),
    ("net_link_down_and_up", net::net_link_down_and_up),
    ("net_device_reports_are_checked", net::net_device_reports_are_checked),
    ("net_checksum_offload", net::net_checksum_offload),
    ("net_receive_filter", net::net_receive_filter),
    ("net_full_receive_ring_holds_frames", net::net_full_receive_ring_holds_frames),
    ("net_virtio_merged_buffers", net::net_virtio_merged_buffers),
    ("net_e1000e_interrupt_throttling", net::net_e1000e_interrupt_throttling),
    ("net_stopped_device_is_given_up_on", net::net_stopped_device_is_given_up_on),
    ("net_tx_watch_counts_looks", net::net_tx_watch_counts_looks),
    ("net_tx_sleepers_share_the_interrupt", net::net_tx_sleepers_share_the_interrupt),
    ("net_link_speed_change_is_reported", net::net_link_speed_change_is_reported),
    ("net_busy_configuration_is_left_for_later", net::net_busy_configuration_is_left_for_later),
    ("net_adapter_keys_fill_gaps", net::net_adapter_keys_fill_gaps),
    ("sockets_refuse_hostile_arguments", windows::sockets_refuse_hostile_arguments),
    ("net_wake_when_due_by_sleep_time", net_wake_when_due_by_sleep_time),
];

/// The network step's tests (`opos.netstep`: a device on the harness's
/// peer and one on slirp), in an order that builds on itself (each still
/// takes the lease it needs when run alone).
const NET_TESTS: Tests = &[
    ("net_stack_interfaces", netstack::net_stack_interfaces),
    ("net_loopback", netstack::net_loopback),
    ("net_udp_buffer_charge", netstack::net_udp_buffer_charge),
    ("net_dhcp_lease", netstack::net_dhcp_lease),
    ("net_arp_both_ways", netstack::net_arp_both_ways),
    ("net_ping_both_ways", netstack::net_ping_both_ways),
    ("net_udp_echo", netstack::net_udp_echo),
    ("net_fragments", netstack::net_fragments),
    ("net_icmp_errors", netstack::net_icmp_errors),
    ("net_arp_conflict", netstack::net_arp_conflict),
    ("net_dhcp_lease_times", netstack::net_dhcp_lease_times),
    ("net_dhcp_init_reboot", netstack::net_dhcp_init_reboot),
    ("net_slirp", netstack::net_slirp),
    ("net_tcp_loopback", nettcp::net_tcp_loopback),
    ("net_tcp_connect_rate", nettcp::net_tcp_connect_rate),
    ("net_tcp_states", nettcp::net_tcp_states),
    ("net_tcp_peer_loss", nettcp::net_tcp_peer_loss),
    ("net_tcp_peer_sink", nettcp::net_tcp_peer_sink),
    ("net_tcp_peer_reorder", nettcp::net_tcp_peer_reorder),
    ("net_tcp_peer_zero_window", nettcp::net_tcp_peer_zero_window),
    ("net_tcp_peer_rst", nettcp::net_tcp_peer_rst),
    ("net_tcp_peer_refused", nettcp::net_tcp_peer_refused),
    ("net_tcp_peer_syn_retries", nettcp::net_tcp_peer_syn_retries),
    ("net_tcp_peer_sack", nettcp::net_tcp_peer_sack),
    ("net_tcp_peer_pmtu", nettcp::net_tcp_peer_pmtu),
    ("net_tcp_slirp", nettcp::net_tcp_slirp),
    ("net6_link_local", netv6::net6_link_local),
    ("net6_loopback", netv6::net6_loopback),
    ("net6_slaac", netv6::net6_slaac),
    ("net6_ping_both_ways", netv6::net6_ping_both_ways),
    ("net6_fragments", netv6::net6_fragments),
    ("net6_unreachable", netv6::net6_unreachable),
    ("net6_redirect", netv6::net6_redirect),
    ("net6_pmtu", netv6::net6_pmtu),
    ("net6_dad", netv6::net6_dad),
    ("net6_slirp", netv6::net6_slirp),
    ("net_dns_peer", netdns::net_dns_peer),
];

/// spin.exe's thread, once it runs user code.
fn running_thread(p: &Arc<proc::Process>) -> Result<Arc<sched::Thread>, String> {
    let t = proc::threads_of(p).into_iter().next().ok_or("spin.exe has no thread")?;
    let deadline = cpu::rdtsc() + time::us_to_ticks(2_000_000);
    while !t.user.as_ref().is_some_and(|u| u.has_entered_user()) || t.run_time() == 0 {
        check!(cpu::rdtsc() < deadline, "spin.exe never ran");
        sched::sleep_ms(1);
    }
    Ok(t)
}

fn suspended_threads_run_no_user_code() -> TestResult {
    // A thread busy in user mode (on another CPU, or preempted): suspended,
    // it stops at once, as many resumes as suspensions start it again, and
    // a suspended thread can still be killed.
    let p = proc::spawn("spin.exe", 0).map_err(|e| format!("spawn: {}", nt::name(e)))?;
    let t = running_thread(&p)?;
    check!(proc::suspend_thread(&t) == Ok(0), "first suspension");
    check!(proc::suspend_thread(&t) == Ok(1), "second suspension");
    sched::sleep_ms(20);
    let r1 = t.run_time();
    sched::sleep_ms(100);
    let ran = time::ticks_to_ns(t.run_time() - r1) / 1000;
    check!(ran < 2_000, "a suspended thread ran {ran} us in 100 ms");
    check!(t.state() == sched::State::Blocked, "a suspended thread is {}", t.state().name());
    check!(proc::resume_thread(&t) == 2, "first resume");
    sched::sleep_ms(30);
    let ran = time::ticks_to_ns(t.run_time() - r1) / 1000;
    check!(ran < 2_000, "a thread still suspended once ran {ran} us");
    check!(proc::resume_thread(&t) == 1, "second resume");
    let r2 = t.run_time();
    let deadline = cpu::rdtsc() + time::us_to_ticks(2_000_000);
    while t.run_time() < r2 + time::us_to_ticks(10_000) {
        check!(cpu::rdtsc() < deadline, "a resumed thread did not run");
        sched::sleep_ms(5);
    }
    check!(proc::resume_thread(&t) == 0, "resuming a running thread");
    check!(proc::suspend_thread(&t) == Ok(0), "third suspension");
    sched::sleep_ms(20);
    proc::terminate(&p, 0x66);
    let status = proc::wait_exit(&p, 2_000).ok_or("a suspended thread ignored the kill")?;
    check!(status == 0x66, "killed while suspended: exit status {:#x}", status as u32);
    check!(proc::suspend_thread(&t) == Err(nt::THREAD_IS_TERMINATING), "an ended thread was suspended");
    // The count stops at MAXIMUM_SUSPEND_COUNT; a thread created suspended
    // starts at 1, and a kill still ends it.
    let (p, t) = proc::spawn_suspended("spin.exe", 0).map_err(|e| format!("spawn: {}", nt::name(e)))?;
    for i in 1..proc::MAX_SUSPEND_COUNT {
        check!(proc::suspend_thread(&t) == Ok(i), "suspension {i}");
    }
    check!(proc::suspend_thread(&t) == Err(nt::SUSPEND_COUNT_EXCEEDED), "suspended past the maximum");
    check!(proc::never_started(&t), "a thread created suspended started");
    proc::terminate(&p, 0x67);
    let status = proc::wait_exit(&p, 2_000).ok_or("a thread suspended 127 times ignored the kill")?;
    check!(status == 0x67, "exit status {:#x}", status as u32);
    Ok(())
}

fn windows_apcs_and_suspension() -> TestResult {
    // w32thread.exe (win/samples) checks APC arguments, order and wake-ups,
    // NtTestAlert, an APC before a thread's start routine, a timer's
    // completion routine and suspend counts from user mode; it exits with
    // the number of failed checks.
    let status = run_user("w32thread.exe", 0, 30_000)?;
    check!(status == 0, "w32thread.exe: {} check(s) failed (status {:#x})", status, status as u32);
    Ok(())
}

pub fn run_all() -> ! {
    RUNNING.store(true, Ordering::Relaxed);
    // `opos.only=a+b` (OPOS_KTEST_ONLY=a,b in the harness) runs just the
    // tests named, for working on one part.
    let only = fwcfg::value("opos.only");
    let chosen = |name: &str| only.is_none_or(|o| o.split('+').any(|x| x == name));
    // The network step's machine runs the network tests, and only them.
    // So does the GPU step's.
    let tables: Vec<Tests> = if fwcfg::has_flag("opos.netstep") {
        vec![NET_TESTS]
    } else if fwcfg::has_flag("opos.gpustep") {
        [PHASE8, PHASE9].concat()
    } else {
        [TESTS].iter().chain(PHASE7).copied().collect()
    };
    let tests = || tables.iter().copied().flatten().filter(|(n, _)| chosen(n));
    kprintln!("OPOS-TEST-BEGIN count={}", tests().count());
    let (mut pass, mut fail) = (0, 0);
    for (name, test) in tests() {
        let start = time::now_us();
        let result = test();
        let us = time::now_us().saturating_sub(start);
        let _line = crate::log::lock();
        match result {
            Ok(()) => {
                pass += 1;
                kprint!("[TEST] {name} ... ");
                kcolor!(console::GREEN, "ok");
                kprintln!(" ({us} us)");
            }
            Err(msg) => {
                fail += 1;
                kprint!("[TEST] {name} ... ");
                kcolor!(console::RED, "FAILED");
                kprintln!(": {msg}");
            }
        }
    }
    kprintln!("OPOS-TEST-RESULT pass={pass} fail={fail}");
    exit_qemu(fail == 0);
}

// ---------------------------------------------------------------- boot ----

fn boot_memory_map_is_sorted_and_disjoint() -> TestResult {
    let regions = boot::data().regions();
    check!(!regions.is_empty(), "empty memory map");
    check!(!boot::data().regions_truncated, "memory map was truncated");
    for w in regions.windows(2) {
        check!(w[0].end() <= w[1].base, "regions overlap or are unsorted: {:#x}+{:#x} / {:#x}", w[0].base, w[0].len, w[1].base);
    }
    check!(regions.iter().any(|r| r.kind == MemoryKind::KERNEL_IMAGE), "kernel image region missing");
    check!(regions.iter().any(|r| r.kind == MemoryKind::KERNEL_STACK), "kernel stack region missing");
    let usable: u64 = regions.iter().filter(|r| r.kind == MemoryKind::USABLE).map(|r| r.len).sum();
    check!(usable >= 64 << 20, "only {} MiB usable", usable >> 20);
    Ok(())
}

// ----------------------------------------------------------------- cpu ----

fn cpu_protection_features_enabled() -> TestResult {
    let f = cpu::features();
    if f.nx {
        // SAFETY: EFER exists on every x86-64 CPU.
        check!(unsafe { cpu::rdmsr(cpu::MSR_EFER) } & cpu::EFER_NXE != 0, "EFER.NXE not set");
    }
    check!(cpu::read_cr0() & cpu::CR0_WP != 0, "CR0.WP not set");
    check!(cpu::read_cr4() & cpu::CR4_PGE != 0, "CR4.PGE not set");
    if f.pat {
        // SAFETY: PAT support was checked.
        let pat = unsafe { cpu::rdmsr(cpu::MSR_PAT) };
        check!(pat == cpu::PAT_VALUE, "PAT is {pat:#x}");
    }
    check!(cpu::read_cr3() & !0xFFF == vmm::kernel_pml4(), "not running on the kernel page tables");
    Ok(())
}

fn kernel_sections_have_exact_permissions() -> TestResult {
    use vmm::flags::*;
    let [text, rodata, data] = vmm::kernel_sections();
    let nx = vmm::nx();
    for (name, (start, end), want_w, want_nx) in
        [("text", text, false, false), ("rodata", rodata, false, nx != 0), ("data", data, true, nx != 0)]
    {
        let mut v = start;
        while v < end {
            let t = vmm::translate(v).ok_or_else(|| format!("{name} page {v:#x} not mapped"))?;
            check!((t.flags & WRITABLE != 0) == want_w, "{name} page {v:#x} has wrong W bit");
            check!((t.flags & NO_EXECUTE != 0) == want_nx, "{name} page {v:#x} has wrong NX bit");
            check!(t.flags & GLOBAL != 0, "{name} page {v:#x} is not global");
            check!(t.flags & USER == 0, "{name} page {v:#x} is user-accessible");
            v += PAGE_SIZE;
        }
    }
    Ok(())
}

fn direct_map_covers_all_usable_ram() -> TestResult {
    let mut large_pages = 0;
    for r in boot::data().regions().iter().filter(|r| r.kind == MemoryKind::USABLE) {
        for addr in [r.base, r.base + r.len / 2, r.end() - PAGE_SIZE] {
            let t = vmm::translate(HHDM + addr).ok_or_else(|| format!("RAM {addr:#x} missing from the direct map"))?;
            check!(t.phys == addr, "direct map of {addr:#x} points to {:#x}", t.phys);
            if t.size != vmm::PageSize::Size4K {
                large_pages += 1;
            }
        }
    }
    // Large RAM regions must use 2 MiB / 1 GiB pages (fewer TLB misses).
    check!(large_pages > 0, "the direct map uses only 4 KiB pages");
    Ok(())
}

fn kernel_text_is_write_protected() -> TestResult {
    let [text, _, _] = vmm::kernel_sections();
    // SAFETY: the write must fault; if it did not, the byte is restored.
    let original = probe::read_u64(text.0).map_err(|a| format!("cannot read kernel text at {a:#x}"))?;
    match unsafe { probe::write_u64(text.0, original) } {
        Err(addr) => {
            check!(addr == text.0, "fault reported at {addr:#x}");
            Ok(())
        }
        Ok(()) => Err(String::from("supervisor write to read-only kernel text succeeded (CR0.WP off?)")),
    }
}

fn null_page_is_unmapped() -> TestResult {
    check!(probe::read_u64(0).is_err(), "reading address 0 did not fault");
    check!(probe::read_u64(0x1000).is_err(), "the loader's identity map is still present");
    Ok(())
}

fn page_fault_reports_faulting_address() -> TestResult {
    // Inside the direct-map range but far beyond any RAM.
    let addr = HHDM + (30u64 << 40) + 0x123_4560;
    match probe::read_u64(addr) {
        Ok(v) => Err(format!("read of unmapped {addr:#x} returned {v:#x}")),
        Err(cr2) => {
            check!(cr2 == addr, "fault address {cr2:#x}, expected {addr:#x}");
            Ok(())
        }
    }
}

fn breakpoint_exception_returns() -> TestResult {
    let before = idt::breakpoint_count();
    // SAFETY: int3 is handled and returns.
    unsafe { core::arch::asm!("int3") };
    unsafe { core::arch::asm!("int3") };
    check!(idt::breakpoint_count() == before + 2, "breakpoint handler did not run twice");
    Ok(())
}

fn no_stray_interrupts() -> TestResult {
    check!(cpu::interrupts_enabled(), "tests should run with interrupts enabled");
    let (unexpected, errors) = (idt::unexpected_interrupt_count(), idt::apic_error_count());
    time::busy_wait_us(20_000);
    let n = idt::unexpected_interrupt_count() - unexpected;
    check!(n == 0, "{n} interrupts arrived on unassigned vectors");
    check!(idt::apic_error_count() == errors, "local APIC reported errors");
    check!(unexpected == 0, "{unexpected} interrupts on unassigned vectors since boot");
    Ok(())
}

// ------------------------------------------------------------------ mm ----

/// The pmm tests compare the free count before and after: the USB thread,
/// which sets up the USB devices (the USB disk with its volume) while the
/// first tests run, must be done allocating first.
fn usb_settled() -> TestResult {
    check!(!fwcfg::has_flag("opos.usb") || crate::drivers::usb::wait_idle(20_000), "the USB thread was still busy after 20 s");
    Ok(())
}

fn pmm_frames_are_unique_and_reusable() -> TestResult {
    usb_settled()?;
    let before = pmm::stats().free;
    let mut frames = Vec::with_capacity(4096);
    for i in 0..4096u64 {
        let f = pmm::alloc_frame().ok_or("out of frames")?;
        check!(f % PAGE_SIZE == 0 && f >= 0x10_0000, "bad frame {f:#x}");
        // SAFETY: we own the frame; it is in the direct map.
        unsafe { ((HHDM + f) as *mut u64).write(i ^ 0xA5A5_5A5A) };
        frames.push(f);
    }
    for (i, &f) in frames.iter().enumerate() {
        // SAFETY: as above.
        let v = unsafe { ((HHDM + f) as *const u64).read() };
        check!(v == i as u64 ^ 0xA5A5_5A5A, "frame {f:#x} was handed out twice");
    }
    let mut sorted = frames.clone();
    sorted.sort_unstable();
    sorted.dedup();
    check!(sorted.len() == frames.len(), "duplicate frames");
    // The vectors themselves use heap frames; release them before comparing.
    drop(sorted);
    for f in frames {
        pmm::free_frame(f);
    }
    check!(pmm::stats().free == before, "free count changed: {} -> {}", before, pmm::stats().free);
    Ok(())
}

fn pmm_contiguous_alignment() -> TestResult {
    usb_settled()?;
    let before = pmm::stats().free;
    let base = pmm::alloc_contiguous(64, 16).ok_or("no 64-frame block")?;
    check!(base % (16 * PAGE_SIZE) == 0, "block {base:#x} not 64 KiB aligned");
    for _ in 0..256 {
        let f = pmm::alloc_frame().ok_or("out of frames")?;
        let inside = f >= base && f < base + 64 * PAGE_SIZE;
        pmm::free_frame(f);
        check!(!inside, "frame {f:#x} allocated inside a reserved block");
    }
    pmm::free_contiguous(base, 64);
    check!(pmm::stats().free == before, "free count changed");
    Ok(())
}

fn vmm_map_translate_unmap() -> TestResult {
    use vmm::flags::*;
    let frame = pmm::alloc_frame_zeroed().ok_or("out of frames")?;
    let virt = vmm::SCRATCH_BASE + 0x5000;
    vmm::map(virt, frame, vmm::PageSize::Size4K, WRITABLE | vmm::nx()).map_err(|e| format!("map: {e:?}"))?;
    let t = vmm::translate(virt + 0x123).ok_or("not mapped after map")?;
    check!(t.phys == frame + 0x123, "translate gave {:#x}", t.phys);
    // SAFETY: just mapped.
    unsafe { (virt as *mut u64).write(0xDEAD_BEEF_CAFE_F00D) };
    // SAFETY: same frame through the direct map.
    let through_hhdm = unsafe { ((HHDM + frame) as *const u64).read() };
    check!(through_hhdm == 0xDEAD_BEEF_CAFE_F00D, "aliases disagree");
    check!(vmm::map(virt, frame, vmm::PageSize::Size4K, WRITABLE) == Err(vmm::MapError::AlreadyMapped));
    check!(vmm::unmap(virt) == Ok(frame), "unmap returned the wrong frame");
    check!(probe::read_u64(virt).is_err(), "page still readable after unmap");
    pmm::free_frame(frame);
    Ok(())
}

fn uncached_mapping_sets_cache_bits() -> TestResult {
    use vmm::flags::*;
    let frame = pmm::alloc_frame_zeroed().ok_or("out of frames")?;
    let virt = vmm::map_mmio(frame, PAGE_SIZE, vmm::Cache::Uncached);
    let t = vmm::translate(virt).ok_or("uncached mapping missing")?;
    check!(t.phys == frame);
    check!(t.flags & (PAT_4K | PCD | PWT) == PCD | PWT, "uncached mapping has cache bits {:#x}", t.flags & 0x98);
    check!(t.flags & NO_EXECUTE == vmm::nx(), "MMIO mapping is executable");
    // SAFETY: freshly mapped, zeroed frame.
    unsafe { probe::write_u64(virt, 7) }.map_err(|a| format!("write faulted at {a:#x}"))?;
    check!(probe::read_u64(HHDM + frame) == Ok(7), "uncached write not visible through the direct map");
    check!(probe::read_u64(virt + PAGE_SIZE).is_err(), "no guard page after an MMIO mapping");
    check!(vmm::unmap(virt) == Ok(frame));
    pmm::free_frame(frame);
    Ok(())
}

fn mmio_mapping_is_write_combining() -> TestResult {
    use vmm::flags::*;
    let Some(fb) = boot::data().framebuffer else { return Ok(()) };
    let mut result = Ok(());
    console::with_surface(|s| {
        let (x, y) = (s.width - 1, s.height - 1);
        let old = s.pixel(x, y).unwrap_or(0);
        s.put(x, y, 0x12_34_56);
        if s.pixel(x, y) != Some(0x12_34_56) {
            result = Err(String::from("framebuffer write did not read back"));
        }
        s.put(x, y, old);
    });
    result?;
    // The framebuffer was the first MMIO mapping.
    let t = vmm::translate(vmm::MMIO_BASE + (fb.phys_base % PAGE_SIZE)).ok_or("framebuffer not mapped")?;
    check!(t.phys == fb.phys_base, "framebuffer mapping points to {:#x}", t.phys);
    if cpu::features().pat {
        check!(t.flags & (PAT_4K | PCD | PWT) == PAT_4K | PCD | PWT, "framebuffer is not write-combining");
    }
    Ok(())
}

fn heap_box_vec_string() -> TestResult {
    let b = Box::new(0x1234_5678u64);
    check!(*b == 0x1234_5678);
    let mut v: Vec<u32> = Vec::new();
    for i in 0..10_000 {
        v.push(i);
    }
    check!(v.iter().map(|&x| u64::from(x)).sum::<u64>() == 49_995_000, "vector sum wrong");
    let s = format!("{}-{}", "OpOS", 2026);
    check!(s == "OpOS-2026");
    Ok(())
}

fn heap_mixed_size_stress() -> TestResult {
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut rand = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut blocks: Vec<Vec<u8>> = Vec::new();
    for round in 0..4u8 {
        for _ in 0..500 {
            let len = (rand() % 3000) as usize + 1;
            let fill = (rand() as u8) ^ round;
            blocks.push(vec![fill; len]);
        }
        // Free every other block, then verify the survivors.
        let mut i = 0;
        blocks.retain(|_| {
            i += 1;
            i % 2 == 0
        });
        for b in &blocks {
            let first = b[0];
            check!(b.iter().all(|&x| x == first), "heap block corrupted");
        }
    }
    let before = heap::stats().small_in_use;
    drop(blocks);
    check!(heap::stats().small_in_use < before, "small-object accounting did not shrink");
    Ok(())
}

fn heap_large_aligned_allocations() -> TestResult {
    use core::alloc::{GlobalAlloc, Layout};
    let a = heap::KernelAllocator;
    for (size, align) in [(1 << 20, 4096), (3 << 20, 2 << 20), (8192 + 1, 8192)] {
        let layout = Layout::from_size_align(size, align).unwrap();
        // SAFETY: valid non-zero layout; freed below.
        let p = unsafe { a.alloc(layout) };
        check!(!p.is_null(), "allocation of {size} bytes failed");
        check!(p as usize % align == 0, "allocation not {align}-aligned");
        unsafe {
            p.write(0x5A);
            p.add(size - 1).write(0xA5);
            check!(p.read() == 0x5A && p.add(size - 1).read() == 0xA5);
            a.dealloc(p, layout);
        }
    }
    Ok(())
}

/// A coloured print while another CPU has the console's lock (the display's
/// thread takes it without the print lock) must wait for it, not break it.
fn colored_print_waits_for_the_console() -> TestResult {
    static HELD: AtomicBool = AtomicBool::new(false);
    static DONE: AtomicBool = AtomicBool::new(false);
    if percpu::online().count() < 2 {
        return Ok(());
    }
    for _ in 0..20 {
        DONE.store(false, Ordering::Release);
        let holder = sched::spawn("console-holder", || {
            let _held = console::CONSOLE.lock();
            HELD.store(true, Ordering::Release);
            // Longer than `set_color` tries.
            time::busy_wait_us(50_000);
            HELD.store(false, Ordering::Release);
            DONE.store(true, Ordering::Release);
        });
        // On this holder's CPU, it is over before this sees it: once more.
        while !HELD.load(Ordering::Acquire) && !DONE.load(Ordering::Acquire) {
            core::hint::spin_loop();
        }
        let met = HELD.load(Ordering::Acquire);
        if met {
            kcolor!(console::FG, "");
            check!(!HELD.load(Ordering::Acquire), "the print did not wait");
        }
        holder.join();
        if met {
            let end = cpu::rdtsc() + time::us_to_ticks(500_000);
            while console::CONSOLE.try_lock().is_none() {
                if cpu::rdtsc() > end {
                    // SAFETY: nobody has it; without this no report comes.
                    unsafe { console::CONSOLE.force_unlock() };
                    return Err("the console's lock is broken".into());
                }
            }
            return Ok(());
        }
    }
    Err("the holder never ran beside this".into())
}

fn spinlock_exclusion_and_irq_restore() -> TestResult {
    let lock = SpinLock::new(5u32);
    let was_enabled = cpu::interrupts_enabled();
    cpu::enable_interrupts();
    {
        let mut g = lock.lock();
        check!(!cpu::interrupts_enabled(), "interrupts on while a lock is held");
        check!(lock.try_lock().is_none(), "try_lock succeeded on a held lock");
        *g += 1;
    }
    check!(cpu::interrupts_enabled(), "interrupt state not restored");
    sched::without_interrupts(|| {
        let g = lock.try_lock();
        check!(g.as_deref() == Some(&6), "try_lock failed on a free lock");
        drop(g);
        check!(!cpu::interrupts_enabled(), "a guard enabled interrupts it had not disabled");
        Ok(())
    })?;
    check!(!lock.is_locked());
    if !was_enabled {
        cpu::disable_interrupts();
    }
    Ok(())
}

// ---------------------------------------------------------------- time ----

fn tsc_calibration_plausible() -> TestResult {
    let hz = time::tsc_hz();
    check!((100_000_000..20_000_000_000).contains(&hz), "TSC frequency {hz} Hz is implausible");
    let t0 = time::now_us();
    time::busy_wait_us(5_000);
    let dt = time::now_us() - t0;
    check!((5_000..50_000).contains(&dt), "5 ms busy wait measured {dt} us");
    Ok(())
}

// ------------------------------------------------------------- console ----

fn glyph_rendering_matches_font() -> TestResult {
    const W: usize = 16;
    const H: usize = 20;
    let mut buf = vec![0u32; W * H];
    // SAFETY: `buf` holds W*H pixels.
    let mut s = unsafe { Surface::new(buf.as_mut_ptr(), W, H, W, [0xFF0000, 0x00FF00, 0x0000FF]) };
    for c in ['A', 'g', '#', '~', '0'] {
        s.fill_rect(0, 0, W, H, 0);
        s.draw_glyph(1, 2, c, 2, 0xFFFFFF, 0x000000);
        let g = font::glyph(c);
        for gy in 0..font::HEIGHT {
            for gx in 0..font::WIDTH {
                let want = (g[gy] >> (font::WIDTH - 1 - gx)) & 1 != 0;
                for (dx, dy) in [(0, 0), (1, 1)] {
                    let got = s.pixel(1 + gx * 2 + dx, 2 + gy * 2 + dy) == Some(0xFFFFFF);
                    check!(got == want, "glyph {c:?} pixel ({gx},{gy}) wrong");
                }
            }
        }
    }
    check!(s.pixel(0, 0) == Some(0), "drawing outside the cell");
    drop(buf);
    Ok(())
}

// ---------------------------------------------------------------- acpi ----

fn acpi_tables_valid() -> TestResult {
    let info = acpi::info().ok_or("ACPI not initialised")?;
    check!(info.table_count >= 3, "only {} ACPI tables", info.table_count);
    for t in info.tables() {
        let sig = core::str::from_utf8(&t.signature).unwrap_or("?");
        check!(t.checksum_ok, "bad checksum in {sig}");
        check!(t.phys != 0 && t.len >= 36, "{sig} has an invalid header ({:#x}, {} bytes)", t.phys, t.len);
    }
    check!(info.find(b"APIC").is_some(), "no MADT");
    check!(info.find(b"FACP").is_some(), "no FADT");
    check!(info.cpu_count >= 1, "MADT lists no CPUs");
    check!(info.lapic_phys != 0, "no local APIC address");
    Ok(())
}

fn acpi_cpu_count_matches_harness() -> TestResult {
    let Some(expected) = fwcfg::value("opos.expect_cpus") else { return Ok(()) };
    let expected: u32 = expected.parse().map_err(|_| "bad opos.expect_cpus")?;
    let found = acpi::info().ok_or("ACPI not initialised")?.cpu_count;
    check!(found == expected, "MADT lists {found} CPUs, harness started {expected}");
    Ok(())
}

fn fw_cfg_command_line() -> TestResult {
    check!(fwcfg::present(), "fw_cfg not detected");
    check!(fwcfg::has_flag("opos.test"), "command line {:?} lacks opos.test", fwcfg::cmdline());
    check!(fwcfg::value("opos.missing").is_none());
    Ok(())
}

// ----------------------------------------------------------------- smp ----

fn last_cpu() -> usize {
    percpu::online().last().map_or(0, |p| p.index)
}

fn smp_all_cpus_online() -> TestResult {
    let expected = acpi::info().map_or(1, |a| a.cpu_count as usize);
    let online = percpu::online_count();
    check!(online == expected, "{online} of {expected} CPUs online");
    let mut ids: Vec<u32> = percpu::online().map(|p| p.apic_id).collect();
    ids.sort_unstable();
    ids.dedup();
    check!(ids.len() == online, "two CPUs report the same APIC ID");
    Ok(())
}

/// Runs `f(cpu)` in a thread pinned to every online CPU and collects results.
fn on_each_cpu<T: Send + 'static>(f: fn(usize) -> T) -> Vec<(usize, T)> {
    let results = Arc::new(Mutex::new(Vec::new()));
    let handles: Vec<_> = percpu::online()
        .map(|p| {
            let r = results.clone();
            let cpu = p.index;
            sched::spawn_with("per-cpu", 9, Some(cpu), move || {
                let v = f(cpu);
                r.lock().push((cpu, v));
            })
        })
        .collect();
    for h in &handles {
        h.join();
    }
    core::mem::take(&mut *results.lock())
}

fn every_cpu_has_its_own_state() -> TestResult {
    let results = on_each_cpu(|pinned| {
        sched::without_interrupts(|| {
            let p = percpu::this();
            // SAFETY: EFER and (if present) PAT exist on every x86-64 CPU.
            let efer = unsafe { cpu::rdmsr(cpu::MSR_EFER) };
            let pat = if cpu::features().pat { unsafe { cpu::rdmsr(cpu::MSR_PAT) } } else { cpu::PAT_VALUE };
            [
                p.index == pinned,
                p.apic_id == apic::id(),
                cpu::read_cr3() & !0xFFF == vmm::kernel_pml4(),
                !cpu::features().nx || efer & cpu::EFER_NXE != 0,
                cpu::read_cr0() & cpu::CR0_WP != 0,
                cpu::read_cr4() & cpu::CR4_PGE != 0,
                pat == cpu::PAT_VALUE,
            ]
        })
    });
    check!(results.len() == percpu::online_count(), "only {} CPUs ran their thread", results.len());
    const WHAT: [&str; 7] = [
        "GS points at another CPU's data",
        "APIC ID mismatch",
        "not on the kernel page tables",
        "NX not enabled",
        "CR0.WP not set",
        "global pages off",
        "PAT not programmed",
    ];
    for (cpu, checks) in results {
        for (ok, what) in checks.iter().zip(WHAT) {
            check!(*ok, "cpu{cpu}: {what}");
        }
    }
    Ok(())
}

fn legacy_irqs_routed_through_ioapic() -> TestResult {
    let bsp = percpu::get(0).ok_or("no CPU 0")?.apic_id;
    let mut lines = vec![(4u8, vectors::SERIAL, "COM1")];
    if ps2::present() {
        lines.push((1, vectors::KEYBOARD, "keyboard"));
    }
    if ps2::mouse_id().is_some() {
        lines.push((12, vectors::MOUSE, "mouse"));
    }
    for (irq, vector, name) in lines {
        let gsi = ioapic::isa_gsi(irq);
        let e = ioapic::redirection(gsi).ok_or_else(|| format!("no IO-APIC input for {name} (GSI {gsi})"))?;
        check!(e & 0xFF == u64::from(vector), "{name}: vector {:#x}", e & 0xFF);
        check!(e & (1 << 16) == 0, "{name}: input is masked");
        check!((e >> 56) as u32 == bsp, "{name}: routed to APIC {}", e >> 56);
    }
    Ok(())
}

// --------------------------------------------------------------- sched ----

fn sleep_is_accurate() -> TestResult {
    let mut worst = 0;
    for ms in [1u64, 5, 20] {
        let t0 = cpu::rdtsc();
        sched::sleep_ms(ms);
        let us = time::ticks_to_us(cpu::rdtsc() - t0);
        check!(us >= ms * 1000, "sleep({ms} ms) returned after {us} us");
        check!(us < ms * 1000 + 15_000, "sleep({ms} ms) took {us} us");
        worst = worst.max(us - ms * 1000);
    }
    kprintln!("OPOS-METRIC sleep_overshoot_us_max={worst} timer_mode={:?}", crate::timer::mode());
    Ok(())
}

fn sleepers_wake_in_deadline_order() -> TestResult {
    let order = Arc::new(Mutex::new(Vec::new()));
    let base = cpu::rdtsc() + time::us_to_ticks(5_000);
    let cpu = last_cpu();
    let handles: Vec<_> = [50u64, 10, 40, 20, 30]
        .into_iter()
        .map(|d| {
            let o = order.clone();
            sched::spawn_with("sleeper", 9, Some(cpu), move || {
                sched::sleep_until(base + time::us_to_ticks(d * 1000));
                o.lock().push(d);
            })
        })
        .collect();
    for h in &handles {
        h.join();
    }
    let got = order.lock().clone();
    check!(got == [10, 20, 30, 40, 50], "woke in order {got:?}");
    Ok(())
}

fn threads_spread_across_cpus() -> TestResult {
    let seen = Arc::new(AtomicU64::new(0));
    let n = percpu::online_count();
    let handles: Vec<_> = (0..n * 3)
        .map(|_| {
            let s = seen.clone();
            sched::spawn("spread", move || {
                let end = cpu::rdtsc() + time::us_to_ticks(30_000);
                while cpu::rdtsc() < end {
                    s.fetch_or(1 << sched::cpu_index(), Ordering::Relaxed);
                    core::hint::spin_loop();
                }
            })
        })
        .collect();
    for h in &handles {
        h.join();
    }
    let expected = percpu::online().fold(0u64, |m, p| m | 1 << p.index);
    let got = seen.load(Ordering::Relaxed);
    check!(got == expected, "threads ran on CPU mask {got:#b}, expected {expected:#b}");
    Ok(())
}

fn time_slices_share_a_cpu() -> TestResult {
    let cpu = last_cpu();
    let owner = Arc::new(AtomicU64::new(u64::MAX));
    let changes = Arc::new(AtomicU64::new(0));
    let end = cpu::rdtsc() + time::us_to_ticks(100_000);
    let handles: Vec<_> = (0..2u64)
        .map(|id| {
            let (o, c) = (owner.clone(), changes.clone());
            sched::spawn_with("slice", 9, Some(cpu), move || {
                while cpu::rdtsc() < end {
                    if o.swap(id, Ordering::Relaxed) != id {
                        c.fetch_add(1, Ordering::Relaxed);
                    }
                }
            })
        })
        .collect();
    for h in &handles {
        h.join();
    }
    let n = changes.load(Ordering::Relaxed);
    check!(n >= 8, "only {n} hand-overs between two CPU-bound threads in 100 ms");
    kprintln!("OPOS-METRIC timeslice_handovers_per_100ms={n}");
    Ok(())
}

fn higher_priority_wakeup_preempts() -> TestResult {
    let cpu = last_cpu();
    let stop = Arc::new(AtomicBool::new(false));
    let s = stop.clone();
    let low = sched::spawn_with("busy-low", 4, Some(cpu), move || {
        while !s.load(Ordering::Relaxed) {
            core::hint::spin_loop();
        }
    });
    sched::sleep_ms(5);
    let late = Arc::new(AtomicU64::new(u64::MAX));
    let l = late.clone();
    let high = sched::spawn_with("high", 20, Some(cpu), move || {
        let target = cpu::rdtsc() + time::us_to_ticks(10_000);
        sched::sleep_until(target);
        l.store(cpu::rdtsc().saturating_sub(target), Ordering::Relaxed);
    });
    high.join();
    stop.store(true, Ordering::Relaxed);
    low.join();
    let us = time::ticks_to_us(late.load(Ordering::Relaxed));
    check!(us < 5_000, "high-priority thread ran {us} us after its deadline");
    kprintln!("OPOS-METRIC preempting_wakeup_us={us}");
    Ok(())
}

/// Regression: a lower-priority thread queued behind a CPU-bound thread
/// used to re-arm an expired time slice forever (an interrupt storm).
fn lower_priority_waiter_no_timer_storm() -> TestResult {
    let cpu = last_cpu();
    let pc = percpu::get(cpu).ok_or("no such CPU")?;
    let irqs = Arc::new(AtomicU64::new(u64::MAX));
    let low_slot: Arc<Mutex<Option<Arc<sched::Thread>>>> = Arc::new(Mutex::new(None));
    let (r, slot) = (irqs.clone(), low_slot.clone());
    let high = sched::spawn_with("storm-high", 12, Some(cpu), move || {
        let spin_for = |us| {
            let end = cpu::rdtsc() + time::us_to_ticks(us);
            while cpu::rdtsc() < end {
                core::hint::spin_loop();
            }
        };
        // Use up the 3 ms time slice, then queue a lower-priority thread
        // behind us on this CPU (a local enqueue re-arms the timer).
        spin_for(5_000);
        *slot.lock() = Some(sched::spawn_with("storm-low", 4, Some(cpu), || {}));
        let before = pc.stats.timer_interrupts.load(Ordering::Relaxed);
        spin_for(30_000);
        r.store(pc.stats.timer_interrupts.load(Ordering::Relaxed) - before, Ordering::Relaxed);
    });
    high.join();
    if let Some(low) = low_slot.lock().take() {
        low.join();
    }
    let n = irqs.load(Ordering::Relaxed);
    check!(n <= 5, "{n} timer interrupts in 30 ms on a CPU whose only waiter has lower priority");
    Ok(())
}

/// Eight unpinned threads pass a token round-robin. Every hand-off wakes a
/// thread that may still be switching out on another CPU (the path where two
/// CPUs once could wait on each other forever).
fn token_ring_across_cpus() -> TestResult {
    const N: usize = 8;
    const ROUNDS: u64 = 2_000;
    let sems: Arc<Vec<Semaphore>> = Arc::new((0..N).map(|_| Semaphore::new(0)).collect());
    let passes = Arc::new(AtomicU64::new(0));
    let handles: Vec<_> = (0..N)
        .map(|i| {
            let (sems, passes) = (sems.clone(), passes.clone());
            sched::spawn("ring", move || {
                for _ in 0..ROUNDS {
                    sems[i].acquire();
                    passes.fetch_add(1, Ordering::Relaxed);
                    sems[(i + 1) % N].release();
                }
            })
        })
        .collect();
    let t0 = cpu::rdtsc();
    sems[0].release();
    for h in &handles {
        h.join();
    }
    let total = passes.load(Ordering::Relaxed);
    check!(total == N as u64 * ROUNDS, "{total} hand-offs, expected {}", N as u64 * ROUNDS);
    kprintln!("OPOS-METRIC token_ring_handoff_us={:.1}", time::ticks_to_ns(cpu::rdtsc() - t0) as f64 / 1000.0 / total as f64);
    Ok(())
}

fn mutex_counter_is_exact() -> TestResult {
    const THREADS: u64 = 8;
    const ITERS: u64 = 5_000;
    let m = Arc::new(Mutex::new(0u64));
    let handles: Vec<_> = (0..THREADS)
        .map(|_| {
            let m = m.clone();
            sched::spawn("mutex", move || {
                for _ in 0..ITERS {
                    *m.lock() += 1;
                }
            })
        })
        .collect();
    for h in &handles {
        h.join();
    }
    let total = *m.lock();
    check!(total == THREADS * ITERS, "counter is {total}, expected {}", THREADS * ITERS);
    let held = m.lock();
    check!(m.try_lock().is_none(), "try_lock succeeded on a held mutex");
    // A failed try_lock leaves the lock with its holder.
    check!(m.try_lock().is_none(), "a failed try_lock released the holder's lock");
    drop(held);
    check!(m.try_lock().is_some(), "try_lock failed on a free mutex");
    Ok(())
}

/// The `net` thread is woken for work due before the time it means to
/// sleep to, and not for a deadline equal to its own or later (the
/// thread stores that time under the stack's lock, so a call after its
/// pass compares with the time it will sleep to).
fn net_wake_when_due_by_sleep_time() -> TestResult {
    use crate::net::wake_needed;
    check!(wake_needed(5, 10), "work due before the thread wakes does not wake it");
    check!(wake_needed(0, u64::MAX), "work while the thread sleeps without a deadline does not wake it");
    check!(!wake_needed(10, 10), "a deadline equal to the thread's own wakes it (it would wake itself for ever)");
    check!(!wake_needed(11, 10), "work due after the thread's own deadline wakes it early");
    check!(!wake_needed(0, 0), "loopback work wakes a thread that runs again at once");
    Ok(())
}

/// Waits up to `ms` for `t` to block; false if it did not.
fn blocks_within(t: &Arc<sched::Thread>, ms: u64) -> bool {
    let deadline = cpu::rdtsc() + time::us_to_ticks(ms * 1000);
    while t.state() != sched::State::Blocked {
        if cpu::rdtsc() >= deadline {
            return false;
        }
        sched::sleep_ms(1);
    }
    true
}

/// A thread blocked on a mutex can be woken by something other than the
/// mutex (an APC queued to it, the last resume). It must leave no entry
/// behind in the mutex's queue: a stale one swallowed the wake-up of the
/// next waiter, which then slept on (and could not be killed).
fn mutex_waiter_survives_a_foreign_wake() -> TestResult {
    let m = Arc::new(Mutex::new(()));
    let (t_has_it, t_may_go, c_has_it) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    let held = m.lock();
    let t = {
        let (m, has, go) = (m.clone(), t_has_it.clone(), t_may_go.clone());
        sched::spawn("mutex-t", move || {
            let g = m.lock();
            has.store(true, Ordering::SeqCst);
            while !go.load(Ordering::SeqCst) {
                sched::sleep_ms(1);
            }
            drop(g);
        })
    };
    check!(blocks_within(&t, 2000), "the first waiter never blocked");
    // The wake an APC or a resume gives: the waiter finds the mutex still
    // held and waits again.
    sched::wake(&t);
    sched::sleep_ms(5);
    check!(blocks_within(&t, 2000), "the first waiter did not wait again");
    drop(held);
    let deadline = cpu::rdtsc() + time::us_to_ticks(2_000_000);
    while !t_has_it.load(Ordering::SeqCst) {
        check!(cpu::rdtsc() < deadline, "the first waiter never got the mutex");
        sched::sleep_ms(1);
    }
    let c = {
        let (m, has) = (m.clone(), c_has_it.clone());
        sched::spawn("mutex-c", move || {
            let _g = m.lock();
            has.store(true, Ordering::SeqCst);
        })
    };
    check!(blocks_within(&c, 2000), "the second waiter never blocked");
    t_may_go.store(true, Ordering::SeqCst);
    let deadline = cpu::rdtsc() + time::us_to_ticks(500_000);
    while !c_has_it.load(Ordering::SeqCst) && cpu::rdtsc() < deadline {
        sched::sleep_ms(1);
    }
    let woken = c_has_it.load(Ordering::SeqCst);
    if !woken {
        // Let the stranded waiter go, so the test can end.
        drop(m.lock());
    }
    t.join();
    c.join();
    check!(woken, "the second waiter was not woken when the mutex was released");
    Ok(())
}

fn semaphore_producer_consumer() -> TestResult {
    const N: u64 = 2_000;
    struct Queue {
        items: Semaphore,
        space: Semaphore,
        buf: Mutex<VecDeque<u64>>,
        in_order: AtomicBool,
    }
    let q = Arc::new(Queue {
        items: Semaphore::new(0),
        space: Semaphore::new(16),
        buf: Mutex::new(VecDeque::new()),
        in_order: AtomicBool::new(true),
    });
    let p = q.clone();
    let producer = sched::spawn_with("producer", 9, Some(0), move || {
        for i in 0..N {
            p.space.acquire();
            p.buf.lock().push_back(i);
            p.items.release();
        }
    });
    let c = q.clone();
    let consumer = sched::spawn_with("consumer", 9, Some(last_cpu()), move || {
        for expected in 0..N {
            c.items.acquire();
            if c.buf.lock().pop_front() != Some(expected) {
                c.in_order.store(false, Ordering::Relaxed);
            }
            c.space.release();
        }
    });
    producer.join();
    consumer.join();
    check!(q.in_order.load(Ordering::Relaxed), "items lost, duplicated or reordered");
    check!(q.buf.lock().is_empty() && q.items.available() == 0 && q.space.available() == 16);
    check!(!q.items.try_acquire(), "try_acquire took from an empty semaphore");
    check!(q.space.try_acquire() && q.space.available() == 15, "try_acquire failed on a free semaphore");
    Ok(())
}

fn wakeup_latency() -> TestResult {
    let same = bench::wake_latency(0, 0, 100);
    check!(same.samples == 100, "only {} samples", same.samples);
    let mut line = format!("OPOS-METRIC wake_same_cpu_us_avg={:.1}", same.avg_ns as f64 / 1000.0);
    let mut worst = same.avg_ns;
    if percpu::online_count() > 1 {
        let cross = bench::wake_latency(0, last_cpu(), 100);
        check!(cross.samples == 100, "only {} cross-CPU samples", cross.samples);
        line += &format!(
            " wake_cross_cpu_us_avg={:.1} wake_cross_cpu_us_max={:.1}",
            cross.avg_ns as f64 / 1000.0,
            cross.max_ns as f64 / 1000.0
        );
        worst = worst.max(cross.avg_ns);
    }
    kprintln!("{line}");
    check!(worst < 10_000_000, "average wake-up latency {} us", worst / 1000);
    Ok(())
}

fn join_reclaims_thread_stacks() -> TestResult {
    let settle = |limit: usize| {
        let end = cpu::rdtsc() + time::us_to_ticks(200_000);
        while kstack::stats().live > limit && cpu::rdtsc() < end {
            sched::sleep_ms(1);
        }
        kstack::stats().live
    };
    let base = kstack::stats();
    for _ in 0..2 {
        let handles: Vec<_> = (0..32u64)
            .map(|i| {
                sched::spawn("short", move || {
                    core::hint::black_box(i);
                })
            })
            .collect();
        for h in &handles {
            h.join();
            check!(h.state() == sched::State::Dead);
        }
        drop(handles);
        let live = settle(base.live);
        check!(live <= base.live, "{} stacks still allocated after join (was {})", live, base.live);
    }
    let slots = kstack::stats().slots;
    check!(slots <= base.slots + 32, "stacks are not reused: {} slots (was {})", slots, base.slots);
    Ok(())
}

fn kernel_stack_has_guard_page() -> TestResult {
    let me = sched::current();
    let (bottom, top) = me.stack_bounds().ok_or("the test thread has no stack")?;
    check!(probe::read_u64(bottom).is_ok() && probe::read_u64(top - 8).is_ok(), "stack not mapped");
    match probe::read_u64(bottom - 8) {
        Err(addr) => {
            check!(addr == bottom - 8, "fault at {addr:#x}");
            Ok(())
        }
        Ok(_) => Err(String::from("no guard page below the kernel stack")),
    }
}

fn tlb_shootdown_reaches_every_cpu() -> TestResult {
    use vmm::flags::WRITABLE;
    struct Shared {
        ready: Semaphore,
        go: Semaphore,
        saw: AtomicU64,
        faulted: AtomicU64,
    }
    let frame = pmm::alloc_frame_zeroed().ok_or("out of frames")?;
    let virt = vmm::SCRATCH_BASE + 0x20_000;
    vmm::map(virt, frame, vmm::PageSize::Size4K, WRITABLE | vmm::nx()).map_err(|e| format!("map: {e:?}"))?;
    // SAFETY: just mapped.
    unsafe { (virt as *mut u64).write(0x1234) };
    let s = Arc::new(Shared { ready: Semaphore::new(0), go: Semaphore::new(0), saw: AtomicU64::new(0), faulted: AtomicU64::new(0) });
    let n = percpu::online_count();
    let handles: Vec<_> = percpu::online()
        .map(|p| {
            let s = s.clone();
            sched::spawn_with("tlb", 9, Some(p.index), move || {
                // Load the translation into this CPU's TLB, then wait.
                if probe::read_u64(virt) == Ok(0x1234) {
                    s.saw.fetch_add(1, Ordering::Relaxed);
                }
                s.ready.release();
                s.go.acquire();
                if probe::read_u64(virt).is_err() {
                    s.faulted.fetch_add(1, Ordering::Relaxed);
                }
            })
        })
        .collect();
    for _ in 0..n {
        s.ready.acquire();
    }
    let before = smp::shootdown_count();
    check!(vmm::unmap(virt) == Ok(frame), "unmap failed");
    for _ in 0..n {
        s.go.release();
    }
    for h in &handles {
        h.join();
    }
    pmm::free_frame(frame);
    let (saw, faulted) = (s.saw.load(Ordering::Relaxed), s.faulted.load(Ordering::Relaxed));
    check!(saw == n as u64, "only {saw} of {n} CPUs could read the page before unmap");
    check!(faulted == n as u64, "{} CPUs still read the page after unmap", n as u64 - faulted);
    check!(n == 1 || smp::shootdown_count() > before, "no shootdown was sent");
    Ok(())
}

/// The harness puts `opos.last` behind a word of 2,000 characters.
fn long_command_line() -> TestResult {
    let Some(long) = fwcfg::value("opos.long") else { return Ok(()) };
    check!(long.len() == 2000, "a word of 2000 characters has {}", long.len());
    check!(fwcfg::has_flag("opos.last"), "the command line is cut");
    Ok(())
}

/// A CPU that answers late (here with interrupts off, on a busy host without
/// any time) holds a shootdown up and is no reason to panic.
fn tlb_shootdown_waits_for_a_slow_cpu() -> TestResult {
    const SLOW_US: u64 = 1_500_000;
    let me = sched::current();
    let others = percpu::online_count() - 1;
    if others == 0 {
        return Ok(());
    }
    let off = Arc::new(AtomicU64::new(0));
    let o = off.clone();
    let slow = sched::spawn_with("slow", me.priority() + 1, Some(1), move || {
        cpu::disable_interrupts();
        o.store(cpu::rdtsc(), Ordering::Release);
        time::busy_wait_us(SLOW_US);
        cpu::enable_interrupts();
    });
    let result = Arc::new(AtomicU64::new(0));
    let r = result.clone();
    sched::spawn_with("shooter", me.priority() + 1, Some(0), move || {
        while off.load(Ordering::Acquire) == 0 {
            sched::sleep_ms(1);
        }
        smp::serialize_all_cpus();
        r.store(cpu::rdtsc() - off.load(Ordering::Acquire), Ordering::Release);
    })
    .join();
    slow.join();
    let took = time::ticks_to_us(result.load(Ordering::Acquire));
    check!(took >= SLOW_US, "the shootdown was over after {took} us, before the slow CPU answered");
    Ok(())
}

/// The clock's rate is right however often the host held the machine up.
fn clock_calibration() -> TestResult {
    /// What a window takes, and a read of the port.
    const TRUE: u64 = 34_250_000;
    const READ: u64 = 4_000;
    let exact = time::Window { least: TRUE - READ, most: TRUE + READ };
    // Held up while the count was written, and at the end.
    let start = time::Window { least: TRUE - 20_000_000, most: TRUE + READ };
    let end = time::Window { least: TRUE - READ, most: TRUE + 65_000_000 };
    let both = time::Window { least: TRUE - 20_000_000, most: TRUE + 65_000_000 };
    let cases: [&[time::Window]; 5] = [&[exact; 3], &[end, exact, end], &[end, end, end, start], &[start, both, end], &[both, both, both, both, both, exact]];
    for case in cases {
        let mut next = case.iter().chain(core::iter::repeat(case.last().unwrap()));
        let ticks = time::window_ticks(|| *next.next().unwrap());
        check!(ticks.abs_diff(TRUE) <= TRUE / 1000, "{case:?}: {ticks} ticks, not {TRUE}");
    }
    // What a busy host did to a sound machine: three of five windows held up
    // at their end. Then every one of them, each longer: no more are asked
    // for in the end, and the first, which was held up least, decides.
    let held = |most: u64| time::Window { least: TRUE - READ, most };
    let mut busy = [40_314_000, 34_252_000, 41_174_400, 35_596_400, 34_251_000].map(held).into_iter();
    let ticks = time::window_ticks(|| busy.next().unwrap_or(held(TRUE * 2)));
    check!(ticks.abs_diff(TRUE) <= TRUE / 1000, "three of five held up: {ticks} ticks, not {TRUE}");
    let mut windows = 0;
    let ticks = time::window_ticks(|| {
        windows += 1;
        held(TRUE + windows * 100_000)
    });
    check!(windows == 12 && (TRUE - READ..=TRUE + 100_000).contains(&ticks), "all held up: {ticks} ticks after {windows} windows");
    // And what was found when the machine started, once more.
    let (then, now) = (time::tsc_hz(), time::calibrate_with_pit());
    check!(then.abs_diff(now) <= then / 200, "the TSC at {then} Hz, now at {now} Hz");
    Ok(())
}

fn idle_cpus_stay_asleep() -> TestResult {
    // When few tests came before, USB is still busy with its devices.
    check!(crate::drivers::usb::wait_idle(20_000), "USB is still busy after 20 s");
    let results = shell::measure_idle(200);
    check!(results.len() == percpu::online_count());
    let mut min = 100.0f64;
    for &(cpu, idle, irqs) in &results {
        check!(idle >= 90.0, "cpu{cpu} only {idle:.1}% idle while nothing runs");
        check!(irqs <= 2, "cpu{cpu} took {irqs} timer interrupts in 200 ms (not tickless)");
        min = min.min(idle);
    }
    kprintln!("OPOS-METRIC idle_pct_min={min:.1}");
    Ok(())
}

// ----------------------------------------------------------- user mode ----

use crate::ntstatus as nt;
use crate::proc;

fn run_user(name: &str, arg: u64, timeout_ms: u64) -> Result<nt::NtStatus, String> {
    let p = proc::spawn(name, arg).map_err(|e| format!("spawn {name}: {}", nt::name(e)))?;
    proc::wait_exit(&p, timeout_ms).ok_or_else(|| {
        proc::terminate(&p, 1);
        format!("{name} did not exit within {timeout_ms} ms")
    })
}

fn windows_program_with_imports_runs() -> TestResult {
    // w32hello.exe imports kernel32 (which imports ntdll): the kernel maps
    // ntdll, ntdll's loader maps kernel32 from its known-DLL section, links
    // both import tables and runs the program, which checks module lookup,
    // GetProcAddress and the heap and exits with 42.
    let status = run_user("w32hello.exe", 0, 20_000)?;
    check!(status == 42, "w32hello.exe exited with {:#x} ({})", status as u32, nt::name(status));
    Ok(())
}

fn cpu_hardening_enabled() -> TestResult {
    let f = cpu::features();
    let cr4 = cpu::read_cr4();
    check!(!f.smep || cr4 & cpu::CR4_SMEP != 0, "SMEP supported but off");
    check!(!f.smap || cr4 & cpu::CR4_SMAP != 0, "SMAP supported but off");
    check!(!f.umip || cr4 & cpu::CR4_UMIP != 0, "UMIP supported but off");
    kprintln!("OPOS-METRIC smep={} smap={} umip={} xsave={} avx={}", f.smep, f.smap, f.umip, f.xsave, f.avx);
    Ok(())
}

fn user_hello_runs() -> TestResult {
    let status = run_user("hello.exe", 0, 10_000)?;
    check!(status == nt::SUCCESS, "hello.exe exited with {:#x}", status as u32);
    Ok(())
}

fn user_memory_released_on_exit() -> TestResult {
    // hello.exe's template is cached by the previous test.
    let (frames, stacks) = (pmm::user_frames(), kstack::stats().live);
    for _ in 0..3 {
        run_user("hello.exe", 0, 10_000)?;
    }
    sched::sleep_ms(20); // last references are dropped right after exit
    check!(pmm::user_frames() == frames, "user frames {} -> {} after 3 runs", frames, pmm::user_frames());
    check!(kstack::stats().live <= stacks, "kernel stacks leaked");
    Ok(())
}

fn user_test_suite_passes() -> TestResult {
    let frames_before = pmm::user_frames();
    let failures = run_user("utest.exe", 0, 120_000)?;
    check!(failures == 0, "utest.exe reported {} failed check(s) (status {:#x})", failures, failures as u32);
    // Second run: everything the suite allocated (64 MiB of demand-paged
    // memory, threads, a child process) must come back.
    sched::sleep_ms(20);
    let warm = pmm::user_frames();
    check!(run_user("utest.exe", 0, 120_000)? == 0, "second utest.exe run failed");
    sched::sleep_ms(20);
    check!(pmm::user_frames() == warm, "user frames {} -> {} across a utest run (started at {})", warm, pmm::user_frames(), frames_before);
    Ok(())
}

fn user_faults_kill_only_their_process() -> TestResult {
    let cases: [(u64, nt::NtStatus, &str); 15] = [
        (1, nt::ACCESS_VIOLATION, "null pointer read"),
        (2, nt::ACCESS_VIOLATION, "write to read-only data"),
        (3, nt::ACCESS_VIOLATION, "execute the stack (NX)"),
        (4, nt::ACCESS_VIOLATION, "read kernel memory"),
        (5, nt::PRIVILEGED_INSTRUCTION, "cli"),
        (6, nt::ILLEGAL_INSTRUCTION, "ud2"),
        (7, nt::INTEGER_DIVIDE_BY_ZERO, "divide by zero"),
        (8, nt::BREAKPOINT, "int3"),
        (9, nt::STACK_OVERFLOW, "unbounded recursion"),
        (10, nt::ACCESS_VIOLATION, "jump into the kernel"),
        (11, nt::ACCESS_VIOLATION, "non-canonical address"),
        (12, nt::PRIVILEGED_INSTRUCTION, "port I/O"),
        (13, nt::ACCESS_VIOLATION, "write to own code"),
        (14, nt::ACCESS_VIOLATION, "far return to a 32-bit code selector"),
        (15, nt::ACCESS_VIOLATION, "far return through the LDT"),
    ];
    for (kind, expected, what) in cases {
        let got = run_user("crash.exe", kind, 10_000)?;
        check!(got == expected, "{what}: exit {:#x} ({}), expected {}", got as u32, nt::name(got), nt::name(expected));
    }
    Ok(())
}

fn user_cpu_hog_is_preempted_and_killed() -> TestResult {
    // One more hog than CPUs: every CPU, including this thread's, has to
    // time-share between user code and other threads.
    let n = percpu::online_count() + 1;
    let start = cpu::rdtsc();
    let mut hogs = Vec::new();
    for _ in 0..n {
        hogs.push(proc::spawn("spin.exe", 0).map_err(|e| format!("spawn: {}", nt::name(e)))?);
    }
    let result = (|| {
        let t0 = cpu::rdtsc();
        sched::sleep_ms(50);
        let slept = time::ticks_to_ms(cpu::rdtsc() - t0);
        check!(slept < 500, "kernel thread starved by user CPU hogs ({slept} ms for a 50 ms sleep)");
        sched::sleep_ms(100);
        let mut total = 0;
        let mut preempted = 0;
        for p in &hogs {
            let threads = proc::threads_of(p);
            check!(!p.has_exited() && threads.len() == 1, "a spin.exe is not running");
            let ran = time::ticks_to_ms(threads[0].run_time());
            check!(ran > 0, "a hog never ran");
            total += ran;
            preempted += usize::from(threads[0].switches.load(Ordering::Relaxed) >= 2);
        }
        // Read after the run times: no hog can have run longer than this.
        let wall = time::ticks_to_ms(cpu::rdtsc() - start);
        let cpus = percpu::online_count() as u64;
        check!(preempted > 0, "no hog was preempted and resumed");
        check!(total <= wall * cpus + n as u64, "hogs ran {total} ms in {wall} ms on {cpus} CPUs");
        check!(total >= wall / 2, "hogs only ran {total} ms in {wall} ms");
        Ok(())
    })();
    for p in &hogs {
        proc::terminate(p, 0x1234);
    }
    for p in &hogs {
        let status = proc::wait_exit(p, 2_000).ok_or("a spin.exe did not die")?;
        check!(status == 0x1234, "exit status {:#x}", status as u32);
    }
    result
}

fn image_pages_shared_between_processes() -> TestResult {
    let a = proc::spawn("spin.exe", 0).map_err(|e| format!("spawn: {}", nt::name(e)))?;
    let b = proc::spawn("spin.exe", 0).map_err(|e| format!("spawn: {}", nt::name(e)))?;
    sched::sleep_ms(30); // both have executed their entry page by now
    let entry = a.image.entry & !0xFFF;
    let (pa, pb) = (a.aspace.translate(entry), b.aspace.translate(entry));
    proc::terminate(&a, 0);
    proc::terminate(&b, 0);
    proc::wait_exit(&a, 2_000);
    proc::wait_exit(&b, 2_000);
    let (pa, pb) = (pa.ok_or("entry page of A not mapped")?, pb.ok_or("entry page of B not mapped")?);
    check!(pa == pb, "the two processes have private copies of read-only code");
    Ok(())
}

fn address_spaces_are_isolated() -> TestResult {
    let a = proc::spawn("spin.exe", 0).map_err(|e| format!("spawn: {}", nt::name(e)))?;
    let b = proc::spawn("spin.exe", 0).map_err(|e| format!("spawn: {}", nt::name(e)))?;
    sched::sleep_ms(30);
    let result = (|| {
        check!(a.aspace.pml4() != b.aspace.pml4(), "shared page tables");
        // The kernel half is the same everywhere.
        let (ka, kb, kk) = (HHDM + a.aspace.pml4(), HHDM + b.aspace.pml4(), HHDM + vmm::kernel_pml4());
        for i in 256..512 {
            // SAFETY: page-table pages in the direct map.
            let (x, y, z) = unsafe { (((ka as *const u64).add(i)).read(), ((kb as *const u64).add(i)).read(), ((kk as *const u64).add(i)).read()) };
            check!(x == z && y == z, "kernel half differs at PML4 entry {i}");
        }
        // Each process has its own stack page.
        let ta = proc::threads_of(&a);
        let tb = proc::threads_of(&b);
        let sa = ta.first().and_then(|t| t.user.as_ref()).ok_or("no thread in A")?.stack.1 - 0x1000;
        let sb = tb.first().and_then(|t| t.user.as_ref()).ok_or("no thread in B")?.stack.1 - 0x1000;
        let (fa, fb) = (a.aspace.translate(sa).ok_or("A's stack unmapped")?, b.aspace.translate(sb).ok_or("B's stack unmapped")?);
        check!(fa != fb, "two processes share a stack page");
        // A's stack address means nothing (or something else) in B.
        check!(b.aspace.translate(sa) != Some(fa), "A's stack is visible in B");
        Ok(())
    })();
    proc::terminate(&a, 0);
    proc::terminate(&b, 0);
    proc::wait_exit(&a, 2_000);
    proc::wait_exit(&b, 2_000);
    result
}

fn syscall_entry_hardened() -> TestResult {
    let errors = Arc::new(SpinLock::new(Vec::<String>::new()));
    let threads: Vec<_> = percpu::online()
        .map(|p| {
            let errors = errors.clone();
            let index = p.index;
            sched::spawn_with("msr-check", 9, Some(index), move || {
                let (lstar, cstar, sysenter_cs) = crate::arch::syscall::entry_msrs();
                let mut e = errors.lock();
                if lstar == 0 {
                    e.push(format!("CPU {index}: LSTAR not set"));
                }
                if cstar != crate::arch::syscall::compat_entry() {
                    e.push(format!("CPU {index}: CSTAR is {cstar:#x}"));
                }
                if sysenter_cs != 0 {
                    e.push(format!("CPU {index}: SYSENTER_CS is {sysenter_cs:#x}"));
                }
                let ldtr = crate::arch::gdt::ldtr();
                if ldtr != 0 {
                    e.push(format!("CPU {index}: an LDT is loaded ({ldtr:#x})"));
                }
                // No present, DPL-3 code segment may lack the L (64-bit) bit:
                // that would let user code switch to compatibility mode.
                for (i, &d) in crate::arch::gdt::loaded_descriptors().iter().enumerate() {
                    let present = d & (1 << 47) != 0;
                    let user = (d >> 45) & 3 == 3;
                    let code = d & (1 << 44) != 0 && d & (1 << 43) != 0;
                    if present && user && code && d & (1 << 53) == 0 {
                        e.push(format!("CPU {index}: GDT entry {i} is a 32-bit user code segment"));
                    }
                }
            })
        })
        .collect();
    for t in &threads {
        t.join();
    }
    let errors = errors.lock();
    check!(errors.is_empty(), "{}", errors.join("; "));
    Ok(())
}

fn interrupt_entry_clears_ac() -> TestResult {
    const AC: u64 = 1 << 18;
    let before = idt::breakpoint_count();
    let after: u64;
    // SAFETY: sets AC around a breakpoint and clears it again; AC does
    // nothing else in ring 0.
    unsafe {
        core::arch::asm!(
            "pushfq",
            "or qword ptr [rsp], {ac}",
            "popfq",
            "int3",
            "pushfq",
            "pop {after}",
            "pushfq",
            "and qword ptr [rsp], {not_ac}",
            "popfq",
            ac = in(reg) AC,
            not_ac = in(reg) !AC,
            after = out(reg) after,
        );
    }
    check!(idt::breakpoint_count() == before + 1, "the breakpoint was not handled");
    check!(idt::last_breakpoint_handler_rflags() & AC == 0, "RFLAGS.AC was still set inside the handler");
    check!(after & AC != 0, "the interrupted code's AC flag was not restored");
    Ok(())
}

fn fpu_initial_state_is_clean() -> TestResult {
    crate::arch::fpu::check_initial_state().map_err(String::from)
}

fn wait_rechecks_kill_after_blocking() -> TestResult {
    // The "kill" lands right after the waiter's first check, before it is
    // marked blocked; nobody wakes it. It must notice anyway instead of
    // sleeping until the deadline.
    let q = sched::WaitQueue::new();
    let calls = AtomicU64::new(0);
    let start = cpu::rdtsc();
    let r = q.wait_timeout(|| false, Some(start + time::us_to_ticks(300_000)), || calls.fetch_add(1, Ordering::SeqCst) >= 1);
    let ms = time::ticks_to_ms(cpu::rdtsc() - start);
    check!(r == sched::WaitResult::Interrupted, "wait ended with {r:?}");
    check!(ms < 100, "the wait slept {ms} ms instead of seeing the kill");
    Ok(())
}

fn stray_nmi_is_ignored() -> TestResult {
    // User hogs on every CPU, so NMIs also land in user mode and around the
    // GS swaps of the system-call and interrupt paths.
    let mut hogs = Vec::new();
    for _ in 0..percpu::online_count() {
        hogs.push(proc::spawn("spin.exe", 0).map_err(|e| format!("spawn: {}", nt::name(e)))?);
    }
    sched::sleep_ms(20);
    let before = idt::nmi_count();
    let sent = percpu::online().count() as u64 * 3;
    for _ in 0..3 {
        for p in percpu::online() {
            apic::send_nmi(p.apic_id);
        }
        sched::sleep_ms(2);
    }
    let end = cpu::rdtsc() + time::us_to_ticks(500_000);
    while idt::nmi_count() < before + sent && cpu::rdtsc() < end {
        sched::sleep_ms(1);
    }
    let got = idt::nmi_count() - before;
    let alive = hogs.iter().all(|p| !p.has_exited());
    for p in &hogs {
        proc::terminate(p, 0x99);
    }
    for p in &hogs {
        let status = proc::wait_exit(p, 2_000).ok_or("a spin.exe did not die")?;
        check!(status == 0x99, "a hog exited with {:#x}", status as u32);
    }
    check!(got >= sent, "only {got} of {sent} NMIs were seen");
    check!(alive, "an NMI killed a user process");
    Ok(())
}

fn kill_before_first_run_is_not_lost() -> TestResult {
    // Deterministic: the thread is killed before it is ever scheduled.
    for i in 0..3 {
        let (p, t) = proc::spawn_suspended("spin.exe", 0).map_err(|e| format!("spawn: {}", nt::name(e)))?;
        proc::terminate(&p, 0x4321);
        proc::resume_new_thread(t.clone());
        let status = proc::wait_exit(&p, 2_000);
        if status.is_none() {
            proc::terminate(&p, 1);
            proc::wait_exit(&p, 2_000);
        }
        let entered = t.user.as_ref().is_some_and(|u| u.has_entered_user());
        check!(!entered, "run {i}: a thread killed before its first run entered user mode anyway");
        check!(status == Some(0x4321), "run {i}: exit status {:#x}", status.unwrap_or(0) as u32);
    }
    // And at slightly different moments around the first entry.
    for i in 0..20u64 {
        let p = proc::spawn("spin.exe", 0).map_err(|e| format!("spawn: {}", nt::name(e)))?;
        // Kill at slightly different moments: before the thread first runs,
        // while it starts, and once it runs in user mode.
        let end = cpu::rdtsc() + time::us_to_ticks(i * 50);
        while cpu::rdtsc() < end {
            core::hint::spin_loop();
        }
        proc::terminate(&p, 0x4321);
        let status = proc::wait_exit(&p, 2_000).ok_or_else(|| format!("run {i}: the killed spin.exe kept running"))?;
        check!(status == 0x4321, "run {i}: exit status {:#x}", status as u32);
    }
    Ok(())
}

fn kill_reaches_waiting_threads() -> TestResult {
    for (arg, what) in [(u64::MAX, "waiting"), (u64::MAX - 1, "sleeping")] {
        for i in 0..10u64 {
            let p = proc::spawn("spin.exe", arg).map_err(|e| format!("spawn: {}", nt::name(e)))?;
            sched::sleep_us(i * 300);
            proc::terminate(&p, 0x55);
            let status = proc::wait_exit(&p, 2_000).ok_or_else(|| format!("a {what} process ignored the kill (run {i})"))?;
            check!(status == 0x55, "{what} run {i}: exit status {:#x}", status as u32);
        }
    }
    Ok(())
}

fn exit_status_never_still_active() -> TestResult {
    // Deterministic: terminate() pauses between deciding it is first and
    // storing its status, while hello.exe exits on its own. hello.exe only
    // starts once terminate() has decided (it ends through terminate() too,
    // so starting it earlier lets it win the race and exit with 0).
    // A separate thread waits for the exit and reports the status it sees
    // the moment the process is gone.
    proc::set_test_terminate_hold(30_000);
    let held = (|| {
        for i in 0..3 {
            let (p, first) = proc::spawn_suspended("hello.exe", 0).map_err(|e| format!("spawn: {}", nt::name(e)))?;
            let seen = Arc::new(AtomicU64::new(u64::MAX));
            let waiter = {
                let (p, seen) = (p.clone(), seen.clone());
                sched::spawn("exit-waiter", move || {
                    if let Some(s) = proc::wait_exit(&p, 5_000) {
                        seen.store(u64::from(s as u32), Ordering::SeqCst);
                    }
                })
            };
            let killer = {
                let p = p.clone();
                sched::spawn("terminator", move || proc::terminate(&p, 0x66))
            };
            let end = cpu::rdtsc() + time::us_to_ticks(5_000_000);
            while !p.is_terminating() && cpu::rdtsc() < end {
                core::hint::spin_loop();
            }
            let decided = p.is_terminating();
            proc::resume_new_thread(first);
            killer.join();
            waiter.join();
            check!(decided, "held run {i}: terminate() did not start");
            let seen = seen.load(Ordering::SeqCst);
            check!(seen == 0x66, "held run {i}: a waiter saw exit status {seen:#x}, not the first termination's 0x66");
            check!(p.exit_status() == 0x66, "held run {i}: the exit status changed after the exit");
        }
        Ok(())
    })();
    proc::set_test_terminate_hold(0);
    held?;
    // And without the pause, racing for real.
    let mut seen = [0u32; 2];
    for i in 0..30u64 {
        let p = proc::spawn("hello.exe", 0).map_err(|e| format!("spawn: {}", nt::name(e)))?;
        sched::sleep_us(i * 100); // race the kill against hello's own exit
        proc::terminate(&p, 0x66);
        let status = proc::wait_exit(&p, 5_000).ok_or("hello.exe did not exit")?;
        check!(status == nt::SUCCESS || status == 0x66, "run {i}: exit status {:#x} ({})", status as u32, nt::name(status));
        seen[usize::from(status == 0x66)] += 1;
        sched::sleep_ms(1);
        check!(p.exit_status() == status, "run {i}: the exit status changed after the exit");
    }
    kprintln!("OPOS-METRIC exit_race_self={} killed={}", seen[0], seen[1]);
    Ok(())
}

/// Waits until `p` has no references besides the caller's.
fn settle_refs(p: &Arc<proc::Process>) -> usize {
    let end = cpu::rdtsc() + time::us_to_ticks(500_000);
    while Arc::strong_count(p) > 1 && cpu::rdtsc() < end {
        sched::sleep_ms(1);
    }
    Arc::strong_count(p) - 1
}

fn exited_processes_are_freed() -> TestResult {
    let cases = [
        ("hello.exe", 0, nt::SUCCESS, "NtTerminateProcess(-1)"),
        ("utest.exe", 2, nt::SUCCESS, "threads exiting, killed and left blocked"),
        ("crash.exe", 1, nt::ACCESS_VIOLATION, "an access violation"),
    ];
    let stacks = kstack::stats().live;
    for (name, arg, expected, what) in cases {
        let p = proc::spawn(name, arg).map_err(|e| format!("spawn {name}: {}", nt::name(e)))?;
        let status = proc::wait_exit(&p, 20_000).ok_or_else(|| format!("{name} did not exit"))?;
        check!(status == expected, "{name} {arg}: exit {:#x} ({})", status as u32, nt::name(status));
        let left = settle_refs(&p);
        check!(left == 0, "after {what}, {left} reference(s) to the process remain");
    }
    let end = cpu::rdtsc() + time::us_to_ticks(200_000);
    while kstack::stats().live > stacks && cpu::rdtsc() < end {
        sched::sleep_ms(1);
    }
    check!(kstack::stats().live <= stacks, "kernel stacks of exited threads were not freed");
    Ok(())
}

fn timed_waits_leave_no_timer_entries() -> TestResult {
    let entries = || (0..percpu::all().count()).map(sched::timer_entries).sum::<usize>();
    let base = entries();
    let p = proc::spawn("utest.exe", 3).map_err(|e| format!("spawn: {}", nt::name(e)))?;
    let status = proc::wait_exit(&p, 30_000).ok_or("utest.exe 3 did not exit")?;
    check!(status == nt::SUCCESS, "utest.exe 3 failed with {:#x}", status as u32);
    let left = settle_refs(&p);
    let now = entries();
    check!(now <= base, "{} timer entries left behind by 400 satisfied waits", now - base);
    check!(left == 0, "{left} reference(s) to the process remain");
    Ok(())
}

fn kernel_writes_to_image_pages_copy_first() -> TestResult {
    use crate::mm::aspace::prot;
    let p = proc::spawn("spin.exe", u64::MAX).map_err(|e| format!("spawn: {}", nt::name(e)))?;
    let result = (|| {
        let img = p.image.clone();
        let i = img
            .prots()
            .iter()
            .position(|&x| matches!(x, prot::READWRITE | prot::WRITECOPY))
            .ok_or("spin.exe has no writable image page")?;
        let va = img.base + i as u64 * PAGE_SIZE;
        let template = img.frame(i);
        // SAFETY: the template frame is in the direct map.
        let before = unsafe { ((HHDM + template) as *const u64).read() };
        p.aspace.write_bytes(va, &0xEEEE_EEEE_EEEE_EEEEu64.to_le_bytes()).map_err(|e| format!("write_bytes: {}", nt::name(e)))?;
        // SAFETY: as above.
        let after = unsafe { ((HHDM + template) as *const u64).read() };
        check!(after == before, "a kernel write went into the image template shared by every process");
        let own = p.aspace.translate(va).ok_or("the page is not mapped after the write")?;
        check!(own & !0xFFF != template, "the process still maps the template frame");
        // SAFETY: the process's own frame, in the direct map.
        check!(unsafe { ((HHDM + own) as *const u64).read() } == 0xEEEE_EEEE_EEEE_EEEE, "the write is not in the process's copy");
        Ok(())
    })();
    proc::terminate(&p, 0);
    proc::wait_exit(&p, 2_000).ok_or("spin.exe did not die")?;
    result
}

fn memory_exhaustion_kills_only_the_process() -> TestResult {
    let frames = pmm::user_frames();
    let (charged, limit) = crate::mm::aspace::commit_stats();
    let free = pmm::stats().free;
    let t0 = cpu::rdtsc();
    let status = run_user("crash.exe", 16, 120_000)?;
    let ms = time::ticks_to_ms(cpu::rdtsc() - t0);
    check!(
        status == nt::NO_MEMORY || status == nt::COMMITMENT_LIMIT,
        "memory hog ended with {:#x} ({})",
        status as u32,
        nt::name(status)
    );
    sched::sleep_ms(20);
    check!(pmm::user_frames() == frames, "user frames {} -> {}", frames, pmm::user_frames());
    check!(crate::mm::aspace::commit_stats().0 == charged, "commit charge {} -> {}", charged, crate::mm::aspace::commit_stats().0);
    // The kernel kept working throughout and still does.
    check!(run_user("hello.exe", 0, 10_000)? == nt::SUCCESS, "hello.exe failed after the memory hog");
    let now = pmm::stats().free;
    check!(now + (2 << 20) >= free, "{} KiB of RAM did not come back", (free - now) >> 10);
    kprintln!(
        "OPOS-METRIC memory_hog_status={} commit_limit_mib={} hog_ms={ms}",
        nt::name(status),
        limit * PAGE_SIZE >> 20
    );
    Ok(())
}

// ------------------------------------------------------------- storage ----

use crate::drivers::{block, pci};

fn pci_devices_enumerated() -> TestResult {
    let all = pci::functions();
    check!(!all.is_empty(), "no PCI functions found");
    // q35: the host bridge at 00:00.0 and the ICH9 AHCI controller.
    check!(all.iter().any(|f| f.class == 6 && f.subclass == 0), "no host bridge");
    check!(!pci::find_class(1, 6).is_empty(), "no SATA controller");
    let mut seen = Vec::new();
    for f in &all {
        check!(!seen.contains(&f.addr), "{} listed twice", f.addr);
        seen.push(f.addr);
        kprintln!("  {} {:04x}:{:04x} rev {:02x} {}", f.addr, f.vendor, f.device, f.revision, pci::class_name(f.class, f.subclass));
    }
    kprintln!("OPOS-METRIC pci_functions={} ecam={}", all.len(), pci::uses_ecam());
    Ok(())
}

fn device_interrupt_vectors_dispatch() -> TestResult {
    static HITS: AtomicU64 = AtomicU64::new(0);
    fn handler(context: usize) {
        HITS.fetch_add(context as u64, Ordering::Relaxed);
    }
    let msg = crate::irq::allocate(handler, 3).ok_or("no free device vector")?;
    check!((0x50..=0xEF).contains(&msg.vector), "vector {:#x} outside the device range", msg.vector);
    check!(msg.data == u32::from(msg.vector) && msg.address & 0xFFF0_0000 == 0xFEE0_0000, "bad MSI message {msg:?}");
    apic::send_ipi(apic::id(), msg.vector);
    let t0 = time::now_us();
    while HITS.load(Ordering::Relaxed) == 0 && time::now_us() - t0 < 1_000_000 {
        core::hint::spin_loop();
    }
    check!(HITS.load(Ordering::Relaxed) == 3, "handler ran with {} instead of context 3", HITS.load(Ordering::Relaxed));
    check!(crate::irq::count(msg.vector) == 1, "{} interrupts counted", crate::irq::count(msg.vector));
    Ok(())
}

#[repr(C, align(4096))]
struct PageBuf([u8; 4096]);

fn disks_read_write_flush() -> TestResult {
    // USB disks come with the USB thread's enumeration, after boot.
    check!(!fwcfg::has_flag("opos.usb") || crate::drivers::usb::wait_idle(20_000), "the USB thread was still busy after 20 s");
    let disks = block::disks();
    if let Some(n) = fwcfg::value("opos.expect_disks") {
        let n: usize = n.parse().map_err(|_| "bad opos.expect_disks")?;
        check!(disks.len() == n, "{} disk(s) found, expected {n}", disks.len());
    }
    for (i, d) in disks.iter().enumerate() {
        let ss = d.sector_size() as usize;
        let name = d.describe();
        // 192 KiB from a heap buffer: more than one command for every driver.
        let len = 192 * 1024;
        let lba = (1 << 20) / ss as u64;
        let data: Vec<u8> = (0..len).map(|k| (k as u32).wrapping_mul(2_654_435_761).wrapping_add(i as u32 * 77) as u8).collect();
        d.write(lba, &data).map_err(|e| format!("disk{i} ({name}): write: {e:?}"))?;
        d.flush().map_err(|e| format!("disk{i} ({name}): flush: {e:?}"))?;
        let mut back = vec![0u8; len];
        d.read(lba, &mut back).map_err(|e| format!("disk{i} ({name}): read: {e:?}"))?;
        check!(back == data, "disk{i} ({name}): data read back differs");
        // One sector into a buffer on the kernel stack (outside the direct map).
        let mut page = PageBuf([0; 4096]);
        d.read(lba + 1, &mut page.0[..ss]).map_err(|e| format!("disk{i} ({name}): stack read: {e:?}"))?;
        check!(page.0[..ss] == data[ss..2 * ss], "disk{i} ({name}): stack read differs");
        // Requests past the end and partial sectors are refused.
        check!(d.read(d.sectors(), &mut page.0[..ss]) == Err(block::IoError::OutOfRange), "disk{i}: read past the end accepted");
        check!(d.write(lba, &page.0[..ss - 1]) == Err(block::IoError::Unaligned), "disk{i}: partial sector accepted");
        // Throughput: 4 MiB in 128 KiB reads.
        let mut chunk = vec![0u8; 128 * 1024];
        let t0 = cpu::rdtsc();
        for k in 0..32u64 {
            d.read(k * chunk.len() as u64 / ss as u64, &mut chunk).map_err(|e| format!("disk{i}: read: {e:?}"))?;
        }
        let us = time::ticks_to_ns(cpu::rdtsc() - t0) / 1000;
        kprintln!("OPOS-METRIC disk{i}_read_mib_s={} kind={:?}", (4u64 * 1_000_000) / us.max(1), name.split_whitespace().next().unwrap_or("?"));
        // The file systems may pass buffers at any address (FAT writes
        // sectors straight from a caller's data): KernelDisk bounces those
        // the controllers cannot take, here 70 KiB from an odd address.
        use opos_storage::Disk;
        let mut kd = crate::fs::KernelDisk(d.clone());
        let n = 140 * 512 / ss * ss;
        kd.write(lba + 4, &data[1..1 + n]).map_err(|e| format!("disk{i} ({name}): unaligned write: {e:?}"))?;
        let mut odd = vec![0u8; n + 3];
        kd.read(lba + 4, &mut odd[3..]).map_err(|e| format!("disk{i} ({name}): unaligned read: {e:?}"))?;
        check!(odd[3..] == data[1..1 + n], "disk{i} ({name}): unaligned data differs");
    }
    Ok(())
}

// ------------------------------------------------------- file systems ----

use crate::fs::{self as vfs, Disposition, FsKind};
use opos_storage::{gpt, opfs};

fn fsck_volume(v: &vfs::Volume) -> TestResult {
    if let FsKind::Opfs(f) = &mut *v.fs.lock() {
        let errors = f.fsck().map_err(|e| format!("fsck {}: {e:?}", v.name()))?;
        check!(errors.is_empty(), "fsck {}: {}", v.name(), errors.join("; "));
    }
    Ok(())
}

fn volumes_partition_format_mount() -> TestResult {
    let disks = block::disks();
    for (i, d) in disks.iter().enumerate() {
        let ss = u64::from(d.sector_size());
        let mut seed = 0x5EED_0000 + i as u64;
        let parts = [
            gpt::NewPartition { type_guid: gpt::ESP, unique_guid: gpt::Guid::random(&mut seed), sectors: (40 << 20) / ss, name: "ESP" },
            gpt::NewPartition { type_guid: gpt::BASIC_DATA, unique_guid: gpt::Guid::random(&mut seed), sectors: (40 << 20) / ss, name: "fat" },
            gpt::NewPartition { type_guid: gpt::OPFS, unique_guid: gpt::Guid::random(&mut seed), sectors: 0, name: "data" },
        ];
        let laid = gpt::write(&mut vfs::KernelDisk(d.clone()), gpt::Guid::random(&mut seed), &parts).map_err(|e| format!("disk{i}: gpt: {e:?}"))?;
        let part = |k: usize| opos_storage::Part { disk: vfs::KernelDisk(d.clone()), start: laid[k].first_lba, len: laid[k].sectors() };
        for (k, label) in [(0, "TESTESP"), (1, "TESTFAT")] {
            let mut fat = opos_storage::fat::Fat::format(part(k), label, i as u32, vfs::clock).map_err(|e| format!("disk{i}: fat: {e:?}"))?;
            fat.put_file("/hello/WORLD.TXT", b"from the kernel").map_err(|e| format!("disk{i}: fat write: {e:?}"))?;
            fat.unmount().map_err(|e| format!("disk{i}: {e:?}"))?;
        }
        let opts = opfs::FormatOptions { label: "TEST", uuid: parts[2].unique_guid.0, journal_blocks: 0, inodes: 0 };
        opfs::Opfs::format(part(2), &opts, vfs::clock).and_then(|f| f.unmount()).map_err(|e| format!("disk{i}: opfs: {e:?}"))?;
        let n = vfs::mount_disk(i);
        check!(n == 3, "disk{i}: {n} volume(s) mounted, expected 3");
    }
    let vols = vfs::volumes();
    check!(vols.len() == 3 * disks.len(), "{} volumes", vols.len());
    // EFI system partitions get no drive letter; the others do.
    for v in &vols {
        let esp = v.label == "TESTESP";
        check!(v.letter.is_none() == esp, "{}: letter {:?} for label {}", v.name(), v.letter, v.label);
    }
    for v in &vols {
        kprintln!("  {}", vfs::describe(v));
        fsck_volume(v)?;
    }
    Ok(())
}

fn opfs_volumes() -> Vec<Arc<vfs::Volume>> {
    vfs::volumes().into_iter().filter(|v| matches!(&*v.fs.lock(), FsKind::Opfs(_))).collect()
}

fn files_on_every_volume() -> TestResult {
    for v in vfs::volumes() {
        let l = v.name();
        let e = |what: &str, err: opos_storage::Error| format!("{l}: {what}: {err:?}");
        let (_d, _) = vfs::open(&v, "\\t1", Disposition::Create, None, true).map_err(|x| e("mkdir", x))?;
        let (f, opened) = vfs::open(&v, "\\t1\\Data File.bin", Disposition::Create, Some(false), false).map_err(|x| e("create", x))?;
        check!(opened == vfs::Opened::Created);
        let data: Vec<u8> = (0..300_000u32).map(|i| (i ^ (i >> 9)) as u8).collect();
        f.write(0, &data).map_err(|x| e("write", x))?;
        let mut back = vec![0u8; data.len()];
        check!(f.read(0, &mut back).map_err(|x| e("read", x))? == data.len());
        check!(back == data, "{l}: data differs");
        check!(f.info().map_err(|x| e("info", x))?.size == data.len() as u64);
        // Open by another spelling (case-insensitive), rename, delete.
        let (g, _) = vfs::open(&v, "\\T1\\data file.BIN", Disposition::Open, Some(false), false).map_err(|x| e("reopen", x))?;
        drop(g);
        f.rename("\\t1\\renamed.bin", false).map_err(|x| e("rename", x))?;
        drop(f);
        check!(vfs::open(&v, "\\t1\\Data File.bin", Disposition::Open, None, false).is_err(), "{l}: old name still opens");
        let (h, _) = vfs::open(&v, "\\t1\\renamed.bin", Disposition::Overwrite, Some(false), false).map_err(|x| e("overwrite", x))?;
        check!(h.info().map_err(|x| e("info", x))?.size == 0, "{l}: overwrite did not truncate");
        drop(h);
        check!(vfs::delete(&v, "\\t1") == Err(opos_storage::Error::DirectoryNotEmpty), "{l}: deleted a full directory");
        vfs::delete(&v, "\\t1\\renamed.bin").map_err(|x| e("delete", x))?;
        vfs::delete(&v, "\\t1").map_err(|x| e("rmdir", x))?;
        // Delete-on-close.
        let (t, _) = vfs::open(&v, "\\temp.tmp", Disposition::Create, Some(false), false).map_err(|x| e("create", x))?;
        t.delete_on_close.store(true, Ordering::Release);
        drop(t);
        check!(vfs::open(&v, "\\temp.tmp", Disposition::Open, None, false).is_err(), "{l}: delete-on-close did not delete");
        v.flush().map_err(|x| e("flush", x))?;
        fsck_volume(&v)?;
    }
    // The file written on each ESP before mounting.
    for v in vfs::volumes().iter().filter(|v| v.kind_name().starts_with("FAT")) {
        let data = vfs::read_all(v, "\\HELLO\\world.txt").map_err(|e| format!("{}: {e:?}", v.name()))?;
        check!(data == b"from the kernel", "{}: FAT file differs", v.name());
    }
    Ok(())
}

/// A file has at most `MOST` locks, whoever takes them, and they go with
/// their process.
fn file_locks_are_bounded() -> TestResult {
    let v = vfs::volumes().into_iter().next().ok_or("no volume")?;
    let open = || vfs::open(&v, "\\locks.tmp", Disposition::OpenIf, Some(false), false).map(|(f, _)| f).map_err(|e| format!("open: {e:?}"));
    let (a, b) = (open()?, open()?);
    a.delete_on_close.store(true, Ordering::Release);
    let (one, two) = ((1, 0), (2, 0));
    let most = vfs::locks::MOST as u64;
    for i in 0..most {
        let (f, who) = if i % 2 == 0 { (&a, one) } else { (&b, two) };
        check!(f.lock_range(who, i * 10, 10, true, None) == Ok(true), "lock {i}");
    }
    check!(b.lock_range(two, most * 10, 10, true, None) == Err(nt::INSUFFICIENT_RESOURCES), "a lock too many");
    check!(a.has_locks_of(1) && !a.has_locks_of(2) && !b.has_locks_of(1));
    check!(b.check_locks(two, 20, 1, false) == Err(nt::FILE_LOCK_CONFLICT), "no lock at 20");
    a.drop_locks_of(1);
    check!(!a.has_locks_of(1) && b.has_locks_of(2));
    check!(b.check_locks(two, 20, 1, false) == Ok(()), "still a lock at 20");
    check!(b.lock_range(two, most * 10, 10, true, None) == Ok(true), "no room again");
    Ok(())
}

fn parallel_file_stress_and_remount() -> TestResult {
    let vols = opfs_volumes();
    check!(!vols.is_empty(), "no OpFS volume");
    let failures = Arc::new(SpinLock::new(Vec::<String>::new()));
    let mut workers = Vec::new();
    for w in 0..8usize {
        let v = vols[w % vols.len()].clone();
        let failures = failures.clone();
        workers.push(sched::spawn("fs-stress", move || {
            let r = (|| -> Result<(), String> {
                let dir = format!("\\stress{w}");
                vfs::open(&v, &dir, Disposition::Create, None, true).map_err(|e| format!("mkdir: {e:?}"))?;
                let mut x = 0x9E37_79B9u64 ^ w as u64;
                for i in 0..40u64 {
                    x ^= x << 13;
                    x ^= x >> 7;
                    x ^= x << 17;
                    let size = (x % 200_000) as usize;
                    let name = format!("{dir}\\f{i}");
                    let (f, _) = vfs::open(&v, &name, Disposition::Create, Some(false), false).map_err(|e| format!("{name}: {e:?}"))?;
                    let data: Vec<u8> = (0..size).map(|k| (k as u64 ^ i ^ w as u64) as u8).collect();
                    f.write(0, &data).map_err(|e| format!("{name}: write {e:?}"))?;
                    let mut back = vec![0u8; size];
                    f.read(0, &mut back).map_err(|e| format!("{name}: read {e:?}"))?;
                    if back != data {
                        return Err(format!("{name}: data differs"));
                    }
                    drop(f);
                    if i % 2 == 1 {
                        vfs::delete(&v, &format!("{dir}\\f{}", i - 1)).map_err(|e| format!("delete: {e:?}"))?;
                    }
                }
                Ok(())
            })();
            if let Err(e) = r {
                failures.lock().push(format!("worker {w}: {e}"));
            }
        }));
    }
    for t in &workers {
        t.join();
    }
    let f = failures.lock().clone();
    check!(f.is_empty(), "{}", f.join("; "));
    for v in &vols {
        v.flush().map_err(|e| format!("{e:?}"))?;
        fsck_volume(v)?;
    }
    // Remount every disk and check what survived.
    let disks: Vec<usize> = vols.iter().map(|v| v.disk).collect();
    drop(vols);
    for d in &disks {
        check!(vfs::unmount_disk(*d), "disk{d} still in use");
        check!(vfs::mount_disk(*d) == 3, "disk{d} did not remount");
    }
    let vols = opfs_volumes();
    for w in 0..8usize {
        let v = &vols[w % vols.len()];
        for i in (1..40u64).step_by(2) {
            let name = format!("\\stress{w}\\f{i}");
            let data = vfs::read_all(v, &name).map_err(|e| format!("{}{name} after remount: {e:?}", v.name()))?;
            check!(data.iter().enumerate().all(|(k, &b)| b == (k as u64 ^ i ^ w as u64) as u8), "{name} damaged after remount");
        }
    }
    for v in &vols {
        fsck_volume(v)?;
    }
    Ok(())
}

fn file_throughput() -> TestResult {
    for v in opfs_volumes() {
        let (f, _) = vfs::open(&v, "\\speed.bin", Disposition::OverwriteIf, Some(false), false).map_err(|e| format!("{e:?}"))?;
        let chunk = vec![0x5Au8; 1 << 20];
        let t0 = cpu::rdtsc();
        for i in 0..16u64 {
            f.write(i << 20, &chunk).map_err(|e| format!("{e:?}"))?;
        }
        v.flush().map_err(|e| format!("{e:?}"))?;
        let wus = time::ticks_to_ns(cpu::rdtsc() - t0) / 1000;
        let mut buf = vec![0u8; 1 << 20];
        let t1 = cpu::rdtsc();
        for i in 0..16u64 {
            f.read(i << 20, &mut buf).map_err(|e| format!("{e:?}"))?;
        }
        let rus = time::ticks_to_ns(cpu::rdtsc() - t1) / 1000;
        drop(f);
        vfs::delete(&v, "\\speed.bin").map_err(|e| format!("{e:?}"))?;
        kprintln!(
            "OPOS-METRIC opfs_{}_write_mib_s={} read_mib_s={} disk{}",
            v.letter.unwrap_or('_'),
            16_000_000 / wus.max(1),
            16_000_000 / rus.max(1),
            v.disk
        );
    }
    Ok(())
}

fn user_file_syscalls() -> TestResult {
    // One OpFS and one FAT volume, twice each (the program cleans up).
    let mut letters: Vec<char> = opfs_volumes().iter().filter_map(|v| v.letter).take(1).collect();
    letters.extend(vfs::volumes().iter().filter(|v| v.kind_name().starts_with("FAT")).filter_map(|v| v.letter).take(1));
    check!(letters.len() == 2, "need an OpFS and a FAT volume");
    for l in letters {
        for run in 0..2 {
            let failures = run_user("ftest.exe", u64::from(l as u8), 60_000)?;
            check!(failures == 0, "ftest.exe on {l}: (run {run}) {failures} check(s) failed");
        }
        fsck_volume(&vfs::volume(l).unwrap())?;
    }
    Ok(())
}

fn programs_run_from_disk() -> TestResult {
    let v = opfs_volumes().into_iter().next().ok_or("no OpFS volume")?;
    let hello = crate::initrd::find("hello.exe").ok_or("hello.exe missing")?.data;
    let (f, _) = vfs::open(&v, r"\Programs", Disposition::OpenIf, None, true).map_err(|e| format!("{e:?}"))?;
    drop(f);
    let (f, _) = vfs::open(&v, r"\Programs\Hello From Disk.exe", Disposition::OverwriteIf, Some(false), false).map_err(|e| format!("{e:?}"))?;
    f.write(0, hello).map_err(|e| format!("{e:?}"))?;
    drop(f);
    let l = v.letter.ok_or("the OpFS volume has no letter")?;
    let path = format!(r"{l}:\Programs\hello from disk.EXE");
    let status = run_user(&path, 0, 10_000)?;
    check!(status == nt::SUCCESS, "{path} exited with {:#x}", status as u32);
    check!(proc::spawn(&format!(r"{l}:\Programs\missing.exe"), 0).err() == Some(nt::OBJECT_NAME_NOT_FOUND), "missing program");
    Ok(())
}

fn disk_program_released_while_volume_busy() -> TestResult {
    // A program's image keeps its file open, so releasing the last thread
    // of a program started from a disk closes a file, which takes the
    // volume's lock. Here nothing else holds the process and the volume is
    // busy when the thread dies: the scheduler must not do that release
    // itself (it once tried to sleep there and the kernel panicked).
    let v = opfs_volumes().into_iter().next().ok_or("no OpFS volume")?;
    let l = v.letter.ok_or("the OpFS volume has no letter")?;
    let path = format!(r"{l}:\Programs\Hello From Disk.exe"); // from programs_run_from_disk
    let p = proc::spawn(&path, 0).map_err(|e| format!("spawn {path}: {}", nt::name(e)))?;
    let weak = Arc::downgrade(&p);
    let busy = v.fs.lock();
    drop(p);
    let end = cpu::rdtsc() + time::us_to_ticks(10_000_000);
    while weak.strong_count() > 0 && cpu::rdtsc() < end {
        sched::sleep_ms(1);
    }
    let exited = weak.strong_count() == 0;
    sched::sleep_ms(20);
    drop(busy);
    check!(exited, "the program did not exit");
    // Once its image is gone the file can be opened for writing again.
    let write = vfs::Access { rights: vfs::WRITE_DATA, share: vfs::SHARE_ALL, nt: true, max_allowed: false };
    let end = cpu::rdtsc() + time::us_to_ticks(2_000_000);
    loop {
        match vfs::open_as(&v, r"\Programs\Hello From Disk.exe", Disposition::Open, Some(false), false, write) {
            Ok(_) => break,
            Err(_) if cpu::rdtsc() < end => sched::sleep_ms(1),
            Err(e) => return Err(format!("the program's image was not released: {e:?}")),
        }
    }
    Ok(())
}

fn fat_alias_paths_are_bounded() -> TestResult {
    // Directories with 255-character names, each reached by its 8.3 alias:
    // the typed path stays short, the stored one grows 256 units a level
    // and must stop at 32,767 units.
    let v = vfs::volumes().into_iter().find(|v| v.letter.is_some() && v.kind_name().starts_with("FAT")).ok_or("no FAT volume")?;
    let long = "a".repeat(255);
    let alias = "AAAAAA~1";
    let mut made = 0;
    let stop = loop {
        let path = format!("{}\\{long}", format!("\\{alias}").repeat(made));
        match vfs::open(&v, &path, Disposition::Create, None, true) {
            Ok(_) => made += 1,
            Err(e) => break e,
        }
        check!(made <= 128, "a stored path of {} units was accepted", made * 256 - 1);
    };
    check!(stop == opos_storage::Error::InvalidName, "the deep create failed with {stop:?}");
    // 128 levels of 255 units and 127 separators: exactly 32,767 units.
    check!(made == 128, "{made} levels before the limit, expected 128");
    // Clean up from the deepest level.
    for k in (0..made).rev() {
        let path = format!("{}\\{long}", format!("\\{alias}").repeat(k));
        vfs::delete(&v, &path).map_err(|e| format!("deleting level {k}: {e:?}"))?;
    }
    Ok(())
}

fn overlapping_partitions_are_not_mounted() -> TestResult {
    // The last disk gets a GPT with two FAT partitions over the same
    // sectors: only the first is mounted, and its table memory is given
    // back when the disk is unmounted.
    let disks = block::disks();
    let i = disks.len().checked_sub(1).ok_or("no disk")?;
    let d = disks[i].clone();
    check!(vfs::unmount_disk(i), "disk{i} still in use");
    let before = vfs::fat_table_bytes();
    let ss = u64::from(d.sector_size());
    let mut seed = 0x0E1A_0000;
    let parts = [gpt::NewPartition { type_guid: gpt::BASIC_DATA, unique_guid: gpt::Guid::random(&mut seed), sectors: (40 << 20) / ss, name: "a" }];
    let laid = gpt::write(&mut vfs::KernelDisk(d.clone()), gpt::Guid::random(&mut seed), &parts).map_err(|e| format!("gpt: {e:?}"))?;
    let part = || opos_storage::Part { disk: vfs::KernelDisk(d.clone()), start: laid[0].first_lba, len: laid[0].sectors() };
    opos_storage::fat::Fat::format(part(), "OVERLAP", 7, vfs::clock).and_then(|f| f.unmount()).map_err(|e| format!("fat: {e:?}"))?;
    // A second entry over the same sectors.
    let mut second = laid[0].clone();
    second.unique_guid = gpt::Guid::random(&mut seed);
    second.name = String::from("b");
    let both = [laid[0].clone(), second];
    gpt::write_partitions(&mut vfs::KernelDisk(d.clone()), gpt::Guid::random(&mut seed), &both).map_err(|e| format!("gpt rewrite: {e:?}"))?;
    let t = gpt::read(&mut vfs::KernelDisk(d.clone())).map_err(|e| format!("{e:?}"))?.ok_or("no GPT")?;
    check!(t.partitions.len() == 2, "{} partitions", t.partitions.len());
    let n = vfs::mount_disk(i);
    check!(n == 1, "{n} volumes mounted from overlapping partitions");
    let after = vfs::fat_table_bytes();
    check!(after > before, "FAT table memory not counted");
    check!(vfs::unmount_disk(i), "disk{i} still in use");
    check!(vfs::fat_table_bytes() == before, "FAT table memory not given back: {} vs {before}", vfs::fat_table_bytes());
    Ok(())
}

fn malformed_images_rejected() -> TestResult {
    let good = crate::initrd::find("hello.exe").ok_or("hello.exe missing")?.data;
    check!(proc::image::check("hello.exe", good).is_ok(), "the real hello.exe was rejected");
    let pe = u32::from_le_bytes(good[0x3C..0x40].try_into().unwrap()) as usize;
    let opt = pe + 24;
    let mut cases: Vec<(&str, Vec<u8>)> = Vec::new();
    cases.push(("truncated", good[..200].to_vec()));
    cases.push(("empty", Vec::new()));
    let mut m = good.to_vec();
    m[0] = b'X';
    cases.push(("no MZ", m));
    let mut m = good.to_vec();
    m[pe + 4] = 0x4C; // i386
    m[pe + 5] = 0x01;
    cases.push(("wrong machine", m));
    let mut m = good.to_vec();
    m[pe + 4 + 19] |= 0x20; // DLL flag 0x2000: bit 5 of the high byte
    cases.push(("DLL", m));
    let mut m = good.to_vec();
    m[opt + 24..opt + 32].copy_from_slice(&0xFFFF_8000_0000_0000u64.to_le_bytes());
    cases.push(("kernel-half base", m));
    let mut m = good.to_vec();
    m[opt + 56..opt + 60].copy_from_slice(&0x7FFF_FFFFu32.to_le_bytes());
    cases.push(("2 GiB image", m));
    let mut m = good.to_vec();
    m[opt + 16..opt + 20].copy_from_slice(&0x7FFF_0000u32.to_le_bytes());
    cases.push(("entry outside", m));
    let mut m = good.to_vec();
    let sections = opt + 240; // the section table follows 16 data directories
    m[sections + 12..sections + 16].copy_from_slice(&0x7FFF_0000u32.to_le_bytes());
    cases.push(("section outside the image", m));
    for (what, data) in cases {
        check!(proc::image::check("bad.exe", &data).is_err(), "{what} image accepted");
    }
    Ok(())
}

fn keyboard_scancode_translation() -> TestResult {
    let mut st = ps2::KeyState::new();
    let mut typed = Vec::new();
    // "Hi!", Enter, Ctrl+C, an arrow key, Caps Lock + "q1".
    let codes = [
        0x2A, 0x23, 0xA3, 0xAA, 0x17, 0x97, 0x2A, 0x02, 0x82, 0xAA, 0x1C, 0x9C, 0x1D, 0x2E, 0xAE, 0x9D, 0xE0,
        0x48, 0xE0, 0xC8, 0x3A, 0xBA, 0x10, 0x90, 0x02, 0x82,
    ];
    for c in codes {
        if let Some(b) = ps2::translate(&mut st, c) {
            typed.push(b);
        }
    }
    check!(typed == b"Hi!\n\x03Q1", "typed {:?}", String::from_utf8_lossy(&typed));
    Ok(())
}

// ------------------------------------------------------------- registry ----

fn reg_path(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn reg_open(root: Option<&registry::KeyObject>, path: &str, create: bool) -> Result<registry::KeyObject, crate::ntstatus::NtStatus> {
    let c = create.then_some(registry::Create { class: &[], volatile: false });
    registry::open(root, &reg_path(path), c, registry::KEY_ALL_ACCESS).map(|(k, _)| k)
}

fn reg_names(k: &registry::KeyObject) -> Vec<String> {
    (0..).map_while(|i| registry::enumerate_key(k, i).ok()).map(|i| String::from_utf16_lossy(&i.name)).collect()
}

fn registry_keys_values_and_handles() -> TestResult {
    use crate::ntstatus::*;
    let st = |r: Result<(), NtStatus>| r.err().unwrap_or(SUCCESS);
    let ok = |r: Result<(), NtStatus>, what: &str| r.map_err(|s| format!("{what}: {s:#x}"));
    // The namespace: the master keys and the three hives.
    let machine = reg_open(None, "\\REGISTRY\\Machine", false).map_err(|s| format!("open machine: {s:#x}"))?;
    check!(reg_names(&machine) == ["SOFTWARE", "SYSTEM"], "machine has {:?}", reg_names(&machine));
    check!(reg_open(None, "\\Registry\\User\\.default", false).is_ok(), "no .DEFAULT");
    let sw = reg_open(None, "\\Registry\\\\Machine\\SOFTWARE\\", false).map_err(|s| format!("open software: {s:#x}"))?;
    check!(registry::query_key(&sw).map(|i| i.name).ok() == Some(reg_path("SOFTWARE")), "hive root not named SOFTWARE");
    check!(reg_open(Some(&machine), "\\SOFTWARE", false).err() == Some(OBJECT_PATH_SYNTAX_BAD), "relative path with a leading backslash");
    check!(reg_open(None, "Registry", false).err() == Some(OBJECT_PATH_SYNTAX_BAD), "absolute path without a backslash");
    check!(reg_open(None, "\\Elsewhere\\x", false).err() == Some(OBJECT_NAME_NOT_FOUND), "a path outside the registry");
    check!(reg_open(Some(&machine), "NoSuchKey\\Below", true).err() == Some(OBJECT_NAME_NOT_FOUND), "created below a missing key");
    // Programs cannot change the master hive.
    check!(reg_open(Some(&machine), "NewHive", true).err() == Some(ACCESS_DENIED), "created a key in the master hive");
    check!(st(registry::set_value(&machine, &[], 1, b"x")) == ACCESS_DENIED, "set a value in the master hive");
    check!(st(registry::delete(&sw)) == CANNOT_DELETE, "deleted a hive's root");

    // Keys and values.
    let t = reg_open(Some(&sw), "OpOS-SelfTest", true).map_err(|s| format!("create: {s:#x}"))?;
    let (again, how) = registry::open(Some(&sw), &reg_path("opos-selftest"), Some(registry::Create { class: &[], volatile: false }), registry::KEY_READ).map_err(|s| format!("reopen: {s:#x}"))?;
    check!(how == registry::Opened::Existing, "created twice");
    check!(st(registry::set_value(&again, &reg_path("v"), 4, &[1, 0, 0, 0])) == ACCESS_DENIED, "a KEY_READ handle could set a value");
    let p = registry::path(&again).map(|p| String::from_utf16_lossy(&p));
    check!(p.as_deref() == Ok("\\REGISTRY\\MACHINE\\SOFTWARE\\OpOS-SelfTest"), "path {p:?}");
    for n in ["zeta", "Alpha", "beta", "ALPHA2"] {
        reg_open(Some(&t), n, true).map_err(|s| format!("create {n}: {s:#x}"))?;
    }
    check!(reg_names(&t) == ["Alpha", "ALPHA2", "beta", "zeta"], "subkeys {:?}", reg_names(&t));
    let big: Vec<u8> = (0..100_000u32).map(|i| i as u8).collect();
    ok(registry::set_value(&t, &[], 1, b"d\0\0\0"), "set the default value")?;
    ok(registry::set_value(&t, &reg_path("Number"), 4, &[7, 0, 0, 0]), "set Number")?;
    ok(registry::set_value(&t, &reg_path("Big"), 3, &big), "set Big")?;
    ok(registry::set_value(&t, &reg_path("NUMBER"), 4, &[9, 0, 0, 0]), "replace Number")?;
    let order: Vec<String> = (0..).map_while(|i| registry::with_value(&t, registry::Pick::Index(i), |v| String::from_utf16_lossy(&v.name)).ok()).collect();
    check!(order == ["", "Number", "Big"], "values {order:?}");
    check!(registry::with_value(&t, registry::Pick::Name(&reg_path("number")), |v| v.data.clone()).ok() == Some(vec![9, 0, 0, 0]), "value not replaced");
    check!(registry::with_value(&t, registry::Pick::Name(&reg_path("Big")), |v| v.data == big).ok() == Some(true), "big value differs");
    check!(registry::with_value(&t, registry::Pick::Name(&reg_path("nope")), |_| ()).err() == Some(OBJECT_NAME_NOT_FOUND), "missing value found");
    check!(st(registry::delete_value(&t, &reg_path("nope"))) == OBJECT_NAME_NOT_FOUND, "deleted a missing value");
    let huge = vec![0u8; registry::HIVE_BUDGET + 1];
    check!(st(registry::set_value(&t, &reg_path("huge"), 3, &huge)) == INSUFFICIENT_RESOURCES, "a value over the hive budget");
    drop(huge);
    let info = registry::query_key(&t).map_err(|s| format!("query: {s:#x}"))?;
    check!(info.subkeys == 4 && info.values == 3, "counts {} {}", info.subkeys, info.values);
    check!(info.maxima.name == 12 && info.maxima.value_name == 12 && info.maxima.value_data == 100_000, "maxima {:?}", info.maxima);

    // Volatile keys: only volatile keys below them.
    let cls = reg_path("cls");
    let (v, _) = registry::open(Some(&t), &reg_path("Vol"), Some(registry::Create { class: &cls, volatile: true }), registry::KEY_ALL_ACCESS).map_err(|s| format!("volatile: {s:#x}"))?;
    check!(reg_open(Some(&v), "Saved", true).err() == Some(CHILD_MUST_BE_VOLATILE), "a saved key below a volatile one");
    check!(registry::query_key(&v).map(|i| i.class).ok() == Some(cls), "class lost");

    // Deleting: only keys without subkeys; old handles stay deleted.
    check!(st(registry::delete(&t)) == CANNOT_DELETE, "deleted a key with subkeys");
    let alpha = reg_open(Some(&t), "alpha", false).map_err(|s| format!("open alpha: {s:#x}"))?;
    ok(registry::delete(&alpha), "delete alpha")?;
    check!(st(registry::delete(&alpha)) == KEY_DELETED, "deleted twice");
    check!(st(registry::set_value(&alpha, &[], 1, b"")) == KEY_DELETED, "set a value on a deleted key");
    check!(registry::query_key(&alpha).err() == Some(KEY_DELETED), "queried a deleted key");
    check!(reg_open(Some(&alpha), "x", false).err() == Some(KEY_DELETED), "opened below a deleted key");
    let alpha2 = reg_open(Some(&t), "Alpha", true).map_err(|s| format!("recreate: {s:#x}"))?;
    check!(registry::query_key(&alpha).err() == Some(KEY_DELETED), "the old handle sees the new key");
    for n in ["Alpha", "ALPHA2", "beta", "zeta", "Vol"] {
        let k = reg_open(Some(&t), n, false).map_err(|s| format!("open {n}: {s:#x}"))?;
        ok(registry::delete(&k), n)?;
    }
    check!(registry::query_key(&alpha2).err() == Some(KEY_DELETED), "a deleted key is still there");
    let info = registry::query_key(&t).map_err(|s| format!("query: {s:#x}"))?;
    check!(info.subkeys == 0 && info.maxima.name == 0, "maxima after the last subkey went: {:?}", info.maxima);
    ok(registry::delete(&t), "delete the test key")?;
    ok(registry::flush(&sw), "flush")?;
    Ok(())
}

fn registry_hive_file_saved_and_loaded() -> TestResult {
    let vol = vfs::volumes().into_iter().find(|v| v.kind_name() == "OpFS").ok_or("no OpFS volume")?;
    let u = |s: &str| -> Vec<u16> { s.encode_utf16().collect() };
    let e = |e: opos_hive::Error| format!("{e:?}");
    let mut h = opos_hive::Hive::new(&u("SOFTWARE"), vfs::clock());
    let root = h.root();
    let k = h.create(root, &u("Vendor"), &u("class"), false, 1).map_err(e)?;
    for i in 0..600u32 {
        let s = h.create(k, &u(&format!("Sub{i}")), &[], false, 2).map_err(e)?;
        h.set_value(s, &u("n"), 4, &i.to_le_bytes(), 3).map_err(e)?;
    }
    h.set_value(k, &u("big"), 3, &vec![0x5A; 40_000], 4).map_err(e)?;
    let first = h.write(5).map_err(e)?;
    let dir = "\\regtest\\Config";
    registry::save_file(&vol, dir, "SOFTWARE", &first).map_err(|e| format!("save: {e:?}"))?;
    // Saving again replaces the file (the rename goes over the old one).
    h.set_value(k, &u("second"), 1, b"2\0", 6).map_err(e)?;
    let second = h.write(7).map_err(e)?;
    registry::save_file(&vol, dir, "SOFTWARE", &second).map_err(|e| format!("save again: {e:?}"))?;
    check!(vfs::read_all(&vol, "\\regtest\\Config\\SOFTWARE").ok() == Some(second.clone()), "the file is not the second save");
    check!(vfs::open(&vol, "\\regtest\\Config\\SOFTWARE.new", Disposition::Open, None, false).is_err(), "SOFTWARE.new left behind");
    let back = registry::load_file(&vol, dir, "SOFTWARE")?.ok_or("the file was not found")?;
    let bk = back.find(back.root(), &u("VENDOR")).ok_or("Vendor missing")?;
    let bkey = back.key(bk).ok_or("Vendor missing")?;
    check!(bkey.subkey_count() == 600 && bkey.values().len() == 2, "{} subkeys, {} values", bkey.subkey_count(), bkey.values().len());
    check!(bkey.class() == &u("class")[..], "class lost");
    check!(matches!(registry::load_file(&vol, dir, "MISSING"), Ok(None)), "a missing file");
    // A damaged file is refused (here: the first bin's signature).
    let mut bad = second.clone();
    bad[4096] ^= 0xFF;
    registry::save_file(&vol, dir, "BAD", &bad).map_err(|e| format!("save bad: {e:?}"))?;
    check!(registry::load_file(&vol, dir, "BAD").is_err(), "a damaged hive loaded");
    for f in ["\\regtest\\Config\\SOFTWARE", "\\regtest\\Config\\BAD", "\\regtest\\Config", "\\regtest"] {
        vfs::delete(&vol, f).map_err(|e| format!("delete {f}: {e:?}"))?;
    }
    Ok(())
}

/// The version's values: there after boot, put right in an older hive, and
/// left alone when they are.
fn registry_names_the_version() -> TestResult {
    use registry::version;
    let u = |s: &str| -> Vec<u16> { s.encode_utf16().collect() };
    let e = |e: opos_hive::Error| format!("{e:?}");
    let sz = |s: &str| -> Vec<u8> { s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect() };
    let path = format!("\\Registry\\Machine\\SOFTWARE\\{}", version::KEY);
    let k = reg_open(None, &path, false).map_err(|s| format!("open {path}: {s:#x}"))?;
    for (name, kind, data) in [("CurrentBuildNumber", 1, sz("19045")), ("CurrentMajorVersionNumber", 4, vec![10, 0, 0, 0])] {
        let v = registry::with_value(&k, registry::Pick::Name(&u(name)), |v| (v.kind, v.data.clone())).map_err(|s| format!("{name}: {s:#x}"))?;
        check!(v == (kind, data), "{name} is {v:?}");
    }

    let mut h = opos_hive::Hive::new(&u("SOFTWARE"), 1);
    check!(version::add(&mut h).map_err(e)?, "nothing added to an empty hive");
    check!(!version::add(&mut h).map_err(e)?, "added twice");
    let key = version::KEY.split('\\').try_fold(h.root(), |k, n| h.find(k, &u(n))).ok_or("no key")?;
    h.set_value(key, &u("CurrentBuild"), 1, &sz("10240"), 1).map_err(e)?;
    check!(version::add(&mut h).map_err(e)?, "an old build was left");
    let build = h.key(key).and_then(|k| k.value(&u("CurrentBuild"))).map(|v| v.data.clone());
    check!(build == Some(sz("19045")), "the build is {build:?}");
    Ok(())
}

/// The system sounds' keys: there after boot, added to an older hive, and
/// never changed once they are there.
fn registry_names_the_system_sounds() -> TestResult {
    use opos_winabi::sounds;
    let u = |s: &str| -> Vec<u16> { s.encode_utf16().collect() };
    let e = |e: opos_hive::Error| format!("{e:?}");
    let sz = |s: &str| -> Vec<u8> { s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect() };
    let root = "\\Registry\\User\\.Default";
    check!(reg_open(None, &format!("{root}\\{}", sounds::SCHEMES), false).is_ok(), "no {}", sounds::SCHEMES);
    for ev in &sounds::EVENTS {
        let path = format!("{root}\\{}\\{}\\{}", sounds::EVENTS_KEY, ev.alias, sounds::ORIGINAL);
        let k = reg_open(None, &path, false).map_err(|s| format!("open {path}: {s:#x}"))?;
        let v = registry::with_value(&k, registry::Pick::Name(&[]), |v| (v.kind, v.data.clone())).map_err(|s| format!("{path}: {s:#x}"))?;
        check!(v == (1, sz(&format!("{}\\{}", sounds::DIR, ev.file))), "{path} is {v:?}");
    }

    // An older hive with sounds off and one event of the user's own.
    let find = |h: &opos_hive::Hive, path: &str| path.split('\\').try_fold(h.root(), |k, n| h.find(k, &u(n)));
    let text = |h: &opos_hive::Hive, path: &str| find(h, path).and_then(|k| h.key(k)).and_then(|k| k.value(&[])).map(|v| v.data.clone());
    let mut h = opos_hive::Hive::new(&u(".DEFAULT"), 1);
    let mut k = h.root();
    let own = format!("{}\\SystemHand\\{}", sounds::EVENTS_KEY, sounds::CURRENT);
    for n in own.split('\\') {
        k = h.create(k, &u(n), &[], false, 1).map_err(e)?;
    }
    h.set_value(k, &[], 1, &sz("D:\\ouch.wav"), 1).map_err(e)?;
    let schemes = find(&h, sounds::SCHEMES).ok_or("no scheme key")?;
    h.set_value(schemes, &[], 1, &sz(sounds::SCHEME_OFF), 1).map_err(e)?;
    registry::add_sounds(&mut h).map_err(e)?;
    check!(text(&h, sounds::SCHEMES) == Some(sz(sounds::SCHEME_OFF)), "the scheme was changed");
    check!(text(&h, &own) == Some(sz("D:\\ouch.wav")), "the user's sound was changed");
    let ding = format!("{}\\SystemAsterisk", sounds::EVENTS_KEY);
    check!(text(&h, &format!("{ding}\\{}", sounds::CURRENT)) == Some(sz("")), "an added event is not silent while sounds are off");
    check!(text(&h, &format!("{ding}\\{}", sounds::ORIGINAL)) == Some(sz("C:\\Windows\\Media\\Windows Ding.wav")), "no original file");
    // Again: nothing to add.
    let (keys, bytes) = (h.key_count(), h.bytes());
    registry::add_sounds(&mut h).map_err(e)?;
    check!((h.key_count(), h.bytes()) == (keys, bytes), "added twice");
    Ok(())
}
