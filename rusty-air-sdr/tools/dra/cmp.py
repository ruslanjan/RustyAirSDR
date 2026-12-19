#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors
"""Compares two .out files (of c_pcm and of the dra_pcm example): accept/refuse per frame, max and RMS difference in LSB."""
import sys, numpy as np
def load(p):
    d=open(p,'rb').read(); i=0; fr=[]
    while i<len(d):
        ok,ch=d[i],d[i+1]; i+=2
        if ok: fr.append((ok,ch,np.frombuffer(d[i:i+4096],'<i2').astype(np.int32))); i+=4096
        else: fr.append((0,0,None))
    return fr
a=load(sys.argv[1]); b=load(sys.argv[2])
assert len(a)==len(b),(len(a),len(b))
same_acc=sum(x[0]==y[0] for x,y in zip(a,b)); both=0; mx=0; hist={}; worst=None; ss=0; cnt=0
skip=set(k+1 for k,(x,y) in enumerate(zip(a,b)) if x[0]!=y[0])
for k,(x,y) in enumerate(zip(a,b)):
    if x[0] and y[0] and k not in skip:
        both+=1; d=np.abs(x[2]-y[2]); m=int(d.max()); hist[m]=hist.get(m,0)+1; ss+=float((d**2).sum()); cnt+=d.size
        if m>mx: mx=m; worst=k
diffacc=[k for k,(x,y) in enumerate(zip(a,b)) if x[0]!=y[0]]
print(f"{sys.argv[2]}: frames {len(a)}, accept same {same_acc}, both ok {both} (compared; {len(skip)} frames after an accept difference left out), max diff {mx} LSB (frame {worst}), rms {np.sqrt(ss/max(cnt,1)):.4f}, hist {dict(sorted(hist.items())[:6])}{' ...' if len(hist)>6 else ''}, accept differs at {diffacc[:8]}{'...' if len(diffacc)>8 else ''} ({len(diffacc)})")
