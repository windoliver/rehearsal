function sparkle(x,y,s,c){
 r(x-s,y,s*2+1,1,c);r(x,y-s*1.6,1,3.2*s,c)
 if(s>2)r(x-1,y-1,3,3,c)
}
function heavens(t,light=1){
 r(0,0,480,270,'#100e22')
 glow(239,135,219,'#51297aad');glow(70,184,166,'#962f6e57');glow(382,114,104,'#305b9159')
 const rnd=rng(99339)
 for(let i=0;i<380;i++){
  const x=loop(rnd()*490+t*(i%4+1)*1.3,490)-4,y=rnd()*270
  if(i%27===0)sparkle(x,y,2+round(cos(t*3.5+i)),i%2?sun:'#c5e6ff')
  else r(x,y,1,1,sin(t*1.7+i)>.75?'#fedebb':'#c4bfff70')
 }
 for(let k=0;k<73;k++){
  const x=loop(rnd()*629-t*(5+k%7),629)-130,y=160+42*sin(x*.017+t*.41)+rnd()*55
  r(x,y,rnd()*69,2,'#dd79ec14')
 }
 if(light)glow(240,150,126,'#f39e8445')
}
function zodiac(x,y,radius,theta,n=60,lit=1){
 at(x,y,1,()=>{
  for(const rad of [radius*.71,radius*.81,radius*.95,radius]){
   for(let j=0;j<146;j++){
    const a=j*PI/73+theta,b=a+PI/73
    if(rad===radius*.81&&j%11>8)continue
    seg(rad*cos(a),rad*sin(a),rad*cos(b),rad*sin(b),j%7===0?sun:rad===radius?'#ffc477b9':'#efa07671')
   }
  }
  for(let j=0;j<n;j++){
   const a=theta+j*PI*2/n,ux=sin(a),uy=-cos(a)
   const len=j%5===0?radius*.17:radius*.052
   const R=radius*.93
   seg(ux*R,uy*R,ux*(R-len),uy*(R-len),j%5?sun:'#fff4cb',j%5===0&&radius>76?2:1)
   if(j%5===0){
    const X=radius*ux,Y=radius*uy
    poly('#f9b873',X,Y-4,X+3,Y,X,Y+4,X-3,Y);r(X,Y,1,1,paper)
    if(lit)glow(X,Y,11,'#ffb35385')
   }
  }
 })
}
function clockface(t,x,y,rad,reverse=1){
 zodiac(x,y,rad,-t*.123,60)
 zodiac(x,y,rad*.7,t*.21,48)
 for(let i=0;i<2;i++){
  const a=-t*reverse*(i?.51:2.17)+i*2.34,h=rad*(i?.48:.8)
  const nx=sin(a),ny=-cos(a),u=x+nx*h,v=y+ny*h
  poly('#cf7656',x-ny*1,y+nx*1,u,v,x+ny*3,y-nx*3,x-nx*23,y-ny*23)
  seg(x-nx*23,y-ny*23,u,v,'#ffeda9',1)
  glow(u,v,12,'#fff9a2cc');sparkle(u,v,4,paper)
 }
}
function stardust(t,x,y,radius,n=114){
 const rand=rng(6928)
 for(let j=0;j<n;j++){
  const radiusJ=radius*(.76+rand()*.68),angle=t*(.83+rand()*.55)+rand()*PI*2
  const u=round(x+radiusJ*sin(angle)),v=round(y+radiusJ*.73*cos(angle))
  if(j%15===0)sparkle(u,v,2,'#ffefd1')
  else seg(u,v,u+3*cos(angle),v-2*sin(angle),j%3?'#ffc28ac0':'#bbd6ffaf')
 }
}
function face(x,y,scale,t,who=0,smile=false){
 const m=who===0,skin=m?'#ffb589':'#ce8365',shadow=m?'#c86762':'#914655',lit=m?'#ffdb9e':'#f2ad73',hair=m?'#342039':'#241e36',line='#211629',coat=m?'#ee5a39':'#3aadd2',dark=m?'#973452':'#255888'
 at(x,y,scale,()=>{
  // Torso, high visibility life vest and buckles
  poly(line,-37,36,-36,20,-30,14,-9,6,8,5,28,15,34,34)
  poly(coat,-35,36,-31,18,-12,9,11,10,25,16,31,36)
  poly(dark,-31,35,-31,19,-12,10,6,12,9,35)
  r(-29,25,54,4,lit)
  r(-26,23,5,13,line);r(17,15,5,21,line);r(4,10,3,27,line)
  poly(line,-24,4,-14,3,0,13,16,6,22,7,12,20,8,27,-14,18)
  poly(dark,-21,6,-11,6,1,15,16,9,12,16,7,23,-13,16)
  r(-9,1,17,12,shadow)
  // Closeup. Wind catches the end of Maya's ponytail.
  const tip=round(sin(t*5.2)*2)
  if(m){
   poly(line,-15,-16,-28,-16,-33,-10,-34,4+tip,-44,10+tip,-36,12+tip,-28,9,-21,-4,-14,-6)
   path('#713349',2,-40,10+tip,-31,5+tip,-29,-9,-23,-14)
   r(-25,-12,5,7,'#f48e70')
  }
  poly(line,-19,-19,-7,-26,10,-22,19,-14,18,-2,20,2,17,4,16,9,10,14,4,14,-10,9,-18,0)
  poly(shadow,-16,-15,6,-24,17,-15,16,-2,18,2,15,5,15,8,10,12,4,12,-9,7)
  poly(skin,-5,-11,8,-17,16,-13,16,-3,18,1,14,3,14,8,10,11,5,11,-4,5)
  path(lit,1,15,-9,15,-3,17,1,14,1)
  r(9,2,4,1,shadow);r(11,0,3,2,lit)
  r(-3,1,5,2,m?'#ee8978':'#ab5952')
  // Eye focus and blink
  let blink=(t%3.15>.98&&t%3.15<1.13),iris=round(sin(t*2.6))
  for(const k of [0,12]){
   let w=k?4:7
   if(!blink){r(k-1,-4,w,4,'#fff2dc');r(k+(k?0:2)+iris,-4,k?2:3,4,line);r(k+(k?0:2)+iris,-4,1,1,paper)}
   r(k-1,blink?-2:-5,w,1,line)
  }
  path(hair,2,-2,-9,2,-9,7,smile?-9:-7)
  path(hair,1,11,-8,15,-10)
  if(smile)path('#7d3943',1,4,5,6,7,10,7,12,5)
  else r(6,6,6,1,'#843449')
  // Wind-wet hair under the rescue helmet
  poly(hair,-22,-13,-16,-24,9,-19,14,-17,5,-11,9,-14,3,-13,-5,-5,-8,2,-10,5,-17,-2)
  path('#703349',2,-14,-4,-7,-14,-10,-5)
  poly(line,-23,-12,-22,-21,-18,-28,-9,-33,5,-34,14,-31,19,-24,19,-16,26,-15,27,-11,8,-12,-18,-9)
  poly(dark,-22,-13,-21,-22,-14,-29,-8,-31,6,-32,13,-29,17,-23,18,-15,-16,-11)
  poly(coat,-11,-16,-10,-28,1,-32,11,-30,16,-25,17,-17)
  path(lit,1,-15,-28,-8,-31,5,-32,12,-30,16,-25,17,-18)
  r(-21,-15,39,3,line);r(1,-16,24,3,coat);r(11,-16,14,1,lit)
  r(0,-25,8,5,lit);r(1,-24,6,2,dark);r(1,-20,1,1,line);r(6,-20,1,1,line);r(-20,-21,7,2,lit)
  // radio headset
  r(-21,-11,11,15,line);r(-19,-9,7,10,'#48334c');r(-18,-8,2,7,'#8c5b68')
  path(line,2,-15,1,-10,6,-1,8,2,8);r(0,7,5,3,'#473149')
  r(2,7,2,1,sun)
  for(let k=0;k<4;k++){let q=(t*1.4+k*.24)%1;r(-17+k*11,round(-27+q*9),1,2,'#ffffff85')}
 })
}
function driver(t){
 sky(.1,117,.22);rain(t,.54)
 // Bay lights remain stationary while Maya sends her arrival message.
 r(0,181,480,89,'#493453');r(0,174,480,9,'#cc8b65')
 for(let j=0;j<5;j++){const x=22+j*105;r(x,67,5,126,ink);r(x-6,66,19,4,gold);glow(x,65,28,'#ffd98998')}
 for(let j=0;j<115;j++){
  const x=loop(j*761.07,480),y=loop(j*17.29+15*t*(1+j%4),270)
  r(x,y,1,j%4+2,'#aec2ff70')
 }
 r(0,0,480,22,ink);r(0,22,480,4,'#98647b')
 poly(ink,12,22,41,22,107,240,68,256)
 path('#695071',4,40,25,97,207)
 poly(ink,401,0,448,0,492,203,449,205)
 path('#624b69',4,408,10,457,194)
 r(0,201,480,69,'#2c213d');r(0,197,480,4,'#ef9169')
 r(0,215,480,3,ink)
 r(42,100,78,170,ink);r(45,104,69,166,'#713749');r(49,106,55,153,'#ad454f')
 face(153,145,3.45,t,0,t>1.12)
 // Steering column and dashboard.
 poly('#181426',312,270,277,216,271,218,292,270)
 path('#171427',9,238,245,241,228,288,188,308,186,308,196,251,245,238,245)
 path('#997079',2,242,230,289,190,305,190)
 path(ink,23,163,241,198,252,237,227,256,217)
 path('#d6483c',17,166,243,199,253,235,229)
 path('#ffa172',12,236,230,257,220,267,221)
 r(251,216,13,8,'#ffde9b')
 poly(ink,309,270,344,174,478,170,480,270)
 poly('#66475d',318,270,347,178,477,174,480,270)
 for(let i=0;i<5;i++)r(359+i*19,213,13,6,i%2?paper:gold)
 r(321,139,67,47,ink);r(326,144,57,36,'#52416c')
 r(331,151,46,2,'#f5b784');r(331,158,34,2,'#f9c374');r(331,167,18,7,t<.8?'#d65c85':'#ffda88')
 const tap=smooth(t/.77)-smooth((t-.97)/.65),X=289+46*tap,Y=201-34*tap
 path(ink,19,208,222,257,223,X-11,Y+7)
 path('#bd3b48',13,211,224,261,226,X-9,Y+8)
 path('#feaa73',10,X-12,Y+6,X-5,Y+4);path('#ffda96',6,X-7,Y+6,X,Y+1)
 if(t>.73&&t<1.45)glow(339,171,28,'#ffb956ab')
}

// Nyra the Timekeeper. Pixel clusters and articulated layers. Origin at bridge of nose.
const duskLine='#130e27',hairLo='#241736',hairMid='#3c2759',hairLit='#705298',
  duskViolet='#a285c5',duskRim='#e9d2ff',skinDeep='#632c47',skinShade='#a24a4c',
  skinMain='#cc7055',skinBright='#f29664',skinRim='#ffd995',metalLo='#844054',
  metal='#da8157',metalHi='#ffcd76',lime='#63ffc2',frost='#e0ffcf'
function cut(col,...v){
 // Even-odd scan conversion keeps diagonal outlines on the same pixel grid as the city.
 let bottom=-1000,top=1000
 for(let j=1;j<v.length;j+=2){top=min(top,v[j]);bottom=max(bottom,v[j])}
 for(let k=floor(top);k<bottom;k++){
  const y=k+.5,p=[]
  for(let j=0,u=v.length-2;j<v.length;u=j,j+=2){
   if((v[j+1]>y)!==(v[u+1]>y))p.push(round(v[j]+(y-v[j+1])*(v[u]-v[j])/(v[u+1]-v[j+1])))
  }
  p.sort((a,b)=>a-b)
  for(let j=0;j<p.length-1;j+=2)r(p[j],k,p[j+1]-p[j],1,col)
 }
}
function twins(cb){for(const side of [-1,1])at(0,0,1,()=>cb(side),side)}
function starGem(t,x,y,size,power=1){
 at(x,y,size,()=>{
  const spin=sin(t*3.5),M=round(spin*5),Y=round(2*cos(t*3.5))
  glow(0,0,58,'#12ff924d');glow(0,0,33,'#49ffbd9e')
  cut('#08423f',0,-26,14,-6,11,8,0,26,-11,8,-14,-6)
  cut('#70ffbe',0,-25,13,-6,10,8,0,24,-10,8,-13,-6)
  cut('#14b974',-12,-6,0,-23,M,-3+Y,-9,7)
  cut('#aeffac',0,-23,12,-6,M,-3+Y)
  cut('#0c9768',12,-6,9,7,M,-3+Y)
  cut('#0b5c58',0,22,M,-3+Y,10,7)
  cut('#28db84',0,22,-9,7,M,-3+Y)
  cut('#bcffba',M,-9,M+5,1,0,16,M-5,0)
  cut('#f6ffe7',M,-6,M+3,0,0,10,M-2,0)
  path('#f0ffdc',1,-13,-6,0,-25,13,-6,10,7)
  path('#67ffc1',1,-11,-6,M,-3+Y,12,-6)
  path('#77ffae',1,-9,7,0,23,10,7)
  if(power>.36){
   glow(M,0,19,'#bbff8294')
   sparkle(-6+M,-13,2+round(1.1*cos(t*5)),paper)
  }
 })
}
function ribbon(t,x,y,span,height,thick,phase,cols,facing=1){
 at(x,y,1,()=>{
  for(let k=0;k<span;k++){
   const f=k/span,w=thick*sqrt(1-f)*(.82+.21*cos(f*9+phase))
   const Y=round(height*f+sin(f*6.1-t*3.15+phase)*f*13+cos(f*12+phase-t*3.1)*8*f)
   r(k,Y-w,1,w*2+1,cols[0])
   r(k,Y-w+1,1,w*.85,cols[1])
   if(w>3)r(k,Y-w,1,1,cols[2])
   if(k%43<28&&w>4)r(k,Y-w*.4,1,1,cols[2])
  }
 },facing)
}
function mantle(t,p){
 const cloth=['#452154','#8a3368','#f595a8']
 const hair=[hairLo,hairMid,hairLit]
 // High tied coil with a wind-blown tail and two long silk streamers.
 oval(-6,-52,30,24,duskLine);oval(-6,-52,28,22,hairMid)
 path(hairLit,3,-29,-53,-21,-67,-5,-72,9,-68,16,-58)
 path(duskViolet,1,-27,-59,-20,-68,-8,-72)
 path(metalHi,2,-33,-56,-8,-50,23,-60)
 ribbon(t,-3,-49,201,59-24*p,8,1.5,cloth,-1)
 ribbon(t,-3,-38,178,74-23*p,21,.1,hair,-1)
 ribbon(t,-1,-32,196,91-27*p,9,-.8,[hairMid,hairLit,duskViolet],-1)
 ribbon(t,2,-49,188,107-50*p,6,1.37,cloth)
 ribbon(t,2,-49,159,93-54*p,3,2.8,[metalLo,metal,metalHi])
 twins(side=>{
  cut(duskLine,0,-43,37,-40,51,-15,58,16,80,44,104,57,87,101,0,88)
  cut(hairLo,7,-36,40,-31,52,13,67,38,92,55,70,72,3,65)
  path(hairLit,2,45,-11,52,19,63,37,76,47)
  ribbon(t,37,7,144,87-33*p,13,side*1.35,[hairLo,hairMid,hairLit])
  ribbon(t,40,9,151,76-53*p,4,side*1.26+.3,[hairMid,hairLit,duskViolet])
  // Wide gathered plum sleeves and embroidered shoulders.
  cut(duskLine,0,43,47,45,77,62,101,73,126,107,143,173,136,220,0,257)
  cut('#382248',0,44,43,46,79,65,98,75,122,108,131,149,118,216,0,223)
  cut('#6f3261',40,51,93,73,104,84,81,83,44,108,3,85)
  cut('#401f42',0,98,67,90,49,138,97,84,79,150,87,210,0,212)
  cut('#241834',17,116,35,94,80,88,40,138,14,148)
  path(metalLo,4,38,50,68,64,95,73,119,104)
  path(metalHi,1,38,49,68,63,95,72,119,103)
  path(metal,2,99,82,92,80,70,81,52,94,40,96)
  cut(metal,71,69,86,74,74,79,59,74)
  cut(metalHi,70,70,81,74,64,74)
  path(metalLo,2,29,123,44,112,65,109,51,126,42,148)
  cut('#173345',0,59,35,40,49,45,50,62,24,96,0,130)
  path('#42867e',3,42,47,44,58,9,103)
 })
 cut(duskLine,-19,21,20,22,19,47,30,58,0,85,-31,58,-19,43)
 cut(skinDeep,-15,32,16,32,18,50,25,57,0,79,-26,57,-17,45)
 cut(skinShade,-15,40,4,47,13,44,16,52,3,70,-9,62)
 cut(skinMain,-13,49,-3,58,6,62,-1,70,-13,56)
 twins(()=>{
  cut('#27162f',0,82,26,51,32,37,47,33,38,65,0,113)
  cut('#4c3052',0,83,29,50,34,39,44,37,35,64,0,103)
  path(metal,3,-1,95,30,56,37,39,45,36)
  path(metalHi,1,0,91,28,55,35,39,44,35)
  path('#f9d698',1,1,80,21,55,27,45)
  cut('#12313e',0,136,27,113,53,119,29,149,25,181,0,210)
  path('#368283',2,0,149,44,126,26,161)
 })
}
function gaze(t,open,power,smile){
 const u=round(10*open),c=round(2*smile)
 cut('#562844',5,-7,15,-13,28,-14,34,-9,26,1,11,1)
 cut('#ac5050',6,-3,15,-9,26,-10,31,-9,24,-1,10,2)
 cut(duskLine,4,-8,14,-14-c,24,-17,32,-13,23,-14,14,-11,7,-6)
 path('#ffc89d',1,10,-13,22,-18,26,-17)
 if(u<2){
  path(duskLine,2,8,1,20,3,28,0,33,-4);path(duskLine,1,17,3,27,4,31,1)
  path(skinRim,1,13,5,23,5,27,3)
 }else{
  const h=round(u*.72)
  cut(duskLine,6,1,13,2-h,24,-h,34,-h-2,29,1,22,5,12,4)
  cut('#ffe1c3',8,2,14,4-h,25,2-h,28,1,22,4,12,4)
  r(13,4-h,10,h,duskLine);r(15,5-h,6,h-1,'#047759')
  r(15,2,6,2,lime);r(17,5-h,2,h-2,duskLine)
  r(14,4-h,3,2,'#ffffed');r(20,1,1,2,'#d2ffbe')
  path(duskLine,2,8,0,15,1-h,26,-h,32,-h-2)
  path(duskLine,1,22,-h,27,-h-3,32,-h-4)
  path('#ffe39f',1,12,5,22,6)
  r(26,4,2,1,skinDeep)
  if(power>.18){
   glow(17,1,round(10*power)+6,'#24ffc182')
   r(16,1,1,1,'#bcffb5')
  }
 }
}
function visage(t,open,power,smile){
 twins(side=>{
  const near=side===-1
  // Ears, jaw and the split key and rim lighting.
  cut(duskLine,30,-3,42,-11,47,-8,44,6,36,17,31,15)
  cut(skinMain,36,1,43,-7,44,3,36,12)
  cut(skinDeep,35,2,42,-3,39,8,33,11)
  cut(duskLine,-1,-44,23,-39,36,-29,40,-5,35,17,27,30,10,43,3,46,-1,46)
  cut(skinShade,-1,-42,23,-36,35,-24,37,-5,32,17,26,29,9,41,3,43,-1,43)
  cut(near?'#e2845d':skinMain,-1,-37,14,-37,27,-28,33,-13,30,6,26,18,21,28,7,39,2,41,-1,41)
  cut(near?skinMain:skinShade,0,-29,31,-28,31,-14,19,-20,4,-17)
  cut(skinShade,5,-8,19,-13,31,-13,28,4,22,9,9,5)
  cut(near?'#e4875f':'#bc6153',7,8,20,9,30,6,27,17,16,20,10,16)
  cut(near?skinMain:skinShade,30,9,25,19,15,23,19,30,10,37,22,30,31,17)
  path(near?'#ffbf78':'#eb965f',1,32,12,25,29,10,41,4,43)
  if(power>.52)path('#97ffd0',1,30,22,26,30,11,42,4,44)
  gaze(t,open,power,smile)
  // Gold crescent and chain earrings.
  path(metal,2,36,12,39,13,41,10)
  const dx=round(sin(t*4+side)*3+power*4)
  path(metalHi,1,37,13,37+dx,26)
  cut(metalLo,37+dx,22,42+dx,27,37+dx,37,33+dx,27)
  cut(metalHi,37+dx,22,40+dx,27,37+dx,34,34+dx,27)
  r(36+dx,26,3,3,'#19c894')
  path(metalHi,1,24,12,28,9,30,9)
  r(20,13,2,2,metalHi);r(16,15,1,1,metalHi)
 })
 // Nose and lip motion.
 cut(skinShade,2,-6,4,9,8,15,4,19,-1,19,-5,16,-1,7)
 cut(skinBright,-1,1,-1,11,-4,14,2,16,4,13)
 r(-2,13,4,2,skinRim);path(skinDeep,1,2,18,6,16)
 cut('#a23e4e',-10,25,-3,23,0,24,4,23,11,25,4,30,-4,30)
 const v=round(smile*3)
 path('#56223d',1,-11,25-v,-6,26,5,26,11,25-v)
 path('#ffac86',1,-5,28,3,28,6,27)
 path(skinShade,1,-4,31,4,31)
 if(power>.4)path('#e4e397',1,-6,39,0,40,6,39)
 // Hair part, swept fringe and gold comb.
 cut(duskLine,-38,1,-45,-17,-41,-39,-23,-57,0,-60,19,-55,35,-47,43,-33,44,-11,35,5,32,-17,21,-25,11,-35,1,-30,-8,-23,-26,-16,-35,-6)
 cut(hairMid,-39,-6,-42,-22,-34,-42,-13,-55,6,-56,25,-48,37,-39,41,-22,37,-8,29,-24,13,-38,3,-35,-15,-20,-28,-19)
 cut(hairLit,-43,-16,-34,-42,-19,-51,-2,-54,12,-49,-2,-46,-20,-33,-32,-29)
 cut(duskViolet,-41,-21,-34,-42,-18,-51,-9,-51,-24,-43,-33,-30)
 path(duskRim,2,-42,-27,-35,-42,-20,-53,-6,-55)
 path(hairLo,2,14,-48,3,-41,-10,-29,-27,-20,-41,-16)
 path(hairLit,2,13,-46,26,-40,37,-25,39,-17)
 path(duskViolet,1,17,-50,29,-43,37,-34)
 path(hairLo,2,16,-41,22,-33,35,-21,37,-10)
 path(duskViolet,1,-36,-21,-18,-29,-4,-41,9,-47)
 cut(hairLo,10,-38,3,-28,-13,-18,-24,-16,-14,-21,-8,-30)
 path(metal,2,-37,-38,-13,-37,0,-31,14,-37,36,-38)
 path(metalHi,1,-38,-39,-16,-39,0,-32,16,-39,36,-39)
 cut(metalLo,0,-44,7,-33,0,-20,-7,-33)
 cut(metalHi,0,-42,5,-33,0,-23,-5,-33)
 cut(hairMid,0,-38,3,-33,0,-28,-3,-33)
 r(-1,-35,2,3,duskRim)
 // The free locks lag behind the head lift.
 twins(side=>{
  const k=round(5*sin(t*3+side)+7*power)
  cut(hairLo,35,-22,40,-16,38,5,42+k,18,56+k,33,42+k,24,34,11)
  path(hairLit,1,37,-17,36,4,41+k,19,52+k,30)
  cut(hairLo,35,-51,58,-61,48,-50,38,-44)
  path(metalHi,2,26,-44,56,-58)
  path(metal,2,33,-40,53,-45)
  r(47,-57,4,4,metalHi)
 })
}
function castingHand(t,p,side,reach,drift){
 // Local wrist at (0,0). Knuckles unfold in a stagger as the hands separate.
 const A=round(43+reach*37+drift),B=round(146-26*p+sin(t*2.6+side)*3)

 const X=round(A+32),Y=B+51
 cut(duskLine,A-20,B+3,A+15,B-12,X+37,Y+3,X+59,Y+44,X-1,Y+92,A-29,B+28)
 cut('#4d2852',A-15,B+3,A+14,B-8,X+32,Y+5,X+46,Y+52,X+9,Y+89,A-20,B+28)
 cut('#704169',A-14,B+4,A+15,B-8,X+23,Y+11,X+14,Y+38,A+2,B+12)
 path('#cd6490',2,A-12,B+19,X+22,Y+31,X+13,Y+6)
 at(A,B,1,()=>{
  function finger(x,y,a,b,u,v,w,z,th,col){
   for(const [c,k] of [[duskLine,th+3],[col,th]]){
    const e=floor(k/2);path(c,k,x-e,y-e,a-e,b-e,u-e,v-e,w-e,z-e)
   }
   path(skinRim,1,w-1,z-2,u,v-2,a,b-2)
   if(p>.5)path('#a2ffd0',1,w-1,z-2,u,v-2)
  }
  const q=round(8*reach),z=round(4*(1-reach))
  finger(12,-13,19,-25,19-q*.4,-34,11-q,-37,4,skinShade)
  finger(7,-14,11+z,-28,7+z,-39-q,1-q,-45-q,5,skinMain)
  finger(-1,-13,1,-31,-7,-43-q,-18-q,-51-q,5,skinMain)
  finger(-10,-15,-14,-29,-26,-39-q,-38+z,-42-q,5,skinBright)
  cut(duskLine,-15,8,-22,-2,-21,-19,-15,-28,0,-20,12,-25,20,-22,17,-6,9,5)
  cut(skinShade,-12,6,-20,-2,-19,-18,-14,-25,1,-17,14,-22,16,-19,14,-7,8,3)
  cut(skinMain,-14,2,-17,-17,-9,-21,0,-16,12,-21,9,-12,-6,3)
  path(skinDeep,1,11,-15,6,-11,5,-5)
  path(skinBright,2,-12,-16,-7,-18,1,-14)
  finger(-7,-6,-20,-14,-30,-18+z,-34,-24+z,7,skinMain)
  path(skinRim,1,-36,-24+z,-32,-19+z,-22,-17,-13,-11)
  // Engraved wrist guard
  cut(duskLine,-19,6,13,-8,26,9,18,23,-7,29)
  cut(metalLo,-16,6,13,-6,22,10,16,21,-6,26)
  cut(metal,-14,7,11,-4,18,8,-7,19)
  path(metalHi,2,-16,6,13,-7)
  path(metalHi,2,-10,20,19,8)
  path(duskLine,2,-13,12,14,0)
  cut(metalHi,0,1,9,3,10,10,3,15,-5,10)
  cut('#154c4e',1,3,7,5,6,10,1,12,-3,9)
  r(0,5,4,3,lime)
 })
}
function greenArc(t,x,y,rx,ry,angle,span,col,width=1,phase=0){
 const ct=cos(angle),st=sin(angle)
 for(let i=0;i<=95;i++){
  const a=phase+t+i/95*span,u=rx*cos(a),v=ry*sin(a)
  const X=x+ct*u-st*v,Y=y+ct*v+st*u
  if(i>0)seg(greenArc.x,greenArc.y,X,Y,col,width)
  greenArc.x=X;greenArc.y=Y
 }
}
function pulseRing(t,x,y,rad,p){
 if(p<.01)return
 g.save();g.globalAlpha*=p
 const green='#8bffbd'
 for(let a=0;a<3;a++)greenArc(t*(a%2?1.91:-1.1),x,y,rad+5*a,rad+5*a,0,PI*(1.34+a*.18),a===1?'#d8ffd2ad':'#36f79d92',1,a*1.9)
 for(let k=0;k<60;k++){
  const a=k/60*2*PI-t*.64,s=sin(a),c=cos(a),q=rad-(k%5?3:10)
  seg(x+s*rad,y+c*rad,x+s*q,y+c*q,k%5?'#53fca997':'#a6ff9f',1)
  if(k%5===0){glow(x+s*q,y+c*q,8,'#24fe8899');sparkle(x+s*q,y+c*q,2,green)}
 }
 g.restore()
}
function orbit(t,x,y,reach,p,sz=1){
 glow(x,y,round(42+52*p),'#00f68d35')
 const r0=round(22+reach*23)
 g.save();g.globalAlpha*=.52+.48*p
 greenArc(t*3.1,x,y,r0+20,11+p*4,-.23,PI*1.8,'#64ffb7b3')
 greenArc(t*-3.4,x,y,r0+13,17,.4,PI*1.6,'#19ff90bf')
 for(let n=0;n<16;n++){
  const a=t*1.8+n*1.571+(n%5)*.214,R=r0+8*(n%4),X=x+R*sin(a),Y=y+R*.54*cos(a)+sin(n+a)*8
  if(n%5===0)sparkle(X,Y,2,'#c0ffb3')
  else r(X,Y,2,2,'#77ffbf')
 }
 g.restore()
 starGem(t,x,y,sz,p)
}
function seer(t,x=240,y=115,scale=1,energy=1,eyes=1,smile=0,spread=energy){
 at(x,y,scale,()=>{
  const bob=round(sin(t*2.73)*1.6),lift=round((1-eyes)*7)
  mantle(t,energy)
  at(0,bob+lift,1,()=>visage(t,eyes,energy,smile))
  const Y=round(126-33*energy+3*sin(3*t))
  glow(0,Y,88,'#11ff9a30')
  g.save();g.globalAlpha*=.4+.58*energy
  glow(0,Y,81,'#20d59358')
  g.restore()
  twins(side=>castingHand(t,energy,side,spread,side*3*sin(t*1.78)))
  twins(side=>filament(t,side,energy,spread,Y))
  const minute=48-8*smooth((t-.93)/2.46)
  watchFace(0,Y,32+7*energy,minute)
 })
}
// A light bridge traces the energy between the index fingertips and the crystal.
function filament(t,side,energy,reach,Y){
 const bx=43+reach*37+side*3*sin(t*1.78)-38+round(4*(1-reach))
 const by=146-26*energy+sin(t*2.6+side)*3-42-8*reach
 const dx=(bx-9),dy=by-Y+3
 g.save();g.globalAlpha*=smooth((energy-.19)/.64)
 for(let q=0;q<2;q++){
  let u=9,v=Y-3
  for(let k=1;k<=23;k++){
   const a=k/23
   const y=Y-3+dy*a-sin(a*PI)*(4+sin(t*9+a*5+q*PI)*4)
   const x=9+dx*a-sin(a*PI)*(2+sin(t*5-a*7+q*PI)*3)
   seg(u,v,x,y,q?'#96ffc981':'#35ff97e0');u=x;v=y
  }
 }
 glow(bx,by,12,'#64ff97cf');sparkle(bx,by,2,'#d6ffbd')
 g.restore()
}
// A clock drives each rewind. Angles are read from minutes after 5 pm.
function watchFace(x,y,R,minutes,lit=1){
 const radius=round(R)
 at(x,y,1,()=>{
  glow(0,0,round(R*1.8),'#38e8ae3d')
  for(const [inset,col] of [[0,'#26172d'],[1,'#9b4d45'],[3,'#ffce76'],[5,'#774650'],[6,'#ffdf91'],[7,'#142532']]){
   oval(0,0,radius-inset,radius-inset,col)
  }
  const outer=R-9
  for(let k=0;k<60;k++){
   const a=PI*k/30,dx=sin(a),dy=-cos(a)
   const mark=outer-(k%5?.35:R*.094)
   seg(dx*mark,dy*mark,dx*outer,dy*outer,k%5?'#b5796c':'#ffda89',k%5===0&&R>35?2:1)
  }
  const inner=round(R*.58)
  oval(0,0,inner,inner,'#235950')
  oval(0,0,inner-1,inner-1,'#1b343d')
  for(let j=0;j<2;j++){
   const a=j?minutes*PI/30:(5+minutes/60)*PI/6,dx=sin(a),dy=-cos(a)
   const h=round(R*(j?.65:.419)),u=round(dx*h),v=round(dy*h)
   const thick=j?2:3
   cut(j?'#aeffb1':'#ffe399',u,v,dx*h*.41-dy*thick,dy*h*.41+dx*thick,-dx*R*.156,-dy*R*.156,dx*h*.41+dy*thick,dy*h*.41-dx*thick)
   seg(0,0,u,v,j?'#caffdd':'#ffe297',2)
   glow(u,v,6,'#ffef9394')
  }
  const size=round(R*.135)
  cut('#fff9c5',0,-size-1,size,0,0,size+1,-size,0)
  cut('#39ffc5',0,-size,0,size,-size+1,0)
  glow(0,0,8,'#5cffacaa')
 })
}
