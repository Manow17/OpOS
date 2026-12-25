/* Open files opened again (ReOpenFile), asked for what they do not have
 * (DeviceIoControl), and reads that are given up (CancelSynchronousIo). */
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <winioctl.h>
#include <stdio.h>

static const char name[] = "k32again.tmp";

static HANDLE again(const char *what, HANDLE file, DWORD access, DWORD share, DWORD flags)
{
    HANDLE h = ReOpenFile(file, access, share, flags);
    DWORD e = h == INVALID_HANDLE_VALUE ? GetLastError() : 0;
    printf("%s: %d error %lu\n", what, h != INVALID_HANDLE_VALUE, e);
    return h;
}

static void ask(const char *what, HANDLE h, DWORD code, DWORD size)
{
    char reply[100];
    DWORD n = 77, e;
    BOOL ok = DeviceIoControl(h, code, NULL, 0, reply, size, &n, NULL);
    e = ok ? 0 : GetLastError();
    printf("%s: %d error %lu, %lu bytes\n", what, ok, e, n);
}

static DWORD WINAPI reads(void *pipe)
{
    char c;
    DWORD n;
    return ReadFile(pipe, &c, 1, &n, NULL) ? 0 : GetLastError();
}

int main(void)
{
    HANDLE file, other, folder, thread, read_end, write_end, event;
    OVERLAPPED o = {0};
    char data[10] = "123456789";
    DWORD n, e;
    BOOL ok;

    file = CreateFileA(name, GENERIC_READ | GENERIC_WRITE, 7, NULL, CREATE_ALWAYS, 0, NULL);
    WriteFile(file, data, 9, &n, NULL);
    CloseHandle(file);

    file = CreateFileA(name, GENERIC_READ, 7, NULL, OPEN_EXISTING, 0, NULL);
    SetFilePointer(file, 4, NULL, FILE_BEGIN);
    other = again("to write", file, GENERIC_WRITE, 7, 0);
    ok = WriteFile(other, "x", 1, &n, NULL);
    printf("written %d, at %lu and %lu\n", ok, SetFilePointer(other, 0, NULL, FILE_CURRENT), SetFilePointer(file, 0, NULL, FILE_CURRENT));
    CloseHandle(other);
    again("sharing nothing", file, GENERIC_READ, 0, 0);
    CloseHandle(again("sharing reads", file, GENERIC_WRITE, FILE_SHARE_READ, 0));
    other = again("overlapped", file, GENERIC_READ, 7, FILE_FLAG_OVERLAPPED);
    ok = ReadFile(other, data, 1, &n, NULL);
    e = GetLastError();
    printf("read without an OVERLAPPED: %d error %lu\n", ok, e);
    CloseHandle(other);
    again("with an attribute", file, GENERIC_READ, 7, FILE_ATTRIBUTE_NORMAL);
    folder = CreateFileA(".", GENERIC_READ, 7, NULL, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, NULL);
    again("a folder", folder, GENERIC_READ, 7, 0);
    again("a folder for a backup", folder, GENERIC_READ, 7, FILE_FLAG_BACKUP_SEMANTICS);
    again("nothing", (HANDLE)0x12344, GENERIC_READ, 7, 0);

    ask("compression", file, FSCTL_GET_COMPRESSION, 100);
    ask("is the volume mounted", file, FSCTL_IS_VOLUME_MOUNTED, 100);
    ask("a link", file, FSCTL_GET_REPARSE_POINT, 100);
    ask("a folder's link", folder, FSCTL_GET_REPARSE_POINT, 100);
    ask("a disk's geometry", file, IOCTL_DISK_GET_DRIVE_GEOMETRY, 100);
    ask("a disk's number", file, IOCTL_STORAGE_GET_DEVICE_NUMBER, 100);
    ask("a disk's length", file, IOCTL_DISK_GET_LENGTH_INFO, 100);
    ask("nothing", (HANDLE)0x12344, FSCTL_GET_COMPRESSION, 100);
    other = CreateFileA("NUL", 0, 7, NULL, OPEN_EXISTING, 0, NULL);
    ask("NUL", other, IOCTL_STORAGE_GET_DEVICE_NUMBER, 100);
    CloseHandle(other);
    o.hEvent = event = CreateEventA(NULL, TRUE, FALSE, NULL);
    ok = DeviceIoControl(file, FSCTL_GET_COMPRESSION, NULL, 0, data, 10, &n, &o);
    printf("with an OVERLAPPED: %d, %lu bytes, event %d\n", ok, n, WaitForSingleObject(event, 0) == WAIT_OBJECT_0);
    CloseHandle(folder);

    other = again("deleted when closed", file, GENERIC_READ, 7, FILE_FLAG_DELETE_ON_CLOSE);
    CloseHandle(other);
    CloseHandle(file);
    printf("gone: %d\n", GetFileAttributesA(name) == INVALID_FILE_ATTRIBUTES);

    CreatePipe(&read_end, &write_end, NULL, 0);
    ask("a pipe", read_end, IOCTL_STORAGE_GET_DEVICE_NUMBER, 100);
    thread = CreateThread(NULL, 0, reads, read_end, 0, NULL);
    Sleep(150);
    ok = CancelSynchronousIo(thread);
    WaitForSingleObject(thread, INFINITE);
    GetExitCodeThread(thread, &e);
    printf("a read of a pipe given up: %d, it got error %lu\n", ok, e);
    ok = WriteFile(write_end, "y", 1, &n, NULL) && ReadFile(read_end, data, 1, &n, NULL);
    printf("the pipe still works: %d %c\n", ok, data[0]);
    CloseHandle(thread);
    CloseHandle(event);
    return 0;
}
