"""Compile GPUI's HLSL into shaders/*.cso with the d3dcompiler_47.dll that ships in Windows.

GPUI's build script normally runs fxc.exe from the Windows SDK. This gives the same
objects without the SDK. Re-run it after changing the gpui version:

    python tools/compile_shaders.py <path to gpui_renderer_d3d11/src/shaders.hlsl>
"""
import ctypes, pathlib, sys

MODULES = "quad opaque_quad shadow path_tile underline monochrome_sprite subpixel_sprite polychrome_sprite".split()
OPTIMIZATION_LEVEL3 = 1 << 15
GET_POINTER, GET_SIZE, RELEASE = 3, 4, 2


def method(blob, index, result):
    vtable = ctypes.cast(blob, ctypes.POINTER(ctypes.POINTER(ctypes.c_void_p))).contents
    return ctypes.WINFUNCTYPE(result, ctypes.c_void_p)(vtable[index])(blob)


def take(blob):
    data = ctypes.string_at(method(blob, GET_POINTER, ctypes.c_void_p), method(blob, GET_SIZE, ctypes.c_size_t))
    method(blob, RELEASE, ctypes.c_ulong)
    return data


def main():
    source = pathlib.Path(sys.argv[1]).read_bytes()
    out = pathlib.Path(__file__).resolve().parent.parent / "shaders"
    out.mkdir(exist_ok=True)
    compile_ = ctypes.WinDLL("d3dcompiler_47").D3DCompile
    compile_.argtypes = [ctypes.c_char_p, ctypes.c_size_t, ctypes.c_char_p, ctypes.c_void_p, ctypes.c_void_p,
                         ctypes.c_char_p, ctypes.c_char_p, ctypes.c_uint, ctypes.c_uint,
                         ctypes.POINTER(ctypes.c_void_p), ctypes.POINTER(ctypes.c_void_p)]
    for module in MODULES:
        for stage, suffix in (("vertex", "vs"), ("fragment", "ps")):
            code, errors = ctypes.c_void_p(), ctypes.c_void_p()
            result = compile_(source, len(source), b"shaders.hlsl", None, None, f"{module}_{stage}".encode(),
                              f"{suffix}_4_1".encode(), OPTIMIZATION_LEVEL3, 0, ctypes.byref(code), ctypes.byref(errors))
            if result != 0:
                sys.exit(f"{module}_{stage}: {take(errors).decode() if errors else hex(result & 0xFFFFFFFF)}")
            (out / f"{module}_{suffix}.cso").write_bytes(take(code))
    print(f"wrote {2 * len(MODULES)} shaders to {out}")


main()
