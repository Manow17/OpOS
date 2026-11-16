/* A DLL without resources, for resources.c. */
// link: /NODEFAULTLIB /NOENTRY

__declspec(dllexport) int resnone_value(void)
{
    return 8;
}