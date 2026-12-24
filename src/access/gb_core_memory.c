/* gb_core.c with a way to its machine's memory, for the save editor, to the cartridge's clock and to the link
 * port; compiled in its place. */
#include "gb_core.c"
#include "binjgb_port.h"

uint8_t *digamma_binjgb_work_ram(Emulator *e, size_t *size);
uint8_t *digamma_binjgb_cartridge_ram(Emulator *e, size_t *size);
const uint8_t *digamma_binjgb_state_ram(const void *state, size_t *size);
int digamma_binjgb_clock(Emulator *e);
void digamma_binjgb_port_plug(Emulator *e, int in);
struct digamma_port digamma_binjgb_port(Emulator *e);
void digamma_binjgb_port_end(Emulator *e, uint8_t in);
size_t digamma_binjgb_shot_size(void);
void digamma_binjgb_shoot(const Emulator *e, void *shot);
void digamma_binjgb_back(Emulator *e, const void *shot);
void digamma_binjgb_rehearse(Emulator *e, int on);

/* The loaded Game Boy cartridge's work RAM and cartridge RAM; 0 when there is none. */
int digamma_gb_memory(uint8_t **work, size_t *work_size, uint8_t **cartridge, size_t *cartridge_size)
{
    if (!core)
        return 0;
    *work = digamma_binjgb_work_ram(core, work_size);
    *cartridge = digamma_binjgb_cartridge_ram(core, cartridge_size);
    return 1;
}

/* The battery-kept RAM of the loaded cartridge as it was when this state of it was written; NULL when it has none. The core
 * leaves it out when it goes back to a state. */
const uint8_t *digamma_gb_state_ram(const void *state, size_t size, size_t *ram_size)
{
    if (!core || size != gb_core_state_size() || !emulator_has_battery_ram(core))
        return NULL;
    const uint8_t *ram = digamma_binjgb_state_ram(state, ram_size);
    size_t now;
    digamma_binjgb_cartridge_ram(core, &now);
    return *ram_size == now ? ram : NULL;
}

/* Cartridge RAM was changed from outside: it has to reach the disk. */
void digamma_gb_touched(void)
{
    battery_dirty = 1;
}

/* Gives the loaded cartridge a clock that keeps real time; 0 when it has no clock (or there is none). */
int digamma_gb_clock(void)
{
    return core ? digamma_binjgb_clock(core) : 0;
}

/* The machine as it is at this moment, its cartridge RAM too, to come back to it. */
struct frame_shot {
    Ticks deadline;
    int battery_dirty;
};

size_t digamma_gb_shot_size(void)
{
    return sizeof(struct frame_shot) + digamma_binjgb_shot_size();
}

void digamma_gb_shoot(void *shot)
{
    struct frame_shot *frame = shot;
    *frame = (struct frame_shot){deadline, battery_dirty};
    digamma_binjgb_shoot(core, frame + 1);
}

void digamma_gb_back(const void *shot)
{
    const struct frame_shot *frame = shot;
    deadline = frame->deadline;
    battery_dirty = frame->battery_dirty;
    digamma_binjgb_back(core, frame + 1);
}

/* The sound of another course of the game, one that is only to be heard: how far its own is. */
static struct {
    uint32_t freq_counter, divisor;
    int32_t dc[2];
} aside;

static void leave_aside(const AudioBuffer *audio)
{
    aside.freq_counter = audio->freq_counter;
    aside.divisor = audio->divisor;
    memcpy(aside.dc, audio_dc, sizeof audio_dc);
}

/* Its sound begins where the machine's is now. */
void digamma_gb_aside(void)
{
    drain_audio();
    leave_aside(emulator_get_audio_buffer(core));
}

/* Until this is off again, nothing of what the machine does is seen. Nor heard, or (`aloud`) it is the other course of the game that is
 * heard. */
void digamma_gb_rehearse(int on, int aloud)
{
    static digamma_audio_sink sink;
    static AudioBuffer sound;
    static int32_t dc[2];
    AudioBuffer *audio = emulator_get_audio_buffer(core);
    digamma_binjgb_rehearse(core, on);
    if (on) {
        drain_audio();
        sound = *audio;
        memcpy(dc, audio_dc, sizeof dc);
        sink = audio_sink;
        if (aloud) {
            audio->freq_counter = aside.freq_counter;
            audio->divisor = aside.divisor;
            memcpy(audio_dc, aside.dc, sizeof audio_dc);
        } else {
            audio_sink = NULL;
        }
    } else {
        if (aloud)
            leave_aside(audio);
        *audio = sound;
        memcpy(audio_dc, dc, sizeof dc);
        audio_sink = sink;
    }
}

/* Puts the cable into the loaded Game Boy's link port, or takes it out. */
void digamma_gb_port_plug(int in)
{
    if (core)
        digamma_binjgb_port_plug(core, in);
}

struct digamma_port digamma_gb_port(void)
{
    return core ? digamma_binjgb_port(core) : (struct digamma_port){0};
}

void digamma_gb_port_end(uint8_t in)
{
    if (core)
        digamma_binjgb_port_end(core, in);
}

/* A frame in steps, for a Game Boy with the cable in: `begin` = a new one, with these keys. It stops at `until` (as
 * digamma_gb_port tells the time) and after each write to the port's control. 1 = the frame is over. */
int digamma_gb_port_run(uint8_t keys, int begin, int64_t until)
{
    if (!core)
        return 1;
    if (begin) {
        JoypadButtons buttons = {
            .right = (keys & GB_CORE_RIGHT) != 0,
            .left = (keys & GB_CORE_LEFT) != 0,
            .up = (keys & GB_CORE_UP) != 0,
            .down = (keys & GB_CORE_DOWN) != 0,
            .A = (keys & GB_CORE_A) != 0,
            .B = (keys & GB_CORE_B) != 0,
            .select = (keys & GB_CORE_SELECT) != 0,
            .start = (keys & GB_CORE_START) != 0,
        };
        emulator_set_joypad_buttons(core, &buttons);
        Ticks now = emulator_get_ticks(core);
        if (deadline + PPU_FRAME_TICKS <= now)
            deadline = now;
        deadline += PPU_FRAME_TICKS;
    }
    Ticks stop = until < 0 ? 0 : (Ticks)until < deadline ? (Ticks)until : deadline;
    while (emulator_get_ticks(core) < stop) {
        EmulatorEvent event = emulator_run_until(core, stop);
        if (event & EMULATOR_EVENT_AUDIO_BUFFER_FULL)
            drain_audio();
        if (event & (EMULATOR_EVENT_INVALID_OPCODE | EMULATOR_EVENT_BREAKPOINT)) {
            deadline = emulator_get_ticks(core);
            break;
        }
        if ((unsigned)event & DIGAMMA_PORT_EVENT)
            break;
    }
    if (emulator_was_ext_ram_updated(core))
        battery_dirty = 1;
    if (emulator_get_ticks(core) < deadline)
        return 0;
    drain_audio();
    return 1;
}
