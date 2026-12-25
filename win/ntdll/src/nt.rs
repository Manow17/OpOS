//! The NT services ntdll exports (`NtClose`, `NtCreateFile`, ...). Each is
//! an ordinary function that passes its arguments to the kernel through
//! [`crate::sys::call`]. Arguments are `usize` here; callers in other DLLs
//! declare the real NT signatures.

use crate::sys::call;
use opos_winabi::sys::*;
use opos_winabi::user::ATOM;

macro_rules! services {
    ($($name:ident = $num:ident ($($a:ident),*);)*) => {$(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name($($a: usize),*) -> i32 {
            // SAFETY: the caller passes valid arguments for the service.
            unsafe { call($num, &[$($a),*]) }
        }
    )*};
}

services! {
    NtTerminateProcess = NT_TERMINATE_PROCESS(process, status);
    NtTerminateThread = NT_TERMINATE_THREAD(thread, status);
    NtClose = NT_CLOSE(handle);
    NtYieldExecution = NT_YIELD_EXECUTION();
    NtDelayExecution = NT_DELAY_EXECUTION(alertable, interval);
    NtAllocateVirtualMemory = NT_ALLOCATE_VIRTUAL_MEMORY(process, base, zero_bits, size, kind, protect);
    NtFreeVirtualMemory = NT_FREE_VIRTUAL_MEMORY(process, base, size, kind);
    NtProtectVirtualMemory = NT_PROTECT_VIRTUAL_MEMORY(process, base, size, protect, old);
    NtCreateEvent = NT_CREATE_EVENT(out, access, attributes, kind, initial);
    NtSetEvent = NT_SET_EVENT(event, previous);
    NtResetEvent = NT_RESET_EVENT(event, previous);
    NtWaitForSingleObject = NT_WAIT_FOR_SINGLE_OBJECT(handle, alertable, timeout);
    NtQueryPerformanceCounter = NT_QUERY_PERFORMANCE_COUNTER(counter, frequency);
    NtGetCurrentProcessorNumber = NT_GET_CURRENT_PROCESSOR_NUMBER();
    NtCreateFile = NT_CREATE_FILE(out, access, attributes, iosb, allocation, file_attributes, share, disposition, options, ea, ea_length);
    NtReadFile = NT_READ_FILE(file, event, apc, apc_context, iosb, buffer, length, offset, key);
    NtWriteFile = NT_WRITE_FILE(file, event, apc, apc_context, iosb, buffer, length, offset, key);
    NtQueryInformationFile = NT_QUERY_INFORMATION_FILE(file, iosb, buffer, length, class);
    NtSetInformationFile = NT_SET_INFORMATION_FILE(file, iosb, buffer, length, class);
    NtQueryDirectoryFile = NT_QUERY_DIRECTORY_FILE(file, event, apc, apc_context, iosb, buffer, length, class, single, pattern, restart);
    NtFlushBuffersFile = NT_FLUSH_BUFFERS_FILE(file, iosb);
    NtQueryVirtualMemory = NT_QUERY_VIRTUAL_MEMORY(process, base, class, buffer, length, out_length);
    NtReadVirtualMemory = NT_READ_VIRTUAL_MEMORY(process, base, buffer, size, copied);
    NtWriteVirtualMemory = NT_WRITE_VIRTUAL_MEMORY(process, base, buffer, size, copied);
    NtOpenThread = NT_OPEN_THREAD(out, access, attributes, client_id);
    NtCreateSection = NT_CREATE_SECTION(out, access, attributes, maximum_size, protect, allocation, file);
    NtOpenSection = NT_OPEN_SECTION(out, access, attributes);
    NtMapViewOfSection = NT_MAP_VIEW_OF_SECTION(section, process, base, zero_bits, commit, offset, view_size, inherit, allocation, protect);
    NtUnmapViewOfSection = NT_UNMAP_VIEW_OF_SECTION(process, base);
    NtFlushInstructionCache = NT_FLUSH_INSTRUCTION_CACHE(process, base, size);
    NtFlushVirtualMemory = NT_FLUSH_VIRTUAL_MEMORY(process, base, size, iosb);
    NtCreateThreadEx = NT_CREATE_THREAD_EX(out, access, attributes, process, start, argument, flags, zero_bits, stack_commit, stack_reserve, attribute_list);
    NtResumeThread = NT_RESUME_THREAD(thread, previous);
    NtSuspendThread = NT_SUSPEND_THREAD(thread, previous);
    NtGetContextThread = NT_GET_CONTEXT_THREAD(thread, context);
    NtSetContextThread = NT_SET_CONTEXT_THREAD(thread, context);
    NtQueueApcThread = NT_QUEUE_APC_THREAD(thread, routine, argument1, argument2, argument3);
    NtTestAlert = NT_TEST_ALERT();
    NtContinue = NT_CONTINUE(context, test_alert);
    NtRaiseException = NT_RAISE_EXCEPTION(record, context, first_chance);
    NtQueryInformationProcess = NT_QUERY_INFORMATION_PROCESS(process, class, buffer, length, out_length);
    NtSetInformationProcess = NT_SET_INFORMATION_PROCESS(process, class, buffer, length);
    NtQueryInformationThread = NT_QUERY_INFORMATION_THREAD(thread, class, buffer, length, out_length);
    NtSetInformationThread = NT_SET_INFORMATION_THREAD(thread, class, buffer, length);
    NtDuplicateObject = NT_DUPLICATE_OBJECT(source_process, source, target_process, target, access, attributes, options);
    NtQueryObject = NT_QUERY_OBJECT(handle, class, buffer, length, out_length);
    NtSetInformationObject = NT_SET_INFORMATION_OBJECT(handle, class, buffer, length);
    NtOpenEvent = NT_OPEN_EVENT(out, access, attributes);
    NtPulseEvent = NT_PULSE_EVENT(event, previous);
    NtCreateMutant = NT_CREATE_MUTANT(out, access, attributes, owner);
    NtOpenMutant = NT_OPEN_MUTANT(out, access, attributes);
    NtReleaseMutant = NT_RELEASE_MUTANT(mutant, previous);
    NtCreateSemaphore = NT_CREATE_SEMAPHORE(out, access, attributes, initial, maximum);
    NtOpenSemaphore = NT_OPEN_SEMAPHORE(out, access, attributes);
    NtReleaseSemaphore = NT_RELEASE_SEMAPHORE(semaphore, count, previous);
    NtWaitForMultipleObjects = NT_WAIT_FOR_MULTIPLE_OBJECTS(count, handles, kind, alertable, timeout);
    NtSignalAndWaitForSingleObject = NT_SIGNAL_AND_WAIT_FOR_SINGLE_OBJECT(signal, wait, alertable, timeout);
    NtWaitForAlertByThreadId = NT_WAIT_FOR_ALERT_BY_THREAD_ID(address, timeout);
    NtAlertThreadByThreadId = NT_ALERT_THREAD_BY_THREAD_ID(thread_id);
    NtCreateTimer = NT_CREATE_TIMER(out, access, attributes, kind);
    NtOpenTimer = NT_OPEN_TIMER(out, access, attributes);
    NtSetTimer = NT_SET_TIMER(timer, due, apc, apc_context, resume, period, previous);
    NtCancelTimer = NT_CANCEL_TIMER(timer, state);
    NtQuerySystemTime = NT_QUERY_SYSTEM_TIME(time);
    NtQuerySystemInformation = NT_QUERY_SYSTEM_INFORMATION(class, buffer, length, out_length);
    NtOpenProcess = NT_OPEN_PROCESS(out, access, attributes, client_id);
    NtFlushProcessWriteBuffers = NT_FLUSH_PROCESS_WRITE_BUFFERS();
    NtQueryVolumeInformationFile = NT_QUERY_VOLUME_INFORMATION_FILE(file, iosb, buffer, length, class);
    NtDeviceIoControlFile = NT_DEVICE_IO_CONTROL_FILE(file, event, apc, apc_context, iosb, code, input, input_length, output, output_length);
    NtFsControlFile = NT_FS_CONTROL_FILE(file, event, apc, apc_context, iosb, code, input, input_length, output, output_length);
    NtQueryAttributesFile = NT_QUERY_ATTRIBUTES_FILE(attributes, info);
    NtQueryFullAttributesFile = NT_QUERY_FULL_ATTRIBUTES_FILE(attributes, info);
    OpCreatePipe = OP_CREATE_PIPE(read, write, size, attributes);
    OpCreateUserProcess = OP_CREATE_USER_PROCESS(process, thread, image, parameters, flags, client_id, family);
    NtCreateKey = NT_CREATE_KEY(out, access, attributes, title_index, class, options, disposition);
    NtOpenKey = NT_OPEN_KEY(out, access, attributes);
    NtDeleteKey = NT_DELETE_KEY(key);
    NtSetValueKey = NT_SET_VALUE_KEY(key, name, title_index, kind, data, size);
    NtQueryValueKey = NT_QUERY_VALUE_KEY(key, name, class, buffer, length, out_length);
    NtDeleteValueKey = NT_DELETE_VALUE_KEY(key, name);
    NtEnumerateKey = NT_ENUMERATE_KEY(key, index, class, buffer, length, out_length);
    NtEnumerateValueKey = NT_ENUMERATE_VALUE_KEY(key, index, class, buffer, length, out_length);
    NtQueryKey = NT_QUERY_KEY(key, class, buffer, length, out_length);
    NtFlushKey = NT_FLUSH_KEY(key);
    NtCreateNamedPipeFile = NT_CREATE_NAMED_PIPE_FILE(out, access, attributes, iosb, share, disposition, options, kind, read_mode, completion, max_instances, inbound_quota, outbound_quota, default_timeout);
    NtCreateIoCompletion = NT_CREATE_IO_COMPLETION(out, access, attributes, concurrency);
    NtSetIoCompletion = NT_SET_IO_COMPLETION(port, key, context, status, information);
    NtRemoveIoCompletion = NT_REMOVE_IO_COMPLETION(port, key, context, iosb, timeout);
    NtRemoveIoCompletionEx = NT_REMOVE_IO_COMPLETION_EX(port, entries, count, removed, timeout, alertable);
    NtCancelIoFile = NT_CANCEL_IO_FILE(file, iosb);
    NtCancelIoFileEx = NT_CANCEL_IO_FILE_EX(file, request, iosb);
    NtCancelSynchronousIoFile = NT_CANCEL_SYNCHRONOUS_IO_FILE(thread, request, iosb);
    NtLockFile = NT_LOCK_FILE(file, event, apc, apc_context, iosb, offset, length, key, fail_immediately, exclusive);
    NtUnlockFile = NT_UNLOCK_FILE(file, iosb, offset, length, key);
    NtNotifyChangeDirectoryFile = NT_NOTIFY_CHANGE_DIRECTORY_FILE(file, event, apc, apc_context, iosb, buffer, length, filter, tree);
    NtNotifyChangeKey = NT_NOTIFY_CHANGE_KEY(key, event, apc, apc_context, iosb, filter, tree, buffer, length, asynchronous);
    NtLockVirtualMemory = NT_LOCK_VIRTUAL_MEMORY(process, base, size, kind);
    NtUnlockVirtualMemory = NT_UNLOCK_VIRTUAL_MEMORY(process, base, size, kind);
    NtCreateJobObject = NT_CREATE_JOB_OBJECT(out, access, attributes);
    NtOpenJobObject = NT_OPEN_JOB_OBJECT(out, access, attributes);
    NtAssignProcessToJobObject = NT_ASSIGN_PROCESS_TO_JOB_OBJECT(job, process);
    NtTerminateJobObject = NT_TERMINATE_JOB_OBJECT(job, status);
    NtIsProcessInJob = NT_IS_PROCESS_IN_JOB(process, job);
    NtQueryInformationJobObject = NT_QUERY_INFORMATION_JOB_OBJECT(job, class, buffer, length, out_length);
    NtSetInformationJobObject = NT_SET_INFORMATION_JOB_OBJECT(job, class, buffer, length);
    NtQueryEvent = NT_QUERY_EVENT(event, class, buffer, length, out_length);
    NtQueryMutant = NT_QUERY_MUTANT(mutant, class, buffer, length, out_length);
    NtQuerySemaphore = NT_QUERY_SEMAPHORE(semaphore, class, buffer, length, out_length);
    NtQueryTimer = NT_QUERY_TIMER(timer, class, buffer, length, out_length);
    NtAllocateLocallyUniqueId = NT_ALLOCATE_LOCALLY_UNIQUE_ID(luid);
    NtOpenDirectoryObject = NT_OPEN_DIRECTORY_OBJECT(out, access, attributes);
    NtQueryDirectoryObject = NT_QUERY_DIRECTORY_OBJECT(directory, buffer, length, single, restart, position, out_length);
    NtOpenSymbolicLinkObject = NT_OPEN_SYMBOLIC_LINK_OBJECT(out, access, attributes);
    NtQuerySymbolicLinkObject = NT_QUERY_SYMBOLIC_LINK_OBJECT(link, target, out_length);
    OpAtom = ATOM(table, op, name, length, buffer, out);
}

/// NtOpenFile: NtCreateFile with FILE_OPEN and no allocation size,
/// attributes or extended attributes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtOpenFile(out: usize, access: usize, attributes: usize, iosb: usize, share: usize, options: usize) -> i32 {
    // SAFETY: forwarded caller contract; FILE_OPEN = 1.
    unsafe { NtCreateFile(out, access, attributes, iosb, 0, 0, share, 1, options, 0, 0) }
}
