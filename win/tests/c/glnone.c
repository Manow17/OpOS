/* OpenGL without a context: every function is there and does nothing, no
 * context for a DC that has no pixel format. */
// libs: opengl32 gdi32
#include <windows.h>
#include <GL/gl.h>
#include <stdio.h>

typedef int(WINAPI *PixelFormatOf)(HDC);
typedef BOOL(WINAPI *Swap)(HDC);

static DWORD error;

/* The value a call gave, and its error beside it. */
#define TELL(what, call)                           \
    do {                                           \
        int answer;                                \
        SetLastError(0);                           \
        answer = (call);                           \
        error = GetLastError();                    \
        printf("%s: %d %lu\n", what, answer, error); \
    } while (0)

static void contexts(void)
{
    HDC dc = CreateCompatibleDC(NULL), bad = (HDC)(size_t)0x1234;
    HGLRC none = (HGLRC)(size_t)0x10000;
    HMODULE dll = GetModuleHandleA("opengl32");
    PixelFormatOf format = (PixelFormatOf)(void *)GetProcAddress(dll, "wglGetPixelFormat");
    Swap swap = (Swap)(void *)GetProcAddress(dll, "wglSwapBuffers");

    TELL("a DC without a format", wglCreateContext(dc) != NULL);
    TELL("no DC", wglCreateContext(NULL) != NULL);
    TELL("a wrong DC", wglCreateContext(bad) != NULL);
    TELL("a layer", wglCreateLayerContext(dc, 0) != NULL);
    TELL("current context", wglGetCurrentContext() != NULL);
    TELL("current DC", wglGetCurrentDC() != NULL);
    TELL("make none current", wglMakeCurrent(NULL, NULL));
    TELL("make a wrong one current", wglMakeCurrent(NULL, none));
    TELL("delete none", wglDeleteContext(NULL));
    TELL("delete a wrong one", wglDeleteContext(none));
    TELL("share", wglShareLists(none, none));
    TELL("copy", wglCopyContext(none, none, GL_ALL_ATTRIB_BITS));
    TELL("an extension", wglGetProcAddress("glGenBuffers") != NULL);
    TELL("a plain function", wglGetProcAddress("glBegin") != NULL);
    TELL("the DC's format", format(dc));
    TELL("swap a DC in memory", swap(dc));
    TELL("swap a wrong DC", swap(bad));
    TELL("glyphs", wglUseFontBitmapsA(dc, 'a', 1, 1));
    DeleteDC(dc);
}

int main(void)
{
    GLint numbers[4] = {77, 77, 77, 77};
    GLfloat width = 5;
    GLuint texture = 9;
    GLboolean flag = 7;

    contexts();
    glClearColor(1, 0.5f, 0, 1);
    glClear(GL_COLOR_BUFFER_BIT);
    glMatrixMode(GL_PROJECTION);
    glOrtho(-1, 1, -1, 1, 0, 1);
    glBegin(GL_TRIANGLES);
    glVertex3f(0, 0, 0);
    glEnd();
    glTexImage2D(GL_TEXTURE_2D, 0, GL_RGBA, 1, 1, 0, GL_RGBA, GL_UNSIGNED_BYTE, numbers);
    printf("error %x, again %x\n", glGetError(), glGetError());
    printf("version %d\n", glGetString(GL_VERSION) != NULL);
    glGetIntegerv(GL_VIEWPORT, numbers);
    glGetFloatv(GL_LINE_WIDTH, &width);
    glGetBooleanv(GL_BLEND, &flag);
    glGenTextures(1, &texture);
    printf("untouched: %d %.1f %d %u\n", numbers[0], width, flag, texture);
    printf("enabled %d, texture %d, list %d, new lists %u, mode %d\n", glIsEnabled(GL_BLEND), glIsTexture(1), glIsList(1), glGenLists(1), glRenderMode(GL_RENDER));
    glFlush();
    glFinish();
    return 0;
}
