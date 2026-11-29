#!/usr/bin/env python3
"""Renders the Lumo mark: a living loop of light. Usage: living_loop.py 5 mark.png (seed 5 is the logo)."""
import numpy as np, sys
from PIL import Image, ImageFilter
seed=int(sys.argv[1]); N=1024; SS=1
rng=np.random.default_rng(seed)
p=rng.uniform(0,2*np.pi,4); amp=rng.uniform(0.06,0.16,3)
th=np.linspace(0,2*np.pi,4000,endpoint=False)
R=0.27*(1+amp[0]*np.sin(2*th+p[0])+amp[1]*np.sin(3*th+p[1])+amp[2]*np.sin(5*th+p[2]))
cx=0.5+R*np.cos(th); cy=0.5+R*np.sin(th)
w=0.055*(1+0.55*np.sin(th+p[3]))+0.012          # thickness breathes along the loop
y,x=np.mgrid[0:N,0:N].astype(np.float32)/N
best=np.full((N,N),9.0,np.float32); wid=np.zeros((N,N),np.float32); tt=np.zeros((N,N),np.float32)
for i in range(0,len(th),2):
    d=np.hypot(x-cx[i],y-cy[i])/w[i]
    m=d<best; best[m]=d[m]; tt[m]=th[i]
inside=np.clip((1-best)*N*0.06,0,1)
z=np.sqrt(np.clip(1-best**2,0,1))
gy,gx=np.gradient(z)
# normal from the tube profile
ny_=-gy*40; nx_=-gx*40; nz=np.ones_like(z)
n=np.sqrt(nx_**2+ny_**2+nz**2); nx_/=n; ny_/=n; nz/=n
L=np.array([-0.5,-0.6,0.62]); L/=np.linalg.norm(L)
ndl=np.clip(nx_*L[0]+ny_*L[1]+nz*L[2],0,1)
spec=ndl**60
# one light lavender, as before
hue=np.broadcast_to(np.array([0.62,0.49,0.98]),tt.shape+(3,))
base=hue*(0.35+0.65*ndl[...,None])
col=np.clip(base+spec[...,None]*0.12*hue,0,1)
bg=np.array([0.13,0.13,0.145])*(1-y[...,None])+np.array([0.085,0.085,0.095])*y[...,None]
glow=np.stack([np.asarray(Image.fromarray((np.clip(hue[...,c]*inside,0,1)*255).astype(np.uint8)).filter(ImageFilter.GaussianBlur(45))).astype(np.float32)/255 for c in range(3)],-1)
bg=bg+glow*np.array([0.30,0.22,0.55])
out=bg*(1-inside[...,None])+col*inside[...,None]
Image.fromarray((np.clip(out,0,1)*255).astype(np.uint8)).save(sys.argv[2] if len(sys.argv) > 2 else f'ring{seed}.png')
