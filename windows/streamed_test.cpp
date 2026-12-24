// SPDX-License-Identifier: GPL-3.0-only
// No game execution. Optional arguments are installed EXE paths for
// read-only disk checks. Only the local recording function is ever called.
#include "streamed.hpp"
#include <cstdio>
#include <vector>

#define CHECK(test) do { if (!(test)) { \
    std::fprintf(stderr, "streamed test failed at line %d: %s\n", __LINE__, #test); return 1; \
} } while (0)

namespace {
using namespace gd_streamed::detail;
int calls;
Windows got{};
uintptr_t submitted;
size_t length;
void WINAPI record(const Windows *windows, uintptr_t p, size_t len) {
    ++calls;
    got = *windows;
    submitted = p;
    length = len;
}

int check_loaded_code() {
    // Exercise the same runtime checks on a function in our own test image.
    const auto at = reinterpret_cast<uintptr_t>(&runtime);
    DWORD64 image = 0;
    const auto f = RtlLookupFunctionEntry(at, &image, nullptr);
    CHECK(f && image + f->BeginAddress == at);
    const DWORD len = f->EndAddress - f->BeginAddress;
    unsigned char digest[32];
    CHECK(BCryptHash(BCRYPT_SHA256_ALG_HANDLE, nullptr, 0, reinterpret_cast<PUCHAR>(at),
                     len, digest, sizeof digest) >= 0);
    constexpr char hex[] = "0123456789abcdef";
    char expected[65]{};
    for (size_t i = 0; i < sizeof digest; ++i) {
        expected[i*2] = hex[digest[i] >> 4];
        expected[i*2 + 1] = hex[digest[i] & 15];
    }
    Build b{"test", 0, f->BeginAddress, len, 0, nullptr, expected};
    CHECK(runtime(image, b));
    --b.bytes;
    CHECK(!runtime(image, b));
    ++b.bytes;
    expected[0] = '?';
    CHECK(!runtime(image, b));
    return 0;
}

int fixture() {
    // This test's executable is not an allowed host, even for preflight.
    CHECK(!gd_streamed::sync(0, 0, 0, false));
    CHECK(!gd_streamed::sync(0, 0, 0, true));
    constexpr size_t size = 8 * 65536;
    auto arena = VirtualAlloc(nullptr, size, MEM_RESERVE, PAGE_READWRITE);
    CHECK(arena && VirtualAlloc(arena, size - 65536, MEM_COMMIT, PAGE_READWRITE) == arena);
    const uintptr_t base = reinterpret_cast<uintptr_t>(arena);
    Windows original{base, size, base}, copy{};
    const uintptr_t first = reinterpret_cast<uintptr_t>(&original);
    uintptr_t globals[] = {first, first + 8, first + 16};
    CHECK(windows_at(first - pager, globals, copy));
    CHECK(!windows_at(first - pager + 8, globals, copy));
    CHECK(!windows_at(UINTPTR_MAX - pager, globals, copy));
    CHECK(copy.cpu == base && copy.size == size && copy.gpu == base);
    CHECK(submit(copy, base + 128, limit, false, record));
    CHECK(!submit(copy, base - 1, 8, true, record));
    CHECK(!submit(copy, base, 0, true, record));
    CHECK(!submit(copy, base, limit + 1, true, record));
    CHECK(!submit(copy, base + size - 8, 16, true, record));
    CHECK(!submit(copy, base + size - 65536 - 8, 16, true, record)); // uncommitted tail
    CHECK(!submit(copy, UINTPTR_MAX - 8, 32, true, record));
    CHECK(!submit({base, UINTPTR_MAX, base}, base, 8, true, record));
    CHECK(!submit({base, 1ull << 48, base}, base, 8, true, record));
    CHECK(!submit({base, size, base + size}, base, 8, true, record));
    CHECK(!submit(copy, base, 8, true, nullptr));
    CHECK(!calls);
    CHECK(submit(copy, base + 128, limit, true, record));
    CHECK(calls == 1 && submitted == base + 128 && length == limit);
    CHECK(got.cpu == base && got.size == size && got.gpu == base);
    CHECK(VirtualFree(arena, 0, MEM_RELEASE));
    std::puts("Geometry preflight, bounds, unknown host and simulated upload passed.");
    return 0;
}

int disk(const wchar_t *path) {
    const auto *b = identify(path);
    CHECK(b);
    // Read as data. The three verified PE layouts all put .text at RVA
    // 0x1000, file offset 0x400. The routine contains no base relocations.
    const DWORD raw = b->routine - 0x1000 + 0x400;
    CHECK(raw + b->bytes <= b->file_size);
    std::vector<BYTE> code(b->bytes);
    HANDLE file = CreateFileW(path, GENERIC_READ, FILE_SHARE_READ, nullptr, OPEN_EXISTING, 0, nullptr);
    CHECK(file != INVALID_HANDLE_VALUE);
    CHECK(SetFilePointer(file, static_cast<LONG>(raw), nullptr, FILE_BEGIN) == raw);
    DWORD n = 0;
    CHECK(ReadFile(file, code.data(), b->bytes, &n, nullptr) && n == b->bytes);
    CloseHandle(file);
    CHECK(matches(code.data(), n, b->routine_hash));
    code.back() ^= 1;
    CHECK(!matches(code.data(), n, b->routine_hash));
    std::printf("%s: executable and renderer routine digests passed.\n", b->name);
    return 0;
}
} // namespace

int wmain(int argc, wchar_t **argv) {
    if (fixture() || check_loaded_code()) return 1;
    for (int i = 1; i < argc; ++i) if (disk(argv[i])) return 1;
    return 0;
}
