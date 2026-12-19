// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors
// Build: cc -O2 -ffp-contract=off -w -DSRC="\"<dir>/dradec.c\"" c_pcm.c -lm -o c_pcm   Run: ./c_pcm in.fr out.out [1 = fresh decoder per frame]
/* Calls DRADecodeFrame directly (no stream layer, which keeps bytes of earlier frames and rescans them), decoder kept unless the
   format (rate, normal and LFE channels) changes or argv[3] is 1. Output as run.c. */
#include SRC
#include <stdio.h>
#include <string.h>
int main(int argc, char** argv) {
    FILE* f = fopen(argv[1], "rb"); FILE* o = fopen(argv[2], "wb"); int fresh = argc > 3 && atoi(argv[3]);
    void* d = DRADecCreate(); DRADecoder* D = d; unsigned char buf[70000], l[2]; long n = 0, ok = 0; int last = -1;
    while (fread(l, 1, 2, f) == 2) {
        int len = l[0] | l[1] << 8; if (fread(buf, 1, len, f) != (size_t)len) break; memset(buf + len, 0, 16);
        DRAFrameHeader h; int key = -2;
        if (DRAParseHeader(buf, len, &h) == 0 && h.nNumWord * 4 <= len && h.nNumBlockPerFrame == 8 && h.nNumNormalChannel + h.nNumLfeChannel <= 8) key = h.nSampleRateIndex | h.nNumNormalChannel << 4 | h.nNumLfeChannel << 12;
        if (key != -2 && (fresh || key != last)) { if (last != -1 || fresh) { DRADecDestroy(d); d = DRADecCreate(); D = d; } last = key; }
        int r = -1;
        if (key != -2 && h.nNumWord * 4 <= len) r = DRADecodeFrame(d, buf, h.nNumWord * 4);
        int ch = r == 0 ? D->stHeader.nNumNormalChannel + D->stHeader.nNumLfeChannel : 0;
        unsigned char st[2] = { r == 0, ch }; fwrite(st, 1, 2, o);
        if (r == 0) { short pcm[2048] = {0}; if (ch < 2) DRAGetChannelS16(d, 0, pcm); else DRAGetSteroS16(d, pcm); fwrite(pcm, 2, 2048, o); ok++; }
        n++;
    }
    fprintf(stderr, "%ld frames, %ld ok\n", n, ok); return 0;
}
