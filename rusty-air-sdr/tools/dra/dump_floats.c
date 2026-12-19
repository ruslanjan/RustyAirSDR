// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors
// Prints the float tables of dradec.c for gen_tables.py:  cc -O0 -w -I<dir of dradec.c> dump_floats.c -lm && ./a.out > floats.txt
#include "dradec.c"
#include <stdio.h>
static void arr(const char* name, const float* a, int n) { printf("%s %d\n", name, n); for (int i = 0; i < n; i++) printf("%.9e\n", a[i]); }
int main() {
    const char* wn[13] = {"LL2L","LL2S","LS2L","LS2S","LL2B","LB2L","LB2B","LS2B","LB2S","SS2S","SS2B","SB2B","SB2S"};
    for (int w = 0; w < 13; w++) arr(wn[w], g_pDRAWinCoeffesTables[w], w < 9 ? 2048 : 256);
    arr("QSTEP", g_fQStepTable, sizeof(g_fQStepTable) / 4);
    arr("QSTEPJIC", g_fQStepTableJic, sizeof(g_fQStepTableJic) / 4);
    arr("MDCT2048", (const float*)DRAMDCTTable2048, sizeof(DRAMDCTTable2048) / 4);
    arr("MDCT256", (const float*)DRAMDCTTable256, sizeof(DRAMDCTTable256) / 4);
    DRAFFT* f = DRAFFTInit(512); arr("TW512", (const float*)f->tab, 1024); printf("IFAC512"); for (int i = 0; i < 8; i++) printf(" %d", f->ifac[i]); printf("\n");
    f = DRAFFTInit(64); arr("TW64", (const float*)f->tab, 128); printf("IFAC64"); for (int i = 0; i < 8; i++) printf(" %d", f->ifac[i]); printf("\n");
}
