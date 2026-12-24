// SPDX-License-Identifier: GPL-3.0-only
// Build from the project root with MSVC /std:c++17 /MD /Iwindows\sdk.
#define GD_BRIDGE_TEST
#include "bridge.cpp"
#include <cassert>
#include <set>
#include <string>

namespace {
vise_tick_fn script;
vise_hud_fn render;
vise_pause_entry_desc_v1 pause_row;
int requested_tiles = 2, running, initialized, shutdown_count, closed;
int icons, uploads, allocated, deallocated, native_draws, canvas_draws, canvas_updates;
int removed, released, back_returns, pause_blocked, world_ticks, resets;
uint32_t selected, overlay, display = 42;
uint32_t destination = 1, pending_bind;
int hud_sprites;
bool dead, prop = true, home = true, pause_active, load_fails, no_picture_slots;
bool defer_bind, reject_target, fail_sprite, silent_bind;
uint64_t frame_number = 1;
std::set<std::string> keys;

void step(uint64_t ms = 16) {
    if (pending_bind) { display = pending_bind; pending_bind = 0; }
    test_time += ms;
    script(nullptr, ms / 1000.);
    assert(destination == 1);
    if (running == 1 || running == 3) assert(!hud.visible && !hud.fallback);
}
vise_status_t native(void*, uint64_t hash, vise_native_ctx_v1* c) {
    assert(c->size == sizeof(*c));
    switch (hash) {
    case 0x6471F11FF69D8A77ULL: c->returns[0] = 12; c->returns[1] = 13; break;
    case 0x18AFB44582A4E077ULL:
        assert(c->arg_count == 4 && c->args[0] == 12 && c->args[1] == 13);
        c->returns[0] = dead;
        break;
    case 0xC9C4698B309482AEULL: c->returns[0] = 19; break;
    case 0x562E4C2A72A20A2FULL: break; // Deliberately use the left hand.
    case 0xECDA45FE2912BC38ULL:
        if (prop) { c->returns[0] = 21; c->returns[1] = 22; }
        break;
    case 0x6DEF2C9A2589560CULL: c->returns[0] = 19; break;
    case 0xD1F0E9882BD42914ULL: c->returns[0] = 1; break;
    case 0x1C97BB4B57671734ULL:
        assert(c->args[0] == 512 && c->args[1] == 1024 && c->args[2] == 28);
        ++allocated; c->returns[0] = 44; break;
    case 0xB349B42239365CDFULL:
        assert(c->args[0] == 44 && display != 44);
        ++deallocated; break;
    case 0x05DB53CE80F94EE6ULL:
        assert(c->args[0] == 21 && c->args[1] == 22);
        c->returns[0] = display; break;
    case 0x8322B5196D98C143ULL:
        assert(c->args[0] == 21 && c->args[1] == 22 && c->args[2] == 0);
        if (defer_bind && c->args[3] == 44) {
            pending_bind = 44;
            c->returns[0] = silent_bind ? 0 : 1;
            break;
        }
        display = static_cast<uint32_t>(c->args[3]); break;
    case 0x92C93F43E72CA7D7ULL: c->returns[0] = 1; break;
    case 0xD72A98A81AAF321EULL:
        assert(c->args[0] == 1 || c->args[0] == 44);
        if (reject_target && c->args[0] == 44) return VISE_ERR_UNAVAILABLE;
        destination = static_cast<uint32_t>(c->args[0]);
        break;
    case 0x9F47B86CD5A28148ULL:
        assert(c->arg_count == 15 && c->args[0] == c->args[1] + 1000);
        if (destination == 1) { assert(running == 2); ++hud_sprites; }
        else assert((running == 1 || running == 3) && prop);
        if (fail_sprite) return VISE_ERR_UNAVAILABLE;
        ++native_draws; break;
    case 0xF863094301664992ULL:
        assert(c->arg_count == 3 && c->args[2] == 1);
        if (c->args[1] == 0xD82E0BD2 || c->args[1] == 0x4A903C11) ++pause_blocked;
        break;
    default: assert(false);
    }
    return VISE_OK;
}
vise_host_api_v1 fake_host() {
    vise_host_api_v1 h{};
    h.size = sizeof(h);
    h.abi_major = VISE_ABI_MAJOR;
    h.abi_minor = VISE_ABI_MINOR;
    h.invoke_native = native;
    h.register_tick = [](void*, vise_tick_fn fn, void*, vise_handle_t* handle) {
        script = fn; handle->id = 1; return VISE_OK;
    };
    h.register_hud = [](void*, vise_hud_fn fn, void*, vise_handle_t* handle) {
        render = fn; handle->id = 2; return VISE_OK;
    };
    h.register_pause_entry = [](void*, const vise_pause_entry_desc_v1* d, vise_handle_t* handle) {
        assert(d->flags == 0 && d->size == sizeof *d);
        pause_row = *d; handle->id = 3; return VISE_OK;
    };
    h.set_pause_page_active = [](void*, vise_handle_t entry, int32_t enabled) {
        assert(entry.id == 3); pause_active = enabled != 0; return VISE_OK;
    };
    h.return_to_pause_entry = [](void*, vise_handle_t) {
        assert(!pause_active); ++back_returns; return VISE_OK;
    };
    h.unregister_tick = h.unregister_hud = h.unregister_pause_entry =
        [](void*, vise_handle_t) { return VISE_OK; };
    return h;
}
void fake_ui() {
    ui.ctx = &ui;
    ui.phone_is_open = [](void*, int32_t* opened) { *opened = home; return VISE_OK; };
    ui.phone_screen_state = [](void*, vise_gameui_phone_state_v1* state) {
        assert(state->size == sizeof(*state));
        state->native_overlay_busy = overlay != 0;
        state->overlay_token = overlay; return VISE_OK;
    };
    ui.phone_overlay_set = [](void*, uint32_t token, int32_t enabled, const char*) {
        if (enabled) {
            assert(home && (!overlay || overlay == token));
            overlay = token;
        } else if (token == overlay) overlay = 0;
        return VISE_OK;
    };
    ui.picture_rgba = [](void*, const char* name, uint32_t w, uint32_t h,
                         const uint8_t* rgba, size_t n, uint64_t* key) {
        assert(n == size_t(w) * h * 4);
        if (w == 128) {
            assert(h == 128 && rgba[0] == (!std::strcmp(name, "gd_bills_pc") ? 6 : 7));
            ++icons;
        } else {
            assert(w == 512 && h == 1024 && rgba[0] == 255 && rgba[2] == 32);
            assert(!std::strncmp(name, "gd_display_", 11));
            if (no_picture_slots) return VISE_ERR_OUT_OF_MEMORY;
            keys.insert(name);
            ++uploads;
        }
        *key = uint64_t(sprite_hash(name)) + 1000;
        return VISE_OK;
    };
    ui.picture_release = [](void*, uint64_t) { ++released; return VISE_OK; };
    ui.phone_app_add = [](void*, const char*, const char* label, uint64_t key, uint32_t* id) {
        assert(key);
        if (!std::strcmp(label, "Game Boy Color")) *id = 100;
        else { assert(!std::strcmp(label, "Bill's PC")); *id = 101; }
        return VISE_ERR_UNAVAILABLE; // Pending home fill with id assigned.
    };
    ui.phone_app_remove = [](void*, uint32_t) { ++removed; return VISE_OK; };
    ui.phone_app_poll = [](void*, uint32_t id, uint32_t* out) {
        if (selected == id) { *out = id; selected = 0; }
        return VISE_OK;
    };
}
vise_draw_api_v1 fake_draw() {
    vise_draw_api_v1 d{};
    d.size = sizeof d;
    d.viewport_width = 1920; d.viewport_height = 1080;
    d.create_canvas = [](void*, uint32_t w, uint32_t h) {
        assert(w == 512 && h == 1024); return 5u;
    };
    d.update_canvas = [](void*, uint32_t id, const uint8_t* rgba, size_t n, uint32_t stride) {
        assert(id == 5 && n == sizeof pixels && stride == 2048);
        assert(rgba[0] == 255 && rgba[2] == 32);
        ++canvas_updates; return 1;
    };
    d.draw_canvas = [](void*, uint32_t id, float x, float y, float w, float h,
                       float, float, float, float) {
        assert(id == 5 && w == 540 && h == 1080 && x == 690 && y == 0);
        ++canvas_draws; return 1;
    };
    d.destroy_canvas = [](void*, uint32_t id) { assert(id == 5); };
    return d;
}
} // namespace

extern "C" int gd_init(const wchar_t* path) {
    assert(std::wcsstr(path, L"\\mods\\GameDevice"));
    ++initialized;
    return requested_tiles;
}
extern "C" void gd_shutdown() { ++shutdown_count; }
extern "C" int gd_open(int mode) {
    if (load_fails) return 0;
    assert(!running); running = mode; return 1;
}
extern "C" void gd_close() { running = 0; ++closed; }
extern "C" int gd_active() { return running != 0; }
extern "C" int gd_sony_active() { return running == 1; }
extern "C" uint64_t gd_frame(unsigned char* rgba, size_t n, uint64_t last) {
    assert(n == 512 * 1024 * 4);
    if (last == frame_number) return 0;
    rgba[0] = 255; rgba[2] = 32; return frame_number;
}
extern "C" int gd_icon(unsigned char* rgba, size_t n) {
    assert(n == 128 * 128 * 4); rgba[0] = 7; return 1;
}
extern "C" int gd_pc_icon(unsigned char* rgba, size_t n) {
    assert(n == 128 * 128 * 4); rgba[0] = 6; return 1;
}
extern "C" void gd_world(const vise_host_api_v1* host, uint64_t lo, uint64_t hi) {
    assert(host == api);
    if (lo || hi) {
        assert(lo == 21 && hi == 22 && prop && running == 1);
        ++world_ticks;
    } else ++resets;
}

int main() {
    assert(parse_shortcut("0x75\r\n") == VK_F6);
    assert(parse_shortcut("117") == VK_F6);
    assert(parse_shortcut("\xef\xbb\xbf 0") == 0);
    assert(parse_shortcut("0x100") == -1 && parse_shortcut("oops") == -1);
    pixels[(512 * 512) * 4 + 3] = pixels[(512 * 512 + 511) * 4 + 3] = 255;
    assert(lcd_only(pixels));
    pixels[3] = 1; assert(!lcd_only(pixels));
    std::memset(pixels, 0, sizeof pixels);
    auto host = fake_host();
    auto d = fake_draw();
    vise_plugin_info_v1 info{};
    host.abi_minor--;
    assert(vise_plugin_init(&host, &info) == VISE_ERR_ABI_MISMATCH && !initialized);
    host.abi_minor++;
    assert(vise_plugin_init(&host, &info) == VISE_OK && initialized == 1);
    fake_ui(); step(); step(1100);
    assert(icons == 2 && !running && !pause_blocked);
    test_bentley = true; selected = 100; step(); assert(!running && !overlay);
    test_bentley = false; overlay = 77; selected = 101; step(); assert(!running && overlay == 77);
    overlay = 0; load_fails = true; selected = 100; step(); assert(!running && !overlay);
    load_fails = false; selected = 100; step(); step(); step();
    assert(running == 1 && overlay == 100 && display == 44 && world_ticks == 3);
    assert(uploads == 1 && native_draws == 3 && pause_blocked == 12);
    for (int i = 0; i < 11; ++i) { ++frame_number; step(); }
    assert(keys.size() == 4 && uploads == 12);
    test_shortcut = true; step();
    assert(!running && !overlay && display == 42 && !deallocated);
    step(); assert(!running); // Held key does not relaunch.
    test_shortcut = false; step(501); assert(deallocated == 1 && released == 4);
    const auto previous = world_ticks;
    selected = 101; step(); step(); step();
    assert(running == 3 && overlay == 101 && display == 44 && world_ticks == previous);
    home = false; step(); assert(!running && display == 42);
    test_shortcut = true; step(); render(nullptr, &d); render(nullptr, &d);
    assert(running == 2 && !overlay && canvas_draws == 2 && canvas_updates == 1);
    test_shortcut = false; focused = false; step(); render(nullptr, &d);
    assert(!running && canvas_draws == 2);
    focused = true; home = true; selected = 100; prop = false; step(); step(350);
    render(nullptr, &d); step(600); render(nullptr, &d);
    assert(canvas_draws == 2 && !hud_sprites && running == 1);
    dead = true; step(); assert(!running && !overlay);
    assert(pause_row.on_select(nullptr, pause_id)); step();
    assert(pause_active && running == 2 && pause_row.on_command(nullptr, pause_id, nullptr));
    render(nullptr, &d); assert(canvas_draws == 3);
    running = 0; step(); assert(!pause_active && back_returns == 1);
    const auto before_wait = world_ticks;
    dead = false; prop = true; selected = 100; no_picture_slots = true; step(); step(310);
    render(nullptr, &d); step(600); render(nullptr, &d);
    assert(canvas_draws == 3 && running == 1 && world_ticks == before_wait + 3);
    no_picture_slots = false; reject_target = true;
    const auto before_reject = native_draws;
    step(600); reject_target = false; fail_sprite = true; step(600); fail_sprite = false;
    assert(native_draws == before_reject && world_ticks == before_wait + 5);
    // The title may acknowledge a bind and leave its previous id visible
    // until the following script tick. Neither type of HUD draw is allowed.
    defer_bind = true;
    step(); step(); step();
    render(nullptr, &d);
    assert(pending_bind == 44 && display == 42 && reported_phone);
    assert(world_ticks == before_wait + 8 && canvas_draws == 3 && !hud_sprites);
    step(); assert(display == 44 && !pending_bind);
    // A working render target can be reset to stock by the frontend on
    // each tick, with no immediate result from the update native.
    silent_bind = true;
    for (int i = 0; i < 8; ++i) {
        pending_bind = 0; display = 42; step(1000);
        assert(running == 1 && pending_bind == 44 && !hud_sprites);
    }
    silent_bind = false;
    // A transient upload failure must keep both the last picture and pose.
    const auto before_miss = native_draws;
    ++frame_number; no_picture_slots = true; step(600); render(nullptr, &d);
    assert(native_draws == before_miss + 1 && world_ticks == before_wait + 18);
    assert(!hud_sprites && canvas_draws == 3 && display == 44);
    no_picture_slots = defer_bind = false;
    display = 90; overlay = 500; step(); assert(!running && display == 90 && overlay == 500);
    overlay = 0; step(501); assert(allocated == deallocated);
    test_shortcut = true; step();
    const auto before_native = native_draws;
    test_shortcut = false; step(510);
    assert(native_draws == before_native + 1 && !hud.visible && running == 2 && hud_sprites == 1);
    test_shortcut = true; step(); test_shortcut = false; step();
    assert(!running);
    // A missing handset eventually releases player input. It never draws
    // the tile on either the native HUD or the VISE canvas.
    prop = false; selected = 100; step(); step(6010); render(nullptr, &d);
    assert(!running && !overlay && canvas_draws == 3 && hud_sprites == 1);
    prop = true;
    vise_plugin_shutdown(&host);
    assert(removed == 2 && shutdown_count == 1 && resets > 0 && closed == 8);
    requested_tiles = 1;
    assert(vise_plugin_init(&host, &info) == VISE_OK);
    fake_ui(); step(); assert(icons == 3 && tiles[1].id == 0);
    // Close before a queued bind lands. The following tick must restore it.
    defer_bind = true; selected = 100; step(); step(); step();
    assert(display == 90 && pending_bind == 44);
    finish(test_time); step(); assert(display == 90 && !pending_bind);
    // The engine can assign a new stock screen on quick reopen.
    defer_bind = false; display = 92;
    selected = 100; step(); step(); step(); assert(display == 44);
    vise_plugin_shutdown(&host);
    assert(!running && display == 92 && !overlay && allocated == deallocated);
    assert(removed == 3 && shutdown_count == 2);
    std::puts("PASS: VISE ABI, phone-only tiles, delayed binds, model ticks, failed uploads, HUD, pause, restore and shutdown.");
}
