// SPDX-License-Identifier: GPL-3.0-only
// VISE 1.10 bridge for Game DeVIce. The handset drawing and input masks are
// based on Bentley734's BentleyPhone and Keyside. See sdk/LICENSE for VISE.
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#include <algorithm>
#include <atomic>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <cwchar>
#include <initializer_list>
#include "sdk/game_ui.hpp"
#pragma comment(lib, "user32.lib")

extern "C" {
int gd_init(const wchar_t* data_dir);
void gd_shutdown();
int gd_open(int mode);
void gd_close();
int gd_active();
int gd_sony_active();
uint64_t gd_frame(unsigned char* rgba, size_t capacity, uint64_t last);
int gd_icon(unsigned char* rgba, size_t capacity);
int gd_pc_icon(unsigned char* rgba, size_t capacity);
void gd_world(const vise_host_api_v1* api, uint64_t phone_lo, uint64_t phone_hi);
extern IMAGE_DOS_HEADER __ImageBase;
}

namespace {
constexpr uint32_t width = 512, height = 1024;
constexpr int phone_mode = 1, hud_mode = 2, pc_mode = 3;
const vise_host_api_v1* api;
vise_gameui_api_v1 ui{};
vise_handle_t tick_id{}, hud_id{}, pause_id{};
std::atomic<bool> pause_request{};
bool from_pause;
int active_mode, tile_count;
uint64_t next_registration, started, generation, release_controls;
uint64_t last_phone_frame;
bool reported_phone, reported_sony;
bool shortcut_was_down;
// -1 selects Ctrl+Shift+G, 0 disables keyboard launch. Both launchers can
// have existing bindings for the original mod's F6 shortcut.
int shortcut = -1;
uint8_t pixels[width * height * 4];
struct Tile {
    const char* key;
    const char* label;
    int mode;
    uint64_t icon = 0;
    uint32_t id = 0;
};
Tile tiles[] = {{"gd_handheld", "Game Boy Color", phone_mode}, {"gd_bills_pc", "Bill's PC", pc_mode}};
Tile* owner;

void log(const char* message, int code = 0) {
    if (!api->log) return;
    char line[180];
    std::snprintf(line, sizeof line, "[GameDevice] %s (%d)", message, code);
    api->log(api->ctx, VISE_LOG_INFO, {line, std::strlen(line)});
}

bool data_path(wchar_t (&path)[32768]) {
    auto n = GetModuleFileNameW(reinterpret_cast<HMODULE>(&__ImageBase), path, _countof(path));
    if (!n || n >= _countof(path)) return false;
    auto parent = [&]() {
        auto slash = std::wcsrchr(path, L'\\');
        if (slash) *slash = 0;
        return slash;
    };
    if (!parent()) return false;
    // VISE watches plugins by loading shadow copies in plugins/.vise-hot.
    auto folder = std::wcsrchr(path, L'\\');
    if (folder && !_wcsicmp(folder + 1, L".vise-hot")) parent();
    if (!parent()) return false;
    constexpr wchar_t suffix[] = L"\\mods\\GameDevice";
    const auto len = std::wcslen(path);
    if (len + _countof(suffix) > _countof(path)) return false;
    std::memcpy(path + len, suffix, sizeof suffix);
    return true;
}

int parse_shortcut(const char* text) {
    if (!std::strncmp(text, "\xef\xbb\xbf", 3)) text += 3;
    text += std::strspn(text, " \t\r\n");
    char* end = nullptr;
    auto key = std::strtol(text, &end, _strnicmp(text, "0x", 2) ? 10 : 16);
    if (end == text || end[std::strspn(end, " \t\r\n")] || key < 0 || key > 254) return -1;
    return static_cast<int>(key);
}
void load_shortcut(wchar_t (&path)[32768]) {
    shortcut = -1;
    const auto len = std::wcslen(path);
    constexpr wchar_t suffix[] = L"\\hotkey.txt";
    if (len + _countof(suffix) > _countof(path)) return;
    std::memcpy(path + len, suffix, sizeof suffix);
    FILE* file = nullptr;
    if (!_wfopen_s(&file, path, L"rb") && file) {
        char text[64]{};
        if (std::fread(text, 1, sizeof(text) - 1, file) < sizeof(text) - 1 && !std::ferror(file))
            shortcut = parse_shortcut(text);
        std::fclose(file);
        if (shortcut < 0) log("invalid hotkey.txt, using Ctrl+Shift+G");
    }
    path[len] = 0;
}

#ifdef GD_BRIDGE_TEST
bool focused = true, test_shortcut, test_bentley;
uint64_t test_time = 100;
bool foreground() { return focused; }
bool shortcut_down() { return test_shortcut; }
bool bentley_busy() { return test_bentley; }
uint64_t now_ms() { return test_time; }
#else
bool foreground() {
    DWORD pid = 0;
    GetWindowThreadProcessId(GetForegroundWindow(), &pid);
    return pid == GetCurrentProcessId();
}
bool shortcut_down() {
    auto down = [](int vk) { return (GetAsyncKeyState(vk) & 0x8000) != 0; };
    if (shortcut >= 0) return shortcut && down(shortcut);
    return down('G') && down(VK_CONTROL) && down(VK_SHIFT);
}
bool bentley_busy() {
    auto mod = GetModuleHandleW(L"Digamma.dll");
    if (!mod) return false;
    using Query = int(WINAPI*)(unsigned, unsigned);
    auto query = reinterpret_cast<Query>(GetProcAddress(mod, "BentleyPhoneV1"));
    return query && query(0, 2) == 1; // Also covers the Back press leaving another app.
}
uint64_t now_ms() { return GetTickCount64(); }
#endif

bool get_ui() {
    if (ui.ctx) return true;
    auto core = GetModuleHandleW(L"vise_core.dll");
    if (!core) return false;
    using Fetch = int(VISE_CALL*)(void*, uint32_t);
    auto fetch = reinterpret_cast<Fetch>(GetProcAddress(core, "vise_core_get_gameui_api"));
    vise_gameui_api_v1 copy{};
    if (!fetch || !fetch(&copy, sizeof copy) || !copy.ctx ||
        copy.version != VISE_GAMEUI_API_VERSION ||
        copy.size < offsetof(vise_gameui_api_v1, phone_overlay_set) + sizeof(copy.phone_overlay_set) ||
        !copy.phone_app_add || !copy.phone_app_poll || !copy.phone_is_open ||
        !copy.picture_rgba || !copy.picture_release || !copy.phone_overlay_set ||
        !copy.phone_screen_state) return false;
    ui = copy;
    return true;
}

void register_tiles() {
    if (!get_ui()) return;
    for (int i = 0; i < tile_count; i++) {
        auto& t = tiles[i];
        if (t.id) continue;
        if (!t.icon) {
            static uint8_t icon[128 * 128 * 4];
            if (!(i ? gd_pc_icon : gd_icon)(icon, sizeof icon)) continue;
            if (ui.picture_rgba(ui.ctx, t.key, 128, 128, icon, sizeof icon, &t.icon) != VISE_OK || !t.icon) {
                t.icon = 0;
                continue;
            }
        }
        uint32_t id = 0;
        auto rc = ui.phone_app_add(ui.ctx, t.key, t.label, t.icon, &id);
        // An app with an id can be registered while waiting for the next fill.
        if ((rc == VISE_OK || rc == VISE_ERR_UNAVAILABLE) && id) {
            t.id = id;
            log(t.label, id);
        }
    }
}

bool occupied(uint32_t self = 0) {
    if (bentley_busy()) return true;
    if (!ui.ctx) return false;
    vise_gameui_phone_state_v1 state{};
    state.size = sizeof state;
    return ui.phone_screen_state(ui.ctx, &state) == VISE_OK && state.native_overlay_busy &&
           state.overlay_token != self;
}

// Script-thread natives. Entity handles take two consecutive VISE slots.
struct Entity {
    uint64_t lo = 0, hi = 0;
    bool ok = false;
    explicit operator bool() const { return lo || hi; }
    bool operator==(Entity e) const { return lo == e.lo && hi == e.hi; }
};
Entity call(uint64_t hash, std::initializer_list<uint64_t> args = {}) {
    vise_native_ctx_v1 c{};
    c.size = sizeof c;
    c.arg_count = static_cast<uint32_t>(args.size());
    std::copy(args.begin(), args.end(), c.args);
    if (api->invoke_native(api->ctx, hash, &c) != VISE_OK) return {};
    return {c.returns[0], c.returns[1], true};
}
uint32_t value(uint64_t hash, std::initializer_list<uint64_t> args = {}) {
    return static_cast<uint32_t>(call(hash, args).lo);
}
Entity handset(Entity ped) {
    const auto model = value(0xC9C4698B309482AEULL, {ped.lo, ped.hi});
    if (model) for (auto hand : {0x562E4C2A72A20A2FULL, 0xECDA45FE2912BC38ULL}) {
        auto obj = call(hand, {ped.lo, ped.hi});
        if (obj && value(0x6DEF2C9A2589560CULL, {obj.lo, obj.hi}) == model) return obj;
    }
    return {};
}

void capture(bool exiting) {
    // One-frame suppression only. Leave a short Back / accept tail on exit.
    constexpr uint32_t menu[] = {0xDD833287,0x308588E6,0x22A3B800,0x156F7119,0xDC264018};
    constexpr uint32_t pause[] = {0xD82E0BD2,0x4A903C11,0x7F8D09B8};
    constexpr uint32_t phone[] = {
        0x911CB09E,0x0DC15ADD,0x6319DB71,0x4403F97F,0xB1DA5574,0x05CA7C52,
        0xAD7FCC5B,0x1AF81D9E,0xA65EBAB4,0x65F9EC5B,0x82A9B758,0xDEB34313,
        0x43DBF61F,0x37933367,0xC7B5340A,0xD596CFB0,0x771D6E13,0x7C0162C0,
        0x4CF871D0,0xD2EE3B1E,0x82196002,0x3ABBE990,0xD25EFDCD,0xD2C28BB4,
        0xBE354011,0xCB4E1798,0x47CD0F3B,0xCEFD9220,0xFEFAB9B4
    };
    constexpr uint32_t gameplay[] = {
        0xD9D0E1C0,0x8FFC75D6,0xDB096B85,0x06052D11,0x07CE1E61,0xF84FA74F,
        0xE30CD707,0xB2F377E8,0x215BD5F2,0x72C288E6,0x9469BE68,0xAC4BD4F1,
        0xB73BCA77,0xF19BE385,0xF6BB7378,0x424BD2D2,0x0F39B3D4,0x972F8D1E,
        0x580C4473,0xCEE12B50,0x63A0D258,0x65D24C98,0xF4330038,0xD7CAFCEF,
        0x4D8FB4C1,0xFDA83190,0xA987235F,0xD2047988,0x5B9FD4E2,0x6E1F639B,
        0xF1E2852C,0x8A81C00C
    };
    auto block = [](uint32_t group, const auto& actions) {
        for (auto action : actions) call(0xF863094301664992ULL, {group, action, 1});
    };
    block(0, menu);
    block(2, menu);
    if (exiting) return;
    block(0, pause);
    block(2, pause);
    block(0, phone);
    block(0, gameplay);
}

// At full zoom the LCD spans the texture width, with transparent bands
// above and below. Only enlarge when the entire cropped area is clear.
bool lcd_only(const uint8_t* frame) {
    const auto centre = height / 2 * width;
    if (!frame[centre * 4 + 3] || !frame[(centre + width - 1) * 4 + 3]) return false;
    for (size_t i = 3; i < sizeof pixels / 4; i += 4)
        if (frame[i] || frame[sizeof pixels * 3 / 4 + i]) return false;
    return true;
}

// The rendering thread only sees an immutable, staged RGBA frame. Do not
// call the emulator, touch the phone or invoke natives on the HUD thread.
struct Hud {
    SRWLOCK lock = SRWLOCK_INIT;
    uint8_t rgba[sizeof pixels]{};
    uint64_t sequence = 0, source = 0;
    std::atomic<bool> visible{};
    std::atomic<uint64_t> last_draw{}, last_callback{};
    uint64_t requested = 0;
    bool fallback = false;
    void hide() {
        visible = false;
        requested = source = 0;
        fallback = false;
    }
    bool present(uint64_t now) {
        if (!hud_id.id || fallback) return false;
        if (!requested) requested = now;
        if (now > std::max(requested, last_draw.load()) + (from_pause ? 3000 : 500)) {
            visible = false;
            fallback = true;
            return false;
        }
        if (generation && source != generation && TryAcquireSRWLockExclusive(&lock)) {
            std::memcpy(rgba, pixels, sizeof rgba);
            source = generation;
            ++sequence;
            ReleaseSRWLockExclusive(&lock);
            visible = true;
        }
        return true;
    }
} hud;

void VISE_CALL draw(void*, const vise_draw_api_v1* d) {
    if (!d || d->size < sizeof(*d) || !d->create_canvas || !d->update_canvas ||
        !d->draw_canvas || !d->destroy_canvas) return;
    hud.last_callback = now_ms();
    static uint32_t canvas = 0;
    static uint64_t shown = 0;
    static bool enlarged = false;
    if (!hud.visible) {
        if (canvas) d->destroy_canvas(d->ctx, canvas);
        canvas = 0;
        shown = 0;
        return;
    }
    if (!canvas) canvas = d->create_canvas(d->ctx, width, height);
    if (!canvas) return;
    if (TryAcquireSRWLockShared(&hud.lock)) {
        if (shown != hud.sequence &&
            d->update_canvas(d->ctx, canvas, hud.rgba, sizeof hud.rgba, width * 4)) {
            enlarged = lcd_only(hud.rgba);
            shown = hud.sequence;
        }
        ReleaseSRWLockShared(&hud.lock);
    }
    const float w = std::min(d->viewport_width, d->viewport_height * (enlarged ? 1.f : 0.5f));
    if (shown && hud.visible && w > 0 &&
        d->draw_canvas(d->ctx, canvas, (d->viewport_width - w) / 2,
                       d->viewport_height / 2 - w, w, w * 2, 1, 1, 1, 1))
        hud.last_draw = now_ms();
}

uint32_t sprite_hash(const char* name) {
    uint32_t h = 0;
    while (*name) { h += *name++; h += h << 10; h ^= h >> 6; }
    h += h << 3; h ^= h >> 11;
    return h + (h << 15);
}

uint32_t float_bits(float v) {
    uint32_t bits;
    std::memcpy(&bits, &v, sizeof bits);
    return bits;
}

struct Screen {
    struct Picture { uint64_t key; uint32_t sprite; };
    Picture ring[4]{};
    uint32_t cursor = 0, target = 0, original = 0, draws = 0;
    uint64_t uploaded = 0, retire_at = 0;
    Entity entity{};
    uint32_t current() const {
        return value(0x05DB53CE80F94EE6ULL, {entity.lo, entity.hi, 0});
    }
    Entity bind(uint32_t id) const {
        return call(0x8322B5196D98C143ULL, {entity.lo, entity.hi, 0, id});
    }
    bool restore() const {
        if (!original || !entity) return true;
        const auto exists = call(0xD1F0E9882BD42914ULL, {entity.lo, entity.hi});
        if (!exists.ok) return false;
        if (!exists.lo) return true;
        const auto id = current();
        if (static_cast<int32_t>(id) <= 0) return false;
        // Never undo a switch made by the title or another phone app.
        if (id != target) return true;
        if (!bind(original).ok) return false;
        const auto after = current();
        return static_cast<int32_t>(after) > 0 && after != target;
    }
    bool detach() {
        if (!restore()) return false;
        entity = {};
        original = draws = 0;
        return true;
    }
    void retire(uint64_t now) {
        // A queued bind can land after closing. Keep the old id and entity
        // through the grace period so we can still put the stock screen back.
        restore();
        draws = 0;
        uploaded = 0;
        retire_at = now + 500;
    }
    void collect(uint64_t now) {
        if (!retire_at) return;
        if (now < retire_at) { restore(); return; }
        if (!detach()) return;
        if (target && !call(0xB349B42239365CDFULL, {target}).ok) return;
        target = 0;
        for (auto& item : ring) if (item.key) {
            ui.picture_release(ui.ctx, item.key);
            item = {};
        }
        retire_at = 0;
    }
    bool upload() {
        retire_at = 0;
        if (uploaded != generation) {
            // Reuse a fixed ring of texture names, keeping recently submitted
            // draws alive and leaving picture slots for other phone apps.
            const auto next = (cursor + 1u) % _countof(ring);
            char name[32];
            std::snprintf(name, sizeof name, "gd_display_%u", static_cast<unsigned>(next));
            uint64_t key = 0;
            if (ui.picture_rgba(ui.ctx, name, width, height, pixels, sizeof pixels, &key) != VISE_OK || !key)
                return false;
            ring[next] = {key, sprite_hash(name)};
            cursor = static_cast<uint32_t>(next);
            uploaded = generation;
        }
        return true;
    }
    // Frame-generation safe mode can suppress DX12 callbacks even though
    // register_hud succeeded. Use the game's HUD draw on the script thread.
    bool native_hud() {
        if (active_mode != hud_mode || !ui.ctx || (retire_at && !detach()) || !upload()) return false;
        RECT area{};
        float aspect = 16.f / 9.f;
        if (GetClientRect(GetForegroundWindow(), &area) && area.right > 0 && area.bottom > 0)
            aspect = static_cast<float>(area.right) / static_cast<float>(area.bottom);
        const auto& image = ring[cursor];
        const bool zoom = lcd_only(pixels);
        const float ratio = zoom ? 1.f : .5f;
        const float w = std::min(1.f, ratio / aspect);
        const float h = std::min(1.f, aspect / ratio);
        call(0x9F47B86CD5A28148ULL, {image.key, image.sprite, float_bits(.5f), float_bits(.5f),
             float_bits(w), float_bits(h), 0, 255, 255, 255, 255, 0,
             float_bits(zoom ? .25f : 0.f), float_bits(1.f), float_bits(zoom ? .75f : 1.f)});
        return true;
    }
    bool put(Entity phone) {
        // On fast reopen the same entity can already have a new stock id.
        if (retire_at || !(phone == entity)) {
            if (!detach()) return false;
            entity = phone;
        }
        if (!target) {
            auto id = value(0x1C97BB4B57671734ULL, {width, height, 28, 0});
            if (static_cast<int32_t>(id) <= 0) return false;
            target = id;
        }
        // A missed upload can reuse the last complete picture for this tick.
        if (!upload() && !uploaded) return false;
        const auto& image = ring[cursor];
        const auto def = call(0x92C93F43E72CA7D7ULL);
        constexpr uint32_t half = 0x3f000000, one = 0x3f800000;
        // Never send a phone sprite to the HUD when SET_TEXT_RENDER_ID fails.
        if (!def.ok || static_cast<uint32_t>(def.lo) == target ||
            !call(0xD72A98A81AAF321EULL, {target}).ok) return false;
        const auto drawn = call(0x9F47B86CD5A28148ULL, {image.key, image.sprite, half, half,
                                 one, one, 0, 255, 255, 255, 255, 0, 0, one, one});
        if (!call(0xD72A98A81AAF321EULL, {def.lo}).ok || !drawn.ok) return false;
        if (++draws < 3) return false;
        auto cur = current();
        if (cur == target) return original != 0;
        if (static_cast<int32_t>(cur) <= 0 || (original && original != cur)) return false;
        original = cur;
        // The update native can be queued without a return value. A later tick
        // will check the live id again. Do not time out a working screen when
        // the frontend keeps restoring its stock id between script ticks.
        return bind(target).ok;
    }
} screen;

void end_pause() {
    if (!from_pause) return;
    api->set_pause_page_active(api->ctx, pause_id, 0);
    api->return_to_pause_entry(api->ctx, pause_id);
    from_pause = false;
}
int32_t VISE_CALL select_pause(void*, vise_handle_t entry) {
    // Script sprites cannot be guaranteed to appear in the pause frontend.
    // Do not take ownership of the menu without a live overlay.
    if (auto last = hud.last_callback.load(); !last || now_ms() > last + 2000) return 0;
    if (api->set_pause_page_active(api->ctx, entry, 1) != VISE_OK) return 0;
    pause_request = true;
    return 1;
}
int32_t VISE_CALL pause_command(void*, vise_handle_t, const vise_pause_command_v1*) {
    // The player reads its own inputs while VISE routes the page to this row.
    return 1;
}

void finish(uint64_t now) {
    hud.hide();
    gd_world(api, 0, 0);
    screen.retire(now);
    if (owner) {
        ui.phone_overlay_set(ui.ctx, owner->id, 0, nullptr);
        owner = nullptr;
    }
    gd_close();
    end_pause();
    log("closed", active_mode);
    active_mode = 0;
    release_controls = now + 200;
}
bool start(Tile* tile, uint64_t now) {
    if (active_mode || occupied()) return false;
    if (tile && ui.phone_overlay_set(ui.ctx, tile->id, 1, tile->label) != VISE_OK) return false;
    const int mode = tile ? tile->mode : hud_mode;
    if (!gd_open(mode)) {
        log("player failed to open", mode);
        return false;
    }
    owner = tile;
    active_mode = mode;
    generation = 0;
    started = now;
    last_phone_frame = now;
    reported_phone = false;
    reported_sony = false;
    hud.hide();
    log("opened", mode);
    return true;
}

void VISE_CALL tick(void*, double) {
    const auto now = now_ms();
    screen.collect(now);
    if (now >= next_registration) {
        register_tiles();
        next_registration = now + 1000;
    }
    const bool focus = foreground(), down = shortcut_down();
    const bool toggle = focus && down && !shortcut_was_down;
    shortcut_was_down = down;
    if (pause_request.exchange(false)) {
        from_pause = true;
        if (!focus || !start(nullptr, now)) end_pause();
    } else if (toggle) {
        if (active_mode) { finish(now); return; }
        if (hud_id.id || ui.ctx) start(nullptr, now);
    }
    for (auto& tile : tiles) if (tile.id) {
        uint32_t id = 0;
        if (ui.phone_app_poll(ui.ctx, tile.id, &id) == VISE_OK && id == tile.id && owner != &tile) {
            if (!focus || !start(&tile, now)) ui.phone_overlay_set(ui.ctx, id, 0, nullptr);
        }
    }
    if (!active_mode) {
        if (focus && now < release_controls) capture(true);
        return;
    }
    if (!focus || !gd_active() || occupied(owner ? owner->id : 0)) { finish(now); return; }
    if (!reported_sony && gd_sony_active()) {
        reported_sony = true;
        log("PlayStation controller reporting over HID", active_mode);
    }
    Entity ped{};
    if (!from_pause) {
        ped = call(0x6471F11FF69D8A77ULL);
        if (!ped || value(0x18AFB44582A4E077ULL, {ped.lo, ped.hi, 0, 0})) {
            finish(now);
            return;
        }
        capture(false);
    }
    if (owner) {
        int32_t open = 0;
        if (ui.phone_is_open(ui.ctx, &open) != VISE_OK || !open ||
            ui.phone_overlay_set(ui.ctx, owner->id, 1, owner->label) != VISE_OK) {
            finish(now);
            return;
        }
    }
    auto next = gd_frame(pixels, sizeof pixels, generation);
    if (next) generation = next;
    if (!generation) {
        if (now - started > 6000) { log("frame timeout"); finish(now); }
        return;
    }
    if (owner) {
        // Tile launches own the physical phone only. A missing prop, pending
        // bind or temporary upload failure must never spawn a second player.
        const auto phone = handset(ped);
        const bool bound = phone && screen.put(phone);
        if (!phone) screen.detach();
        // Drive the model from the verified in-hand object, independently of
        // render-target readback. A missing object resets the pose and camera.
        if (active_mode == phone_mode) gd_world(api, phone.lo, phone.hi);
        if (bound) {
            last_phone_frame = now;
            if (!reported_phone) {
                log("phone screen submitted", static_cast<int>(screen.target));
                reported_phone = true;
            }
        } else if (now - last_phone_frame > 6000) {
            log(phone ? "phone render target timeout" : "phone prop unavailable", active_mode);
            finish(now);
        }
        return;
    }
    if (!hud.present(now) && (from_pause || !screen.native_hud())) {
        log("HUD unavailable");
        finish(now);
    }
}
} // namespace

#define VIEW(s) {s, sizeof(s) - 1}
VISE_PLUGIN_ENTRY(const vise_host_api_v1* host, vise_plugin_info_v1* info) {
    if (!vise_host_compatible(host) || !info || !host->register_tick ||
        !host->unregister_tick || !host->invoke_native) return VISE_ERR_ABI_MISMATCH;
    *info = {sizeof(*info), VISE_ABI_MAJOR, VISE_ABI_MINOR, VIEW("Game DeVIce"),
             VIEW("0.5.1-r11"), VIEW("StrawberryEggRoll / Bentley734")};
    static wchar_t path[32768];
    if (!data_path(path)) return VISE_ERR_INTERNAL;
    api = host;
    tile_count = gd_init(path);
    if (tile_count < 1 || tile_count > 2) { log("initialization failed"); return VISE_ERR_INTERNAL; }
    load_shortcut(path);
    auto rc = host->register_tick(host->ctx, tick, nullptr, &tick_id);
    if (rc != VISE_OK) { gd_shutdown(); return rc; }
    if (host->register_hud && host->unregister_hud &&
        host->register_hud(host->ctx, draw, nullptr, &hud_id) == VISE_OK && hud_id.id) {
        if (host->register_pause_entry && host->unregister_pause_entry &&
            host->set_pause_page_active && host->return_to_pause_entry) {
            vise_pause_entry_desc_v1 desc{};
            desc.size = sizeof desc;
            desc.label = VIEW("Game Boy Color");
            desc.on_select = select_pause;
            desc.on_command = pause_command;
            if (host->register_pause_entry(host->ctx, &desc, &pause_id) != VISE_OK)
                log("pause entry unavailable");
        }
    } else {
        hud_id = {};
        log("VISE overlay unavailable, using native HUD");
    }
    shortcut_was_down = shortcut_down();
    log("initialized 0.5.1-r11", tile_count);
    return VISE_OK;
}
VISE_PLUGIN_SHUTDOWN(const vise_host_api_v1* host) {
    if (tick_id.id) host->unregister_tick(host->ctx, tick_id);
    if (pause_id.id) host->unregister_pause_entry(host->ctx, pause_id);
    hud.hide();
    if (hud_id.id) host->unregister_hud(host->ctx, hud_id);
    // The host can shut down off the script thread. VISE refuses script-only
    // operations there and reclaims the renderer and picture pool on exit.
    gd_world(host, 0, 0);
    screen.retire(0);
    if (owner) {
        ui.phone_overlay_set(ui.ctx, owner->id, 0, nullptr);
    }
    if (active_mode) gd_close();
    screen.collect(UINT64_MAX);
    for (auto& tile : tiles) {
        if (tile.id && ui.phone_app_remove) ui.phone_app_remove(ui.ctx, tile.id);
        if (tile.icon) ui.picture_release(ui.ctx, tile.icon);
        tile.id = 0;
        tile.icon = 0;
    }
    gd_shutdown();
    tick_id = hud_id = pause_id = {};
    active_mode = 0;
    owner = nullptr;
    from_pause = false;
    pause_request = false;
    hud.last_callback = hud.last_draw = 0;
    ui = {};
    next_registration = release_controls = 0;
}
