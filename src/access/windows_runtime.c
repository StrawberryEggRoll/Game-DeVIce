/* SPDX-License-Identifier: GPL-3.0-only
 * LLVM-MinGW with UCRT headers and MSVC link.exe use the same x64 C ABI.
 * Resolve the alternate CRT names when the emulator object is selected,
 * including when Cargo bundles these objects into the Rust staticlib. */
#include <_mingw.h>
#if !defined(_UCRT) || !defined(_WIN64)
#error Build with an x86_64 LLVM-MinGW UCRT toolchain.
#endif
#pragma comment(lib, "legacy_stdio_definitions.lib")
#pragma comment(linker, "/alternatename:___chkstk_ms=__chkstk")
#pragma comment(linker, "/alternatename:__imp__setjmp=__imp___intrinsic_setjmp")
#pragma comment(linker, "/alternatename:strdup=_strdup")
#pragma comment(linker, "/alternatename:strcasecmp=_stricmp")
#pragma comment(linker, "/alternatename:lseek=_lseek")
#pragma comment(linker, "/alternatename:close=_close")
#pragma comment(linker, "/alternatename:read=_read")
#pragma comment(linker, "/alternatename:write=_write")

#include "windows_paths.h"
#include "emulation.c"
#include "save_file.c"
