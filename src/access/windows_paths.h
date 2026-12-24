/* SPDX-License-Identifier: GPL-3.0-only
 * Rust passes UTF-8 cartridge and battery names. Keep the UCRT locale of
 * the host game untouched and use wide APIs even for temporary saves. */
#pragma once
#include <windows.h>
#include <errno.h>
#include <stdio.h>
#include <wchar.h>
#include "rom_library.h"

enum { GD_PATH_COUNT = DIGAMMA_PATH_CAP + 32 };

static inline int gd_widen(const char *text, wchar_t *out, int capacity)
{
    if (MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, text, -1, out, capacity)) return 1;
    errno = GetLastError() == ERROR_INSUFFICIENT_BUFFER ? ENAMETOOLONG : EINVAL;
    return 0;
}

static inline FILE *gd_open(const char *path, const char *mode)
{
    wchar_t file[GD_PATH_COUNT], flags[16];
    if (!gd_widen(path, file, GD_PATH_COUNT) || !gd_widen(mode, flags, 16)) return NULL;
    return _wfopen(file, flags);
}

static inline BOOL gd_move(const char *source, const char *dest, DWORD flags)
{
    wchar_t from[GD_PATH_COUNT], to[GD_PATH_COUNT];
    return gd_widen(source, from, GD_PATH_COUNT) && gd_widen(dest, to, GD_PATH_COUNT)
        && MoveFileExW(from, to, flags);
}

static inline int gd_remove(const char *path)
{
    wchar_t file[GD_PATH_COUNT];
    return gd_widen(path, file, GD_PATH_COUNT) ? _wremove(file) : -1;
}

/* Scoped to the translation units including the three upstream readers. */
#define fopen gd_open
#define MoveFileExA gd_move
#define remove gd_remove
