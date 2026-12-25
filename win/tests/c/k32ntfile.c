/* What ntdll says of extended attributes, quotas, a volume's information and
   transactions, where there are none or the handle is not good for it. */
#include <windows.h>
#include <winternl.h>
#include <stdio.h>

typedef LONG(NTAPI *query_ea)(HANDLE, IO_STATUS_BLOCK *, void *, ULONG, BOOLEAN, void *, ULONG, ULONG *, BOOLEAN);
typedef LONG(NTAPI *set_ea)(HANDLE, IO_STATUS_BLOCK *, void *, ULONG);
typedef LONG(NTAPI *set_volume)(HANDLE, IO_STATUS_BLOCK *, void *, ULONG, int);
typedef LONG(NTAPI *finish)(HANDLE, BOOLEAN);

#define FIND(type, name) type p##name = (type)(void *)GetProcAddress(GetModuleHandleA("ntdll.dll"), #name)

typedef HANDLE(NTAPI *get_current)(void);
typedef BOOLEAN(NTAPI *set_current)(HANDLE);

int main(void)
{
    FIND(query_ea, NtQueryEaFile);
    FIND(set_ea, NtSetEaFile);
    FIND(set_volume, NtSetVolumeInformationFile);
    FIND(finish, NtCommitTransaction);
    FIND(finish, NtRollbackTransaction);
    FIND(get_current, RtlGetCurrentTransaction);
    FIND(set_current, RtlSetCurrentTransaction);
    HANDLE file = CreateFileA("k32ntfile.tmp", GENERIC_READ | GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, FILE_FLAG_DELETE_ON_CLOSE, NULL);
    HANDLE plain = CreateFileA("k32ntfile.two", FILE_READ_DATA | DELETE | SYNCHRONIZE, 0, NULL, CREATE_ALWAYS, FILE_FLAG_DELETE_ON_CLOSE, NULL);
    HANDLE event = CreateEventA(NULL, TRUE, FALSE, NULL), bad = (HANDLE)0x7FF0;
    HANDLE files[4];
    IO_STATUS_BLOCK io;
    BYTE b[256] = {0};
    int i;
    files[0] = file;
    files[1] = plain;
    files[2] = event;
    files[3] = bad;
    for (i = 0; i < 4; i++) {
        LONG get = pNtQueryEaFile(files[i], &io, b, sizeof b, FALSE, NULL, 0, NULL, TRUE);
        LONG set = i == 0 ? 0 : pNtSetEaFile(files[i], &io, b, 16);
        printf("%d: attributes read %lx, set %lx\n", i, (unsigned long)get, (unsigned long)set);
    }
    printf("volume: short %lx", (unsigned long)pNtSetVolumeInformationFile(file, &io, b, 1, 2));
    printf(", no such class %lx", (unsigned long)pNtSetVolumeInformationFile(file, &io, b, 64, 99));
    printf(", bad handle %lx\n", (unsigned long)pNtSetVolumeInformationFile(bad, &io, b, 64, 2));
    printf("commit: bad handle %lx, an event %lx\n", (unsigned long)pNtCommitTransaction(bad, TRUE), (unsigned long)pNtCommitTransaction(event, TRUE));
    printf("roll back: bad handle %lx, an event %lx\n", (unsigned long)pNtRollbackTransaction(bad, TRUE), (unsigned long)pNtRollbackTransaction(event, TRUE));
    printf("current: %d", pRtlGetCurrentTransaction() == NULL);
    printf(", set to none %d\n", pRtlSetCurrentTransaction(NULL));
    CloseHandle(event);
    CloseHandle(plain);
    CloseHandle(file);
    return 0;
}
