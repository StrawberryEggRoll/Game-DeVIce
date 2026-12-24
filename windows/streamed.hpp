// SPDX-License-Identifier: GPL-3.0-only
// VODKA / LMB on x64. See larp-gpu/src/{pieces,streamed}.rs and
// apps/larp/src/hooks.rs (vertex_copy_filled, pager_windows and pager_init).
// A streamed buffer's +0x38 is a token, never a pointer to dereference.
// After a verified edit, ask the existing renderer to refresh the overlapping
// pieces from the CPU copy, exactly as it does after a vertex editor fill.
#pragma once
#include <windows.h>
#include <bcrypt.h>
#include <cstdint>
#include <cstring>

namespace gd_streamed {
namespace detail {
static_assert(sizeof(uintptr_t) == 8);
struct Build {
    const char *name;
    DWORD file_size, routine, bytes, globals;
    const char *image_hash, *routine_hash;
};
// These entries are private, build-specific functions, not a stable Rust
// ABI. Derive nothing from the filename. An unknown build gets no calls.
inline constexpr Build builds[] = {
    {"VODKA 0.9.2 Vicki", 44506112, 0x11BCFE0, 0x39F, 0x29D2820,
     "7b7b7da00c0c6b980193596774c20a81ea43d83befab45a1243f9141e3692d36",
     "6f9118a77bca7b05ccd5997af7659326211a12e18b2c2f7417975a4dec023322"},
    {"VODKA 0.9.2", 44504576, 0x11BCFE0, 0x39F, 0x29D2820,
     "286fd48de30c2ee1638cfd88cf37002e3e44a0b69317090cfb2f46845283426d",
     "6f9118a77bca7b05ccd5997af7659326211a12e18b2c2f7417975a4dec023322"},
    {"LMB 0.8.1", 37985792, 0xB41FC0, 0x360, 0x23640B8,
     "b5c223483973cadf346830588501bda7d236e008aa8fbc70b55db7ea39efda3d",
     "cc34cd035cd061ef16c5474858ce513febc73916506e7f447ce319e48ca174ef"},
    {"LMB 0.8.1 znver5", 38136320, 0xB32880, 0x348, 0x2388078,
     "cde07a26fa27976267251d26699509898adb6dcdcd6ea228aff314637f8909b7",
     "fc8fff3315f46dd9366ba959c6d56700f04b229e7fe44cdda7a9232fcbfd2ace"}
};

inline bool matches(const void *data, DWORD bytes, const char *expected) {
    unsigned char digest[32];
    if (BCryptHash(BCRYPT_SHA256_ALG_HANDLE, nullptr, 0,
            static_cast<PUCHAR>(const_cast<void *>(data)), bytes, digest, sizeof digest) < 0) return false;
    constexpr char hex[] = "0123456789abcdef";
    for (auto b : digest)
        if (*expected++ != hex[b >> 4] || *expected++ != hex[b & 15]) return false;
    return *expected == 0;
}

inline const Build *identify(const wchar_t *path) {
    HANDLE file = CreateFileW(path, GENERIC_READ, FILE_SHARE_READ, nullptr, OPEN_EXISTING, 0, nullptr);
    if (file == INVALID_HANDLE_VALUE) return nullptr;
    LARGE_INTEGER size{};
    const Build *verified = nullptr;
    if (GetFileSizeEx(file, &size)) for (const auto &build : builds) {
        if (size.QuadPart != build.file_size) continue;
        auto mapping = CreateFileMappingW(file, nullptr, PAGE_READONLY, 0, 0, nullptr);
        if (!mapping) break;
        auto data = MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, 0);
        if (data) {
            __try {
                if (matches(data, build.file_size, build.image_hash)) verified = &build;
            } __except (EXCEPTION_EXECUTE_HANDLER) { verified = nullptr; }
            UnmapViewOfFile(data);
        }
        CloseHandle(mapping);
        if (verified) break;
    }
    CloseHandle(file);
    return verified;
}

inline const Build *executable() {
    wchar_t path[1024];
    auto n = GetModuleFileNameW(nullptr, path, _countof(path));
    return n && n < _countof(path) ? identify(path) : nullptr;
}

inline const Build *host_build() {
    static const Build *const build = executable();
    return build;
}

// Each of the three editor callbacks passes &{cpu,size,gpu} in RCX, the
// source pointer in RDX and its byte length in R8. The host queues copies
// before returning. There is no return value or GPU completion signal.
struct Windows { uintptr_t cpu, size, gpu; };
using Filled = void (WINAPI *)(const Windows *, uintptr_t, size_t);
inline constexpr uintptr_t pager = 0x09E1DAC0; // title 1.0.2.1
inline constexpr size_t limit = 256 * 1024;    // same bound as phoneswap::buffer
inline thread_local const char *last = "no streamed geometry requested";
inline bool fail(const char *message) { last = message; return false; }

inline bool runtime(uintptr_t module, const Build &build) {
    const auto at = module + build.routine;
    MEMORY_BASIC_INFORMATION page{};
    DWORD64 base = 0;
    auto function = RtlLookupFunctionEntry(at, &base, nullptr);
    if (!function || base != module || function->BeginAddress != build.routine ||
        function->EndAddress != build.routine + build.bytes) return false;
    auto p = reinterpret_cast<const void *>(at);
    if (!VirtualQuery(p, &page, sizeof page) || page.Type != MEM_IMAGE || page.State != MEM_COMMIT ||
        reinterpret_cast<uintptr_t>(page.AllocationBase) != module ||
        page.Protect != PAGE_EXECUTE_READ ||
        at + build.bytes > reinterpret_cast<uintptr_t>(page.BaseAddress) + page.RegionSize) return false;
    return matches(p, build.bytes, build.routine_hash);
}

inline bool windows_at(uintptr_t title, const uintptr_t *globals, Windows &w) {
    if (!globals || title < 65536 || title > UINTPTR_MAX - pager - sizeof(Windows)) return false;
    const uintptr_t first = title + pager;
    // Check the launcher's own WINDOW_GLOBALS against the verified title.
    // Do not follow arbitrary addresses from the host or infer the GPU token.
    for (size_t i = 0; i < 3; ++i) if (globals[i] != first + i * sizeof(uintptr_t)) return false;
    std::memcpy(&w, reinterpret_cast<const void *>(first), sizeof w);
    return true;
}

inline bool submit(Windows w, uintptr_t cpu, size_t len, bool upload, Filled filled) {
    // In these builds pager_init reserves a single CPU arena for both
    // windows and an entirely separate, inaccessible range for GPU tokens.
    // pager::in_arena works in complete 64 KiB pages.
    const auto usable = w.size & ~uintptr_t(65535);
    if (!filled || w.cpu < 65536 || w.cpu != w.gpu || w.size > UINTPTR_MAX - w.cpu ||
        w.size / 65536 > UINT32_MAX ||
        !len || len > limit || len > usable || cpu < w.cpu || cpu - w.cpu > usable - len)
        return fail("outside the streamed vertex arena");
    const uintptr_t end = cpu + len;
    for (auto p = cpu; p < end;) {
        MEMORY_BASIC_INFORMATION page{};
        if (!VirtualQuery(reinterpret_cast<void *>(p), &page, sizeof page) ||
            page.State != MEM_COMMIT || page.Type != MEM_PRIVATE ||
            (page.Protect & PAGE_GUARD) || (page.Protect & 255) != PAGE_READWRITE)
            return fail("unavailable streamed vertex memory");
        const uintptr_t next = reinterpret_cast<uintptr_t>(page.BaseAddress) + page.RegionSize;
        if (next <= p) return fail("invalid streamed vertex range");
        p = next;
    }
    if (upload) filled(&w, cpu, len);
    return true;
}
} // namespace detail

inline const char *status() { return detail::last; }

// Call on a VISE script tick, after the world.cpp title check and the phone
// layout checks. Validation never calls the renderer. Only pass geometry,
// not a material scalar. Re-submit the original bytes when putting it away.
inline bool sync(uintptr_t title_base, uintptr_t cpu_address, size_t length, bool upload) {
    using namespace detail;
    const Build *const build = host_build();
    if (!build) return fail("unrecognized renderer build");
    const auto module = reinterpret_cast<uintptr_t>(GetModuleHandleW(nullptr));
    __try {
        if (!module || !runtime(module, *build)) return fail("renderer routine did not match");
        Windows w{};
        if (!windows_at(title_base, reinterpret_cast<const uintptr_t *>(module + build->globals), w))
            return fail("renderer pager does not match the game image");
        if (!submit(w, cpu_address, length, upload, reinterpret_cast<Filled>(module + build->routine)))
            return false;
        last = build->name;
        return true;
    } __except (GetExceptionCode() == EXCEPTION_ACCESS_VIOLATION ||
                GetExceptionCode() == EXCEPTION_IN_PAGE_ERROR ? EXCEPTION_EXECUTE_HANDLER : EXCEPTION_CONTINUE_SEARCH) {
        return fail("streamed geometry unavailable");
    }
}
} // namespace gd_streamed
