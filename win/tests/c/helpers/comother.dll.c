/* comserver.dll again, under another name and without DllCanUnloadNow. */
// link: /NODEFAULTLIB /ENTRY:DllEntry kernel32.lib user32.lib
// link: /EXPORT:DllGetClassObject,PRIVATE /EXPORT:ServerObjects /EXPORT:ServerLocks /EXPORT:ServerTrace
#define SERVER "other"
#include "comserver.dll.c"
