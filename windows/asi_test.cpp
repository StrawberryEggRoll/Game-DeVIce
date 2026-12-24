// SPDX-License-Identifier: GPL-3.0-only
// Offline integration test. Build twice in target/smoke with /Iwindows/sdk:
//   /LD /DGD_TEST_PROVIDER -> vise_core.dll    (only this test's mock API)
//   default                -> asi_test.exe
// Copy the finished ASI into target/smoke/plugins before running the test.
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <cassert>
#include <cstdio>
#include <cstring>
#include <filesystem>
#include <fstream>
#include "sdk/game_ui.hpp"

#ifdef GD_TEST_PROVIDER
static vise_gameui_api_v1 gameui{};
extern "C" __declspec(dllexport) void test_install_api(const vise_gameui_api_v1* in) {
    gameui = *in;
}
extern "C" __declspec(dllexport) int VISE_CALL vise_core_get_gameui_api(void* out, uint32_t size) {
    if (size < sizeof(gameui) || !gameui.ctx) return 0;
    std::memcpy(out, &gameui, sizeof gameui);
    return 1;
}
#else
namespace fs = std::filesystem;
namespace {
vise_tick_fn script;
vise_hud_fn hud;
uint32_t registered, cleared, added, removed, icons, released;
vise_status_t capture_icon(void*, const char* name, uint32_t w, uint32_t h,
                           const uint8_t* rgba, size_t n, uint64_t* key) {
    assert(w == 128 && h == 128 && n == w * h * 4 && rgba);
    assert(!std::strcmp(name, "gd_handheld") || !std::strcmp(name, "gd_bills_pc"));
    size_t opaque = 0, distinct = 0;
    for (size_t i = 0; i < n; i += 4) {
        if (rgba[i+3] == 255) ++opaque;
        if (std::memcmp(rgba, rgba + i, 4)) ++distinct;
    }
    assert(opaque > 128 && distinct > 128);
    *key = 1000 + ++icons;
    return VISE_OK;
}
vise_gameui_api_v1 gameui() {
    vise_gameui_api_v1 t{};
    t.size = sizeof t;
    t.version = VISE_GAMEUI_API_VERSION;
    t.ctx = &icons;
    t.picture_rgba = capture_icon;
    t.picture_release = [](void*, uint64_t) { ++released; return VISE_OK; };
    t.phone_app_add = [](void*, const char*, const char* title, uint64_t key, uint32_t* id) {
        assert(key == added + 1001);
        assert(!std::strcmp(title, added == 0 ? "Game Boy Color" : "Bill's PC"));
        *id = ++added;
        return VISE_OK;
    };
    t.phone_app_remove = [](void*, uint32_t) { ++removed; return VISE_OK; };
    t.phone_app_poll = [](void*, uint32_t, uint32_t* opened) {
        *opened = 0; return VISE_OK;
    };
    t.phone_is_open = [](void*, int32_t* open) { *open = 0; return VISE_OK; };
    t.phone_overlay_set = [](void*, uint32_t, int32_t, const char*) { return VISE_OK; };
    t.phone_screen_state = [](void*, vise_gameui_phone_state_v1*) { return VISE_OK; };
    return t;
}
vise_host_api_v1 make_host() {
    vise_host_api_v1 host{};
    host.size = sizeof host;
    host.abi_major = VISE_ABI_MAJOR;
    host.abi_minor = VISE_ABI_MINOR;
    host.log = [](void*, vise_log_level_t, vise_str_view_t s) {
        std::printf("%.*s\n", static_cast<int>(s.len), s.data);
    };
    host.register_tick = [](void*, vise_tick_fn fn, void*, vise_handle_t* handle) {
        script = fn; handle->id = ++registered; return VISE_OK;
    };
    host.register_hud = [](void*, vise_hud_fn fn, void*, vise_handle_t* handle) {
        hud = fn; handle->id = ++registered; return VISE_OK;
    };
    host.register_pause_entry = [](void*, const vise_pause_entry_desc_v1* d, vise_handle_t* handle) {
        assert(d->on_select && d->on_command && d->label.len == sizeof("Game Boy Color") - 1);
        handle->id = ++registered; return VISE_OK;
    };
    host.set_pause_page_active = [](void*, vise_handle_t, int32_t) { return VISE_OK; };
    host.return_to_pause_entry = [](void*, vise_handle_t) { return VISE_OK; };
    host.unregister_tick = host.unregister_hud = host.unregister_pause_entry =
        [](void*, vise_handle_t h) { assert(h.id); ++cleared; return VISE_OK; };
    host.invoke_native = [](void*, uint64_t, vise_native_ctx_v1*) { return VISE_ERR_UNAVAILABLE; };
    return host;
}
HMODULE checked_load(const fs::path& p) {
    auto mod = LoadLibraryExW(p.c_str(), nullptr,
        LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32);
    if (!mod) std::fwprintf(stderr, L"LoadLibrary failed for %ls (error %lu)\n", p.c_str(), GetLastError());
    assert(mod);
    return mod;
}
} // namespace

int main() {
    wchar_t path[32768]{};
    auto n = GetModuleFileNameW(nullptr, path, _countof(path));
    assert(n && n < _countof(path));
    const auto root = fs::canonical(path).parent_path();
    if (root.filename() != "smoke" || root.parent_path().filename() != "target") {
        std::fputs("Run only in the isolated target/smoke test directory.\n", stderr);
        return 1;
    }
    const auto data = root / L"mods" / L"GameDevice";
    fs::create_directories(data);
    assert(fs::canonical(data) == data);
    // Never bind to a real VISE core or a game process.
    auto mock = checked_load(root / L"vise_core.dll");
    auto install = reinterpret_cast<void(*)(const vise_gameui_api_v1*)>(GetProcAddress(mock, "test_install_api"));
    assert(install);
    auto table = gameui();
    install(&table);
    for (uint32_t expected : {1u, 2u}) {
        registered = cleared = added = removed = icons = released = 0;
        std::ofstream(data / "settings.ini") << "model=0\nextras=" << expected - 1 << "\n";
        std::ofstream(data / "hotkey.txt") << "0\n";
        auto mod = checked_load(root / L"plugins" / L"GameDevice.asi");
        auto init = reinterpret_cast<vise_plugin_entry_fn>(GetProcAddress(mod, "vise_plugin_init"));
        auto stop = reinterpret_cast<vise_plugin_shutdown_fn>(GetProcAddress(mod, "vise_plugin_shutdown"));
        assert(init && stop);
        auto host = make_host();
        vise_plugin_info_v1 info{};
        assert(init(&host, &info) == VISE_OK && info.abi_minor == VISE_ABI_MINOR);
        assert(script && hud && registered == 3);
        for (int i = 0; i < 100; ++i) {
            script(nullptr, .016);
            hud(nullptr, nullptr);
            if (fs::is_directory(data / "roms" / "Genesis") && added == expected) break;
            Sleep(10);
        }
        for (auto folder : {"GB", "GBC", "GBA", "NES", "SNES", "Genesis"})
            assert(fs::is_directory(data / "roms" / folder));
        assert(icons == expected && added == expected);
        stop(&host);
        assert(cleared == registered && removed == added && released == icons);
        assert(FreeLibrary(mod));
        script = nullptr;
        hud = nullptr;
    }
    assert(FreeLibrary(mock));
    std::puts("PASS: ASI load, VISE callbacks, Rust worker, six ROM folders, RGBA icons, extras off/on, shutdown and reload.");
}
#endif
