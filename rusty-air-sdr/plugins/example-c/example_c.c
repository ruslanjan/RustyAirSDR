/* SPDX-License-Identifier: GPL-3.0-or-later */
/* Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors */

/* The example plugin in C (rusty-air-sdr/docs/PLUGINS.md): a mode that reports when a carrier comes on. */
#include "rusty_air_sdr_plugin.h"

static unsigned char heap[1 << 16];
static size_t used;

int32_t rusty_air_sdr_abi(void) { return RUSTYAIRSDR_PLUGIN_ABI; }

void* rusty_air_sdr_alloc(size_t size) {
    size = (size + 7) & ~(size_t)7;
    if (used + size > sizeof heap) return 0;
    void* p = heap + used;
    used += size;
    return p;
}

/* The mean power at which a carrier is there. The samples have full scale 1.0, so 1.0 is 0 dBFS and 0.001 is -30 dBFS. */
static const double threshold = 0.001;
static int loud;

int32_t rusty_air_sdr_mode_open(int32_t index, double sample_rate) {
    (void)index; (void)sample_rate;
    rusty_air_sdr_log(2, "started", 7);
    return 0;
}

/* Reports "carrier on" when the mean power of a block goes above the threshold. */
void rusty_air_sdr_mode_process(const float* iq, size_t count) {
    double power = 0;
    for (size_t i = 0; i < count; i++) power += iq[2 * i] * iq[2 * i] + iq[2 * i + 1] * iq[2 * i + 1];
    int now = count > 0 && power / count > threshold;
    if (now && !loud) {
        rusty_air_sdr_decode_begin("carrier on", 10);
        rusty_air_sdr_decode_field("kind", 4, "carrier", 7);
        rusty_air_sdr_decode_end();
    }
    loud = now;
    rusty_air_sdr_status(now ? "carrier" : "no signal", now ? 7 : 9, now, 0.0f / 0.0f);
}
