# Original deterministic Bayer DNG fixture generated for Picasso Suite tests. No camera/user photo.
import struct, pathlib
W=64; H=64
pack=lambda typ,*v:struct.pack('<'+typ*len(v),*v)
tags=[]
def tag(n,ty,count,buf): tags.append([n,ty,count,buf])
def sh(n,v):tag(n,3,1,pack('H',v))
def lo(n,v):tag(n,4,1,pack('I',v))
def asc(n,v):b=v.encode()+b'\0';tag(n,2,len(b),b)
lo(256,W);lo(257,H);sh(258,16);sh(259,1);sh(262,32803);asc(271,'Picasso');asc(272,'Synthetic Bayer');lo(273,0);sh(274,1);sh(277,1);lo(278,H);lo(279,W*H*2);sh(284,1)
tag(33421,3,2,pack('H',2,2));tag(33422,1,4,bytes([0,1,1,2]));tag(50706,1,4,bytes([1,4,0,0]));tag(50707,1,4,bytes([1,1,0,0]));asc(50708,'Picasso Synthetic Bayer');tag(50710,1,3,bytes([0,1,2]));sh(50711,1);sh(50714,0);lo(50717,65535)
tag(50721,10,9,pack('i',10000,10000,0,10000,0,10000,0,10000,10000,10000,0,10000,0,10000,0,10000,10000,10000));tag(50728,5,3,pack('I',1,1,1,1,1,1));sh(50778,21)
tags.sort(); start=8+2+12*len(tags)+4; blobs=bytearray(); ifd=bytearray(); strip=start+sum((len(t[3])+1)&~1 for t in tags if len(t[3])>4)
for n,ty,c,b in tags:
 if n==273:b=pack('I',strip)
 if len(b)<=4: val=b.ljust(4,b'\0')
 else: val=pack('I',start+len(blobs));blobs+=b; blobs+=b'\0'*(len(blobs)%2)
 ifd+=pack('H',n,ty)+pack('I',c)+val
out=b'II*\0'+pack('I',8)+pack('H',len(tags))+ifd+pack('I',0)+blobs
assert len(out)==strip
for y in range(H):
 for x in range(W):
  color=[0,1,1,2][(y%2)*2+x%2]
  out+=pack('H',10000+2000*color+300*x+100*y)
pathlib.Path(__file__).with_name('synthetic-bayer.dng').write_bytes(out)
