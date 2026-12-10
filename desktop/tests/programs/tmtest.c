/* The Task Manager scene's program (desktop/compositor/src/appscene.rs;
   the harness puts it on the test disk as tmtest.exe, the name the scene
   types to find it in Task Manager's list, whatever toolchain built it).
   It only waits: Task Manager ends it, and the scene checks that it
   exited with Task Manager's exit code, 1. */
#include <windows.h>

int main(void)
{
    Sleep(INFINITE);
    return 0;
}
