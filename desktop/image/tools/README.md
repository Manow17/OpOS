# desktop/image/tools

`wicimg.c` is a Windows-only probe. It uses the Windows Imaging Component (WIC) to make image test data and to record what Windows decodes. It is not part of OpOS.

Build it outside the repo (for example in a scratch folder), from a .bat:

    call "C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat"
    cl /nologo /O2 /MT /W4 <repo>\desktop\image\tools\wicimg.c ole32.lib windowscodecs.lib

Run it:

    wicimg encode <bmp|png|jpeg> <pixfmt> <width> <height> <in.bin> <out.file> [options]
    wicimg decode <in.file> <out.bin> [--time N]

- `pixfmt` is one of `bw 1idx 2idx 4idx 8idx 2gray 4gray 8gray 16gray 555 565 24bgr 32bgr 32bgra 48rgb 64rgba`. `in.bin` holds the pixels in that WIC format: rows top-down, stride `(width*bpp+7)/8`, sub-byte pixels packed from the most significant bit, 16-bit samples little-endian.
- Encode options: `--palette pal.bin` (indexed formats, required; u32 `0xAARRGGBB` entries), `--quality Q` (jpeg, 0.0-1.0), `--subsampling 420|422|444|440` (jpeg), `--interlace` and `--filter none|sub|up|avg|paeth|adaptive` (png), `--v5` (bmp).
- `decode` writes u32 width, u32 height, then straight (not premultiplied) B,G,R,A bytes, rows top-down. `--time N` repeats the decode from the in-memory file bytes N times and prints the best and median times.
- Exit codes: 0 ok; 1 an HRESULT or file failure; 2 a usage error; 3 the encoder would change the pixel format (it prints `format changed to <name>` and writes nothing).
