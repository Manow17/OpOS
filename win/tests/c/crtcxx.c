/* What the runtime DLLs export for C++ programs and for Windows' own:
   operator new and delete of msvcrt.dll with a new handler, _purecall and
   its handler, __unDName on types, __lconv_init, and the ucrtbase.dll
   functions under their _o_ names. Everything is taken with GetProcAddress,
   so each toolchain's program sees the same DLLs. */
#include <windows.h>
#include <locale.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/* GetProcAddress gives a function pointer of no particular type. */
static void *find(const char *dll, const char *name)
{
    HMODULE module = LoadLibraryA(dll);
    void *p = (void *)GetProcAddress(module, name);
    if (!p)
        printf("%s has no %s\n", dll, name);
    return p;
}

static int calls;

static int __cdecl new_handler(size_t size)
{
    printf("new handler: %s\n", size == (size_t)-1 / 2 ? "the size" : "another size");
    return ++calls < 3;
}

static void operators(void)
{
    void *(__cdecl *make)(size_t) = (void *(__cdecl *)(size_t))find("msvcrt.dll", "??2@YAPEAX_K@Z");
    void *(__cdecl *make_array)(size_t) = (void *(__cdecl *)(size_t))find("msvcrt.dll", "??_U@YAPEAX_K@Z");
    void(__cdecl *drop)(void *) = (void(__cdecl *)(void *))find("msvcrt.dll", "??3@YAXPEAX@Z");
    void(__cdecl *drop_array)(void *) = (void(__cdecl *)(void *))find("msvcrt.dll", "??_V@YAXPEAX@Z");
    void *(__cdecl *set)(void *) = (void *(__cdecl *)(void *))find("msvcrt.dll", "?_set_new_handler@@YAP6AH_K@ZP6AH0@Z@Z");
    char *p = (char *)make(100), *q = (char *)make_array(0);
    printf("new: %d %d\n", p != NULL, q != NULL);
    memset(p, 1, 100);
    drop(p);
    drop_array(q);
    drop(NULL);
    printf("too much: %d\n", make((size_t)-1 / 2) != NULL);
    printf("no handler before: %d\n", set((void *)new_handler) == NULL);
    printf("too much: %d\n", make((size_t)-1 / 2) != NULL);
    printf("too much: %d\n", make_array((size_t)-1 / 2) != NULL);
    printf("the handler: %d\n", set(NULL) == (void *)new_handler);
}

static void __cdecl pure_handler(void)
{
    printf("pure call handler\n");
    fflush(stdout);
}

/* The child process: a pure virtual call in the DLL. */
static void pure(const char *dll, int handled)
{
    void(__cdecl *call)(void) = (void(__cdecl *)(void))find(dll, "_purecall");
    SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX);
    if (handled) {
        void *(__cdecl *set)(void *) = (void *(__cdecl *)(void *))find(dll, "_set_purecall_handler");
        void *(__cdecl *get)(void) = (void *(__cdecl *)(void))find(dll, "_get_purecall_handler");
        printf("before: %d", set((void *)pure_handler) != NULL);
        printf(", now: %d\n", get() == (void *)pure_handler);
    }
    fflush(stdout);
    call();
    printf("not here\n");
}

static void run_pure(const char *dll, int handled)
{
    char path[MAX_PATH], line[MAX_PATH + 40];
    STARTUPINFOA si = {sizeof si};
    PROCESS_INFORMATION pi;
    DWORD code;
    GetModuleFileNameA(NULL, path, sizeof path);
    sprintf(line, "\"%s\" %s %d", path, dll, handled);
    fflush(stdout);
    if (!CreateProcessA(NULL, line, NULL, NULL, TRUE, 0, NULL, NULL, &si, &pi)) {
        printf("no process\n");
        return;
    }
    WaitForSingleObject(pi.hProcess, INFINITE);
    GetExitCodeProcess(pi.hProcess, &code);
    CloseHandle(pi.hThread);
    CloseHandle(pi.hProcess);
    printf("_purecall in %s ends with %lx\n", dll, code);
}

typedef char *(__cdecl *Undecorate)(char *, const char *, int, void *(__cdecl *)(size_t), void(__cdecl *)(void *), unsigned short);

static void names(const char *dll)
{
    static const char *const types[] = {"H", "PEAH", "PEBD", "?AVfoo@@", "?AV?$list@H@std@@", ".?AVfoo@@"};
    Undecorate undecorate = (Undecorate)find(dll, "__unDName");
    char text[64], *made;
    int i;
    printf("%s:", dll);
    for (i = 0; i < 6; i++)
        printf(" [%s]", undecorate(text, types[i], sizeof text, malloc, free, 0x2800));
    printf(" [%s]", undecorate(text, "PEAH", 6, malloc, free, 0x2800));
    made = undecorate(NULL, "?AVfoo@@", 0, malloc, free, 0x2800);
    printf(" [%s]", made);
    free(made);
    printf(" [%s]\n", undecorate(text, "plain", sizeof text, malloc, free, 0));
}

static void unsigned_chars(void)
{
    int(__cdecl * init)(void) = (int(__cdecl *)(void))find("msvcrt.dll", "__lconv_init");
    struct lconv *(__cdecl * get)(void) = (struct lconv * (__cdecl *)(void)) find("msvcrt.dll", "localeconv");
    int before = (unsigned char)get()->frac_digits, r = init();
    printf("__lconv_init: %d, %d before, %d after, point %s\n", r, before, (unsigned char)get()->frac_digits, get()->decimal_point);
}

static void private_names(void)
{
    static const char *const same[] = {
        "_o_free", "_o_realloc", "_o_terminate", "_o_abort", "_o__cexit", "_o__errno", "_o__configure_narrow_argv", "_o__crt_atexit",
        "_o__initialize_onexit_table", "_o__register_onexit_function", "_o__execute_onexit_table", "_o__invalid_parameter_noinfo", "_o__purecall",
        "_o__seh_filter_dll", "_o___stdio_common_vswprintf", "_o___stdio_common_vsnwprintf_s", "_o___std_exception_copy", "_o___std_exception_destroy",
        "_o___std_type_info_destroy_list", "_o____lc_codepage_func", "_o__calloc_base", "_o__free_base", "_o_setlocale", "_o_fclose", "_o__wsplitpath_s"};
    int i, there = 0;
    void *(__cdecl *allocate)(size_t) = (void *(__cdecl *)(size_t))find("ucrtbase.dll", "_o_malloc");
    void *(__cdecl *base)(size_t) = (void *(__cdecl *)(size_t))find("ucrtbase.dll", "_malloc_base");
    void(__cdecl *release)(void *) = (void(__cdecl *)(void *))find("ucrtbase.dll", "_o_free");
    size_t(__cdecl * size)(void *) = (size_t(__cdecl *)(void *))find("ucrtbase.dll", "_msize");
    unsigned long(__cdecl * number)(const wchar_t *, wchar_t **, int) = (unsigned long(__cdecl *)(const wchar_t *, wchar_t **, int))find("ucrtbase.dll", "_o_wcstoul");
    int(__cdecl * compare)(const wchar_t *, const wchar_t *) = (int(__cdecl *)(const wchar_t *, const wchar_t *))find("ucrtbase.dll", "_o__wcsicmp");
    double(__cdecl * real)(const char *, char **) = (double(__cdecl *)(const char *, char **))find("ucrtbase.dll", "strtold");
    float(__cdecl * up)(float) = (float(__cdecl *)(float))find("ucrtbase.dll", "_o_ceilf");
    void *a = allocate(20), *b = base(30);
    for (i = 0; i < (int)(sizeof same / sizeof same[0]); i++)
        there += find("ucrtbase.dll", same[i]) != NULL;
    printf("_o_ names: %d of %d\n", there, i);
    printf("sizes %d %d, wcstoul %lu, _wcsicmp %d, strtold %g, ceilf %g\n", (int)size(a), (int)size(b), number(L"ff", NULL, 16), compare(L"Abc", L"aBC"),
           real("2.5e3", NULL), up(1.25f));
    release(a);
    release(b);
}

int main(int argc, char **argv)
{
    if (argc == 3) {
        pure(argv[1], argv[2][0] == '1');
        return 0;
    }
    operators();
    run_pure("msvcrt.dll", 0);
    run_pure("ucrtbase.dll", 0);
    run_pure("ucrtbase.dll", 1);
    run_pure("vcruntime140.dll", 1);
    names("vcruntime140.dll");
    names("ucrtbase.dll");
    names("msvcrt.dll");
    unsigned_chars();
    private_names();
    return 0;
}
