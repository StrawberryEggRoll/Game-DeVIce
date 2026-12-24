/* The Game Boy's link port, as the cable sees it. */
#ifndef BINJGB_PORT_H
#define BINJGB_PORT_H

#include <stdint.h>

enum {
    DIGAMMA_PORT_IDLE,     /* nothing */
    DIGAMMA_PORT_LISTENS,  /* it waits for the other Game Boy's clock */
    DIGAMMA_PORT_SENDS,    /* it sends a byte at its own clock */
    /* Among the core's own events: the run stopped because the game wrote to the port's control. */
    DIGAMMA_PORT_EVENT = 0x100,
};

struct digamma_port {
    int64_t now;      /* how long the machine has run, in ticks (4194304 a second) */
    uint32_t byte;    /* how long a byte takes at the speed it runs at */
    uint8_t out;      /* what it would send */
    uint8_t doing;
    uint8_t written;  /* the game has written to the port's control since this was last asked */
};

#endif
