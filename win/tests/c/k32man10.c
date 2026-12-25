/* The version told to a program whose manifest (k32man10.rc)
 * names Windows 8.1 and, in capitals, Windows 10. */
// libs: version
// MinGW's linker puts a manifest of its own beside ours.
// toolchains: mt md
#define _CRT_SECURE_NO_WARNINGS
#pragma warning(disable : 4996) /* GetVersion */
#include "k32man.h"

int main(void)
{
    tell();
    return 0;
}
