# A minimal CMYK output profile (ICC v2.1), written from the ICC
# specification for retex's test data (CC0): CMYK -> Lab through a 2-point
# grid (subtractive), Lab -> CMYK through a 2-point grid.
import struct
def s15(v): return struct.pack('>i', round(v*65536))
def tag_desc(text):
    t=text.encode()+b'\0'
    return b'desc'+b'\0'*4+struct.pack('>I',len(t))+t+b'\0'*4+b'\0'*4+b'\0'*2+b'\0'*1+b'\0'*67
def tag_text(text): return b'text'+b'\0'*4+text.encode()+b'\0'
def tag_xyz(x,y,z): return b'XYZ '+b'\0'*4+s15(x)+s15(y)+s15(z)
def lut16(nin,nout,grid,clut,inent=2,outent=2):
    h=b'mft2'+b'\0'*4+bytes([nin,nout,grid,0])
    ident=[1,0,0,0,1,0,0,0,1]
    h+=b''.join(s15(v) for v in ident)
    h+=struct.pack('>HH',inent,outent)
    h+=b''.join(struct.pack('>HH',0,65535) for _ in range(nin))
    h+=b''.join(struct.pack('>H',v) for v in clut)
    h+=b''.join(struct.pack('>HH',0,65535) for _ in range(nout))
    return h
def lab16(L,a,b):  # v2 Lab encoding in lut16: L*65280/100, a,b (x+128)*256
    return [round(L*652.8), round((a+128)*256), round((b+128)*256)]
# CMYK -> Lab: grid points ordered C slowest .. K fastest (0 = no ink)
a2b=[]
for c in (0,1):
    for m in (0,1):
        for y in (0,1):
            for k in (0,1):
                L=100*(1-0.25*c)*(1-0.4*m)*(1-0.1*y)*(1-0.9*k)
                a=-30*c+60*m; b=-40*c+80*y
                a2b+=lab16(L,a*(1-k),b*(1-k))
b2a=[]
for L in (0,1):
    for a in (0,1):
        for b in (0,1):
            k=0 if L else 65535
            b2a+=[0,0,0,k]
tags=[(b'desc',tag_desc('retex test CMYK')),(b'cprt',tag_text('CC0')),(b'wtpt',tag_xyz(0.9642,1.0,0.8249)),
      (b'A2B0',lut16(4,3,2,a2b)),(b'B2A0',lut16(3,4,2,b2a))]
n=len(tags); off=128+4+12*n; table=b''; data=b''
for sig,body in tags:
    while (off+len(data))%4: data+=b'\0'
    table+=sig+struct.pack('>II',off+len(data),len(body)); data+=body
body=struct.pack('>I',n)+table+data
size=128+len(body)
hdr=struct.pack('>I',size)+b'none'+bytes([2,0x10,0,0])+b'prtr'+b'CMYK'+b'Lab '+b'\0'*12+b'acsp'+b'\0'*4+b'\0'*4+b'\0'*4+b'\0'*4+b'\0'*8+b'\0'*4+s15(0.9642)+s15(1.0)+s15(0.8249)+b'\0'*4+b'\0'*16+b'\0'*28
assert len(hdr)==128, len(hdr)
open('test-cmyk.icc','wb').write(hdr+body); print(size)
