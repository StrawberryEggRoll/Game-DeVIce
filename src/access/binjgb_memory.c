/* The Game Boy core together with a way into its memory, for the save editor, a cartridge clock that
 * keeps real time, and a link port that a cable can be plugged into. The core's own file is included as it
 * is; the build compiles this one in its place, because the machine's layout is private to it. */
#include "binjgb_port.h"

/* The core names what it does through HOOK, for a debugger. Only the writes to its registers are of use
 * here; all the other names stay empty. */
#define PORT_SECOND(a, b, ...) b
#define PORT_PICK(...) PORT_SECOND(__VA_ARGS__)
#define PORT_NOTHING(...)
#define PORT_WRITTEN(addr, name, value) port_written(e, addr)
#define PORT_HOOK_write_io_asb ~, PORT_WRITTEN
#define HOOK(name, ...) PORT_PICK(PORT_HOOK_##name, PORT_NOTHING, ~)(__VA_ARGS__)
#define HOOK0(name)

struct Emulator;
static void port_written(struct Emulator *e, unsigned addr);

#include "vendor/binjgb/emulator.c"

#include <time.h>

uint8_t *digamma_binjgb_work_ram(Emulator *e, size_t *size)
{
    *size = sizeof e->state.wram.data;
    return e->state.wram.data;
}

uint8_t *digamma_binjgb_cartridge_ram(Emulator *e, size_t *size)
{
    *size = e->state.ext_ram.size;
    return e->state.ext_ram.data;
}

/* The cartridge RAM as it was when this state was written. */
const uint8_t *digamma_binjgb_state_ram(const void *state, size_t *size)
{
    const EmulatorState *then = state;
    *size = then->ext_ram.size;
    return then->ext_ram.data;
}

/* The clock on an MBC3 cartridge. The core works it out from how long the machine has run, so it stands
 * still while the Game Boy is put away, races in fast forward and starts over with a restart; it also
 * answers the ninth bit of the day count with the first one. This one goes on like the battery-driven
 * clock it stands for. All times are in seconds. */
static struct {
    int64_t since;   /* when the count was 0, in real time */
    int64_t halted;  /* the count while the game has the clock stopped, else -1 */
    int64_t at;      /* the last time the game took a reading (the core's tick, real time, count) */
    int64_t count;
    Ticks latch;
} rtc;

enum { RTC_SECONDS = 8, RTC_MINUTES, RTC_HOURS, RTC_DAYS, RTC_FLAGS, RTC_DAY = 24 * 60 * 60 };

/* Is it the clock that the game looks at? Then its reading is there. */
static int rtc_chosen(Emulator *e)
{
    const Mbc3 *mbc3 = &MMAP_STATE.mbc3;
    if (!MMAP_STATE.ext_ram_enabled || !mbc3->latched || mbc3->rtc_reg < RTC_SECONDS || mbc3->rtc_reg > RTC_FLAGS)
        return 0;
    if (rtc.latch != mbc3->latch_ticks) {
        rtc.latch = mbc3->latch_ticks;
        rtc.at = time(NULL);
        rtc.count = rtc.halted >= 0 ? rtc.halted : rtc.at > rtc.since ? rtc.at - rtc.since : 0;
    }
    return 1;
}

static u8 rtc_read(Emulator *e, MaskedAddress addr)
{
    if (!rtc_chosen(e))
        return mbc3_read_ext_ram(e, addr);
    int64_t day = rtc.count / RTC_DAY;
    switch (MMAP_STATE.mbc3.rtc_reg) {
    case RTC_SECONDS: return rtc.count % 60;
    case RTC_MINUTES: return rtc.count / 60 % 60;
    case RTC_HOURS: return rtc.count / 3600 % 24;
    case RTC_DAYS: return day & 0xff;
    default: return (day >> 8 & 1) | (rtc.halted >= 0) << 6 | (day >= 512) << 7;
    }
}

static void rtc_write(Emulator *e, MaskedAddress addr, u8 value)
{
    if (!rtc_chosen(e)) {
        mbc3_write_ext_ram(e, addr, value);
        return;
    }
    int64_t day = rtc.count / RTC_DAY, over = day >= 512, halt = rtc.halted >= 0;
    int64_t hours = rtc.count / 3600 % 24, minutes = rtc.count / 60 % 60, seconds = rtc.count % 60;
    day %= 512;
    switch (MMAP_STATE.mbc3.rtc_reg) {
    case RTC_SECONDS: seconds = value % 60; break;
    case RTC_MINUTES: minutes = value % 60; break;
    case RTC_HOURS: hours = value % 24; break;
    case RTC_DAYS: day = (day & 0x100) | value; break;
    default:
        day = (day & 0xff) | (value & 1) << 8;
        halt = value >> 6 & 1;
        over = value >> 7;
    }
    rtc.count = (((over * 512 + day) * 24 + hours) * 60 + minutes) * 60 + seconds;
    rtc.since = rtc.at - rtc.count;
    rtc.halted = halt ? rtc.count : -1;
}

/* Puts this clock into the cartridge, standing where the core's own one stands; 0 = the cartridge has none. */
int digamma_binjgb_clock(Emulator *e)
{
    if (e->memory_map.read_ext_ram != mbc3_read_ext_ram)
        return 0;
    const Mbc3 *mbc3 = &MMAP_STATE.mbc3;
    int64_t count = (mbc3->offset_ticks + (mbc3->rtc_halt ? 0 : TICKS)) / CPU_TICKS_PER_SECOND;
    rtc.since = time(NULL) - count;
    rtc.halted = mbc3->rtc_halt ? count : -1;
    rtc.latch = ~(Ticks)0;
    e->memory_map.read_ext_ram = rtc_read;
    e->memory_map.write_ext_ram = rtc_write;
    return 1;
}

void digamma_gb_clock_read(int64_t *since, int64_t *halted)
{
    *since = rtc.since;
    *halted = rtc.halted;
}

void digamma_gb_clock_set(int64_t since, int64_t halted)
{
    rtc.since = since;
    rtc.halted = halted;
    rtc.latch = ~(Ticks)0;
}

/* ---- the link port
 *
 * Without a cable the core plays the empty port itself: a byte sent at the Game Boy's own clock comes back as
 * FF, and one that waits for another Game Boy's clock waits for ever. With the cable in, the port's clock
 * stands still here and a byte ends when it is told to, so it can take as long as the other side needs. */

static struct {
    int in;       /* the cable is in */
    int written;  /* the game has set the port going, or stopped it, since it was last looked at */
} port;

static void port_written(Emulator *e, unsigned addr)
{
    if (port.in && addr == IO_SC_ADDR) {
        port.written = 1;
        /* The run ends after this instruction. */
        e->state.event |= DIGAMMA_PORT_EVENT;
    }
}

static void port_stand_still(Emulator *e)
{
    /* The core moves the port on from here to now, and here is always still to come. */
    SERIAL.sync_ticks = TICKS + ((Ticks)1 << 60);
    SERIAL.next_intr_ticks = INVALID_TICKS;
    calculate_next_intr(e);
}

void digamma_binjgb_port_plug(Emulator *e, int in)
{
    port.in = in;
    port.written = in;
    if (in) {
        port_stand_still(e);
        return;
    }
    SERIAL.sync_ticks = TICKS;
    SERIAL.tick_count = 0;
    SERIAL.transferred_bits = 0;
    calculate_next_serial_intr(e);
}

struct digamma_port digamma_binjgb_port(Emulator *e)
{
    struct digamma_port now = {
        .now = (int64_t)TICKS,
        .byte = SERIAL_TICKS * (CPU_SPEED.speed == SPEED_NORMAL ? 8 : 4),
        .out = SERIAL.sb,
        .doing = !SERIAL.transferring ? DIGAMMA_PORT_IDLE :
                 SERIAL.clock == SERIAL_CLOCK_INTERNAL ? DIGAMMA_PORT_SENDS : DIGAMMA_PORT_LISTENS,
        .written = (uint8_t)port.written,
    };
    if (port.written)
        port_stand_still(e);
    port.written = 0;
    return now;
}

/* The byte that was on its way is over: `in` came for the one that was in the port. */
void digamma_binjgb_port_end(Emulator *e, uint8_t in)
{
    SERIAL.sb = in;
    SERIAL.transferring = 0;
    SERIAL.transferred_bits = 0;
    SERIAL.tick_count = 0;
    INTR.new_if |= IF_SERIAL;
}

/* Everything that makes the machine what it is at this moment, to come back to it. */
struct machine {
    EmulatorState state;
    PaletteRGBA pal[PALETTE_TYPE_COUNT], sgb_pal[4];
    __typeof__(rtc) clock;
    int written;
};

size_t digamma_binjgb_shot_size(void)
{
    return sizeof(struct machine);
}

void digamma_binjgb_shoot(const Emulator *e, void *to)
{
    struct machine *shot = to;
    shot->state = e->state;
    memcpy(shot->pal, e->pal, sizeof shot->pal);
    memcpy(shot->sgb_pal, e->sgb_pal, sizeof shot->sgb_pal);
    shot->clock = rtc;
    shot->written = port.written;
}

void digamma_binjgb_back(Emulator *e, const void *to)
{
    const struct machine *shot = to;
    e->state = shot->state;
    memcpy(e->pal, shot->pal, sizeof shot->pal);
    memcpy(e->sgb_pal, shot->sgb_pal, sizeof shot->sgb_pal);
    rtc = shot->clock;
    port.written = shot->written;
}

/* What the machine does until this is off again nobody sees: the picture stays. */
void digamma_binjgb_rehearse(Emulator *e, int on)
{
    static FrameBuffer picture;
    static SgbFrameBuffer border;
    memcpy(on ? &picture : &e->frame_buffer, on ? &e->frame_buffer : &picture, sizeof picture);
    memcpy(on ? &border : &e->sgb_frame_buffer, on ? &e->sgb_frame_buffer : &border, sizeof border);
}
