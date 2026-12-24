/* gb_core.c with a way to its machine's memory, for the save editor, and to the cartridge's clock; compiled
 * in its place. */
#ifdef _WIN32
#include "windows_paths.h"
/* binjgb uses these Windows header macros as enum constants. */
#undef FALSE
#undef TRUE
#undef ERROR
#endif
#include "gb_core.c"

uint8_t *digamma_binjgb_work_ram(Emulator *e, size_t *size);
uint8_t *digamma_binjgb_cartridge_ram(Emulator *e, size_t *size);
int digamma_binjgb_clock(Emulator *e);

/* The loaded Game Boy cartridge's work RAM and cartridge RAM; 0 when there is none. */
int digamma_gb_memory(uint8_t **work, size_t *work_size, uint8_t **cartridge, size_t *cartridge_size)
{
    if (!core)
        return 0;
    *work = digamma_binjgb_work_ram(core, work_size);
    *cartridge = digamma_binjgb_cartridge_ram(core, cartridge_size);
    return 1;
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
