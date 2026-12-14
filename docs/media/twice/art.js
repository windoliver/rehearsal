// Stormlight. Native pixel grid with time-dependent rain, waves and parallax.
const W=480,H=270,{sin,cos,PI,floor,round,abs,max,min,sqrt}=Math
const sat=n=>min(1,max(0,n)),smooth=n=>sat(n)**2*(3-2*sat(n)),ease=n=>1-(1-sat(n))**3,lerp=(x,y,t)=>x+(y-x)*t
let g
function rng(seed){return ()=>{seed=seed*16807%2147483647;return seed/2147483647}}
const ink='#17152b',edge='#26203b',sun='#ffcc77',paper='#fff6ee',pink='#ff92b1',gold='#ffac44',vest='#ff6635'
function r(x,y,w,h,c){g.fillStyle=c;g.fillRect(round(x),round(y),round(w),round(h))}
function seg(x,y,X,Y,c,d=1){const n=Math.max(1,abs(round(X-x)),abs(round(Y-y)));for(let k=0;k<=n;k++)r(x+(X-x)*k/n,y+(Y-y)*k/n,d,d,c)}
function path(c,d,...p){for(let i=0;i<p.length-2;i+=2)seg(p[i],p[i+1],p[i+2],p[i+3],c,d)}
function poly(c,...p){
 g.beginPath();g.moveTo(p[0],p[1]);for(let i=2;i<p.length;i+=2)g.lineTo(p[i],p[i+1]);g.closePath();g.fillStyle=c;g.fill()
}
function oval(x,y,w,h,c){for(let j=-h;j<=h;j++){let u=round(w*sqrt(max(0,1-(j/(h+.12))**2)));r(x-u,y+j,2*u+1,1,c)}}
function glow(x,y,rad,c){const f=g.createRadialGradient(x,y,0,x,y,rad);f.addColorStop(0,c);f.addColorStop(1,c.slice(0,7)+'00');r(x-rad,y-rad,rad*2,rad*2,f)}
function at(x,y,scale,fn,flip=1){g.save();g.translate(round(x),round(y));g.scale(flip*scale,scale);fn();g.restore()}
function loop(x,w){return ((x%w)+w)%w}
function sky(t,cam=0,dawn=0){
 const skies=[['#141125','#271a3d','#402953','#51355e','#67446a','#905673','#b1677a','#f18a82'],['#271d43','#433056','#674060','#93566f','#ca686f','#e28275','#ffaf75','#ffdb9e']]
 for(let i=0;i<8;i++){
  const a=skies[0][i],b=skies[1][i]
  const col='#'+[1,3,5].map(j=>round(lerp(parseInt(a.slice(j,j+2),16),parseInt(b.slice(j,j+2),16),dawn)).toString(16).padStart(2,'0')).join('')
  r(0,i*21,480,22,col)
 }
 glow(383,119,105,dawn>.3?'#ffbb6aaa':'#ff958355');oval(383,120,22,22,dawn>.3?'#ffdf96':'#efa48b')
 let rand=rng(482)
 for(let j=0;j<24;j++){
  const x=loop(rand()*640-t*2-cam*.04,640)-125,y=round(30+rand()*94)
  for(let k=0;k<6;k++)r(x+rand()*92,y-k*2,9+rand()*43,rand()*3+1,j%4?'#3a28504a':'#ffd4a82e')
 }
 for(let layer=0;layer<2;layer++){
  let gap=layer?36:23,shift=cam*(layer?.21:.09)
  for(let i=floor(shift/gap)-1;i<=floor((480+shift)/gap)+1;i++){
   let a=rng(4143563+i*8791+layer*8989),x=round(i*gap-shift),h=round(16+a()*55),y=160-h+layer*10,w=round(gap*(.57+a()*.52))
   const dark=layer?'#312641':'#68425d',side=layer?'#50364f':'#86516b'
   r(x,y,w,h+23,dark);r(x,y,w*.21,h+22,side);r(x,y,w,1,'#bc6b77');r(x+5,y-4,w*.4,4,dark)
   if(h>53){r(x+8,y-11,1,9,dark);r(x+8,y-11,1,1,sin(t*5+i)>0?'#ff9d8f':gold)}
   for(let row=y+4;row<164;row+=5)for(let col=x+3;col<x+w-2;col+=5)
    if(a()>.62)r(col,row,2,layer?3:2,a()>.6?sun:layer?'#b77179':'#dd8892')
  }
 }
 for(let i=0;i<12;i++){const x=loop(i*56-cam*.46,672)-70,y=147+sin(i*3.51)*9
  r(x,y,48,37,'#201d34');poly('#362541',x-3,y,x+22,y-13,x+50,y)
  r(x+13,y+4,7,8,i%2?'#e88f63':'#58364c');r(x+29,y+4,7,8,'#61364e')
 }
 r(0,163,480,107,'#325674')
 for(let y=163;y<190;y+=4)r(0,y,480,4,['#925773','#754f71','#604d6c','#484a64','#3e4965','#364a62','#304862'][floor((y-163)/4)])
 for(let i=0;i<160;i++){const x=loop(rand()*540-cam*.33+sin(t*3+i)*6,540)-30,y=164+rand()*29;r(x,y,rand()*15+2,1,i%8?'#ec9c873f':'#ffce86a8')}
}
const wave=(x,t,k=0)=>sin(x*.046+t*2.65+k)*2.7+sin(x*.106-t*3.18+k)*1.2+sin(x*.02+t*1.75)*2.1
function water(t,y,front=false){
 const base=front?'#152944':'#244363',k=front?7:0
 for(let x=0;x<480;x+=2){
  const v=wave(x,t,k),Y=round(y+v)
  r(x,Y,2,H-Y+2,base)
  r(x,Y,2,2,front?'#285073':'#427594')
  if(v<-.6)r(x,Y,2,1,front?'#598fa8':'#84b7bf')
 }
 let a=rng(front?431:2121)
 for(let i=0;i<(front?105:240);i++){
  let x=loop(a()*560+t*(front?26:10)+sin(t*3.1+i)*3,560)-50,Y=y+5+a()*(275-y)+wave(x,t+i,k),w=round(3+a()*14)
  r(x,Y,w,1,i%5?(i%3?'#85b8c939':'#14294788'):'#f6ad804b')
  if(i%7===0)r(x+6,Y+1,w*.45,1,'#e7c1a050')
 }
}
function rain(t,intensity=1){
 const a=rng(16551)
 g.save();g.globalAlpha=min(1,intensity)
 for(let i=0;i<350*intensity;i++){
  const x=loop(531*a()-t*(65+i%5*17),531)-18,y=loop(302*a()+t*(220+i%5*52),302)-22
  seg(x,y,x-1-i%3,y+4+i%7,i%4?'#dfdbf334':'#efdde373')
 }
 for(let j=0;j<73;j++){const f=loop(t*2+j*.412,1),x=a()*480,y=176+a()*94;if(f<.4){r(x-f*8,y,1+f*11,1,'#c4ecf580');r(x+f*6,y-f*4,1,1,'#dff4ff8e')}}
 g.restore()
}
function lightning(t,x=319){
 if(t<0||t>.68)return
 let a=rng(30),p=x,y=0;g.save();g.globalAlpha=(1-sat(t/.68))*(sin(t*46)*.3+.7)
 for(let k=0;k<14;k++){let X=p-17+a()*26,Y=y+7+a()*8;seg(p,y,X,Y,'#e2d5ff',2);seg(p+1,y,X,Y,'#fff');p=X;y=Y}
 r(0,0,480,270,'#f6eeff6d');g.restore()
}
function silhouette(t,scale=1,light=0){
 const dark='#110f1e',low='#221935',cold='#3c2b4b',side='#78506c',lit=light?'#ffbd72':'#da779a'
 at(240,270,scale,()=>{
  const b=round(sin(t*2.9)*.9)
  // weatherproof jacket with a reflective band
  poly(dark,-65,10,-60,-18,-48,-29,-26,-37,-11,-39,11,-39,29,-37,51,-28,60,-16,66,10)
  poly(low,-58,2,-55,-16,-45,-26,-19,-35,18,-36,47,-27,55,-18,60,2)
  path(side,2,-61,-14,-54,-24,-39,-31,-24,-35)
  path(lit,2,28,-36,48,-28,59,-17)
  path(cold,4,-46,0,-43,-21,-23,-27)
  path('#482d48',3,44,-20,45,0)
  poly(dark,-40,-11,-34,-30,36,-30,41,-6,37,10,-36,10)
  path(side,3,-40,-13,-11,-6,11,-6,39,-13)
  path('#61354a',2,-56,-11,-42,-10);path(lit,2,42,-11,56,-13)
  // high collar
  poly(dark,-31,-41,-21,-50,19,-50,32,-41,26,-20,14,-13,-13,-13,-28,-20)
  poly(cold,-28,-40,-18,-47,19,-47,29,-40,20,-31,-22,-32)
  poly(low,-26,-38,0,-36,28,-39,22,-23,10,-19,-10,-18,-26,-24)
  path(side,1,-25,-26,-10,-20,11,-21,22,-26)
  at(0,b,1,()=>{
   r(-12,-62,24,24,dark);r(8,-55,4,14,'#753e50')
   // head, hair and headband
   oval(0,-68,21,23,dark);r(-18,-74,37,20,dark)
   poly(low,-18,-80,-12,-88,-2,-91,9,-89,17,-83,21,-74,16,-56,9,-46,2,-53,-3,-49,-13,-53)
   path(side,1,-19,-79,-13,-87,-3,-91,8,-89,17,-83,20,-76)
   path(lit,1,4,-90,12,-87,18,-82,20,-76)
   for(let j=0;j<6;j++)path('#37233b',2,-14+j*5,-78-(j%2)*2,-9+j*4,-83,-6+j*3,-85)
   path(dark,5,-22,-66,-21,-83,-13,-91,-4,-94,6,-94,16,-90,21,-82,22,-63)
   path(side,1,-23,-78,-22,-84,-15,-92,-5,-96,9,-95,19,-89,24,-81)
   path(lit,1,9,-95,17,-91,23,-84)
   for(const k of [-1,1]){
    r(k*21-4,-74,9,19,dark);r(k*22-3,-72,6,15,cold);r(k*24-1,-70,2,10,side)
    r(k*22-1,-64,3,5,lit);glow(k*23,-62,9,light?'#ffa4448b':'#ed72af7b')
   }
   path('#271a2d',3,23,-56,33,-52,33,-48)
   r(31,-50,6,5,lit)
  })
 })
}

// Harbor City. Art is drawn at native resolution, then scaled with nearest-neighbor sampling.
function railCar(x,y,t,end=false,occupied=false){
 at(x,y,1,()=>{
  const light='#fff2b0',red='#8b3461'
  r(0,-3,74,3,ink)
  for(const k of [7,58]){r(k,-4,11,4,ink);r(k+1,-2,4,2,'#72728a')}
  r(1,-21,72,17,ink);r(4,-23,65,19,ink)
  r(3,-21,68,15,'#a38599');r(1,-19,72,12,'#be99ab')
  r(7,-23,56,2,'#f4d2b4');r(3,-21,68,2,'#fff2cb')
  r(1,-16,72,8,'#38263d');r(2,-7,71,3,red);r(2,-7,71,1,'#f46876')
  for(let j=0;j<(end?5:6);j++){
   let a=4+j*11
   r(a,-16,9,6,j%3===0?'#fab274':'#ffd583');r(a,-16,9,1,light)
   if(occupied){r(a+1,-13,3,3,'#674254');r(a+5,-14,3,4,'#544157')}
   r(a,-11,9,1,'#d9846191')
  }
  r(25,-18,12,14,edge);r(26,-17,10,13,'#a8768a');r(27,-16,8,7,'#f59f6c');r(31,-17,1,13,edge)
  if(end){
   poly(ink,56,-23,68,-23,79,-13,83,-9,83,-3,61,-3)
   poly('#e6c2bb',56,-21,67,-21,80,-10,81,-6,57,-6)
   poly('#452844',58,-19,68,-19,77,-11,64,-11,58,-14)
   r(57,-7,24,3,red);r(77,-9,4,2,paper)
   glow(81,-8,21,'#ffd68cc9');poly('#fffabc50',80,-8,174,-16,160,-4,80,-7)
  }
 })
}
function train(t,tip,y,people=true,scale=1,n=6){
 at(tip,y,scale,()=>{for(let i=0;i<n;i++)railCar(-82-i*75,0,t,i===0,people)})
}
function tower(x,y,t){
 const fill='#271e37'
 r(x-10,y+2,21,97,'#1c1830');r(x+6,y+2,4,88,'#805068')
 r(x-8,y-100,16,101,fill);r(x-6,y-108,12,10,fill)
 r(x+4,y-101,4,100,'#794860');r(x+7,y-101,1,100,'#e1997e')
 r(x-8,y-101,15,2,'#efac93')
 for(let j=16;j<96;j+=14){r(x-4,y-j,6,10,'#4a304f');r(x-4,y-j,1,10,'#89526d')}
 r(x-1,y-119,2,11,ink);r(x-2,y-120,4,2,vest);if(sin(t*4)>.25)glow(x,y-119,11,'#fe5b61c9')
 r(x-13,y-12,26,4,fill);r(x-14,y-14,28,2,'#bc7f81')
}
function viaduct(t,cam,y,tip,passengers,small=false){
 at(0,0,1,()=>{
 for(let i=-1;i<4;i++){
  let x=round(i*264+56-loop(cam,264))
  if(!small){
   for(let j=0;j<264;j+=2){
    const h=round(y-39-61*((j-132)/132)**2)
    r(x+j,h,2,3,'#261e37');r(x+j,h,2,1,'#ffb58e')
    if(j%12===0){r(x+j,h+2,1,y-h-2,'#39253e');r(x+j,h+2,1,2,sun)}
   }
   tower(x,y,t)
  }else r(x-8,y,16,88,'#302844')
  let b='#2d213c'
  for(let j=0;j<264;j+=33){path(b,2,x+j,y+3,x+j+16,y+15,x+j+33,y+3);r(x+j,y+2,2,14,b)}
 }
 if(Number.isFinite(tip))train(t,tip,y-1,passengers,1,6)
 r(0,y-1,480,3,'#a07387');r(0,y+2,480,4,ink);r(0,y+16,480,3,ink)
 for(let k=0;k<22;k++){let x=round(k*24-loop(cam,24));r(x,y-3,2,6,ink);r(x,y-4,2,2,sun);glow(x,y-3,4,'#ffa443a5')}
 })
}
function torrent(t,level){
 const a=rng(127)
 water(t,level)
 for(let i=0;i<164;i++){
  let x=loop(a()*539+t*(38+16*(i%5)),539)-36,y=level+wave(x,t)+a()*14-3
  r(x,y,a()*13+2,1,i%4?'#a1d2df90':'#f0e7eac1')
  if(i%5===0)r(x-1,y-1-a()*6,2,2,'#ceebf3a1')
 }
 water(t*1.18,min(250,level+32),true)
}
function vista(t,which='night'){
 const bad=which==='late',good=which==='fit',out=which==='time',wide=which==='night'
 const cam=t*(good?66:wide?22:15)
 sky(t,cam,good?.9:.05)
 water(t,193)
 viaduct(t,cam,179,wide?undefined:bad?60+75*t:good?152+156*t:74+54*t,true)
 const level=bad?214-65*smooth((t-.15)/2.2):good?224-31*smooth(t/5):out?228-30*smooth(t/4.6):225
 torrent(t,level)
 if(bad){lightning(t-.74,386);lightning(t-1.86,128)}
 if(wide){lightning(t-.44,293);lightning(t-3.58,181)}
 if(out)lightning(t-1.76,174)
 for(let i=0;i<12;i++){
  const x=i*60-loop(cam*1.71,60),y=263+sin(i*2)*2
  if(i%2===0)r(x,y-16,3,30,'#16172c')
  r(x,y,60,26,'#17172d')
 }
 rain(t,good?.35:bad?1.23:.82)
}
function shuttle(x,y,t,scale=1){
 at(x,y,scale,()=>{
  for(const k of [-107,-23]){oval(k,-7,8,8,ink);oval(k,-7,4,4,'#6d5672');r(k-1,-8,3,3,'#35253c')}
  r(-125,-45,120,34,ink);r(-128,-41,128,29,ink);r(-126,-40,124,29,gold)
  r(-125,-43,119,6,sun);r(-125,-27,122,16,'#e88b42')
  r(-126,-38,124,18,'#37263c');r(-127,-18,125,2,'#842946');r(-127,-12,127,3,'#513551')
  for(let j=0;j<5;j++){let k=-123+j*17;r(k,-36,14,14,'#ffce82');r(k,-36,14,2,'#fff0aa');r(k+2,-30,6,7,'#6a4150');r(k+1,-25,10,3,'#9c4158')}
  r(-37,-38,17,28,ink);r(-35,-36,6,22,'#ffb971');r(-28,-36,6,22,'#ffb971')
  r(-18,-36,15,14,'#ffecab');r(-16,-31,6,8,edge);r(-17,-32,7,2,'#fb5b4c');r(-11,-28,6,5,'#a14d42')
  r(-5,-18,4,3,paper);glow(0,-16,26,'#ffe59bbb');poly('#ffd97c3f',-2,-18,84,-23,96,-2,-2,-15)
  r(-126,-19,3,5,'#ff474c')
  for(let j=0;j<12;j++)r(-114-loop(t*53+j*9,42),-1-j%5,6,1,'#b9b6de82')
 })
}
function floorWet(t,y){
 r(0,y,480,270-y,'#34283f');r(0,y,480,4,'#bc7688');r(0,y+4,480,3,'#231a35')
 const a=rng(1632)
 for(let j=0;j<170;j++){let x=round(a()*480),Y=y+7+a()*(264-y);r(x+sin(t*3+j)*2,Y,2+a()*25,1+j%2,j%5===0?'#ffbb8c4b':'#a477a334')}
 for(let i=-12;i<13;i++)seg(240+i*25,y+6,240+i*68,270,'#1c173063')
}
function roofTruss(t,y){
 r(0,0,480,y-6,ink)
 for(let k=0;k<8;k++){
  const x=k*75-19
  r(x,y-6,10,30,ink)
  path(ink,4,x,y+20,x+34,y-1,x+71,y+20)
  r(x+21,y+23,40,4,ink);r(x+24,y+27,34,2,'#ffce8e')
  glow(x+40,y+26,32,'#ffc77550')
 }
 r(0,y+19,480,5,ink);r(0,y+18,480,1,'#af5e75')
}
function pole(x,y,t,opened){
 r(x-6,y-134,12,134,ink);r(x+2,y-133,3,130,'#66415d')
 r(x-10,y-112,20,17,ink);r(x-8,y-110,16,12,'#402d44')
 const c=opened?'#ffdd84':'#ff5164'
 r(x-5,y-107,10,6,c);glow(x,y-105,25,c+'9e')
 r(x-10,y-71,20,71,ink);r(x-7,y-68,14,64,'#5b405a');r(x+2,y-67,4,63,'#87627f')
}
function station(t,open=false,withBus=false){
 sky(t,0,open?.85:.1)
 r(0,150,480,75,'#36263e')
 train(t,open?505:435+88*t+32*t*t,177,open,1.84,7)
 floorWet(t,177)
 for(let k=0;k<4;k++){let x=34+k*143;r(x,47,8,135,ink);path(ink,5,x,119,x-38,79);path(ink,5,x+3,115,x+37,77)}
 roofTruss(t,55)
 if(withBus)shuttle(-22+256*ease(t/2.45),199,t,1.34)
 g.save();g.globalAlpha=.88
 for(let j=0;j<9;j++){
  let x=j*21-12+(open?t*29:0)
  if(!withBus||j<3)person(x,202+(j%2)*4,t+j*.812,j%4,open?'walk':'wait',1.51+(j%3)*.12)
 }
 g.restore()
 const endY=235,gate=282
 if(!open){
  for(let x=gate;x<480;x+=11){r(x,116,3,116,'#261c35');r(x+1,116,1,116,'#704d64')}
  for(let y of [117,141,213])r(gate,y,204,6,ink)
  r(gate,181,220,11,ink);r(gate,182,220,7,'#de5466')
  for(let j=0;j<13;j++)poly('#ffddae',gate+j*18,189,gate+j*18+6,182,gate+j*18+13,182,gate+j*18+7,189)
 }else{
  r(417,115,63,110,'#291f36')
  for(let x=417;x<480;x+=8)r(x,115,3,111,'#52364a')
  r(276,90,14,89,ink);r(280,91,7,85,sun)
  for(let i=0;i<6;i++)r(280,96+i*13,7,6,'#bd565e')
 }
 pole(gate,endY,t,open);pole(424,endY,t,open)
 if(!withBus){
  const x=open?167+65*t:131+121*ease(t/1.76),moving=open||t<1.28
  person(x-46,endY+8,t+.44,1,moving?'walk':'wait',2.92)
  person(x,endY+4,t,0,moving?'walk':'wave',2.46)
 }
 rain(t,open?.28:.68)
}
function windowView(t,full=false){
 const cam=full?round(10-t*4):round(-171+83*t+15*t*t)
 r(0,0,480,270,'#38243c')
 for(let j=0;j<9;j++)r(0,j*30,480,30,['#3c2a45','#624259','#a46b75','#623b5a','#402a46','#442b47','#8f3e5a','#cb5166','#da776f'][j])
 for(let k=-2;k<=2;k++){
  const x=round(k*373+cam)+77
  at(x,0,1,()=>{
   r(-10,49,342,182,ink);r(-16,56,354,168,ink)
   r(-8,53,338,172,'#e39c88');r(-13,57,348,162,'#85546b')
   r(-6,57,334,165,ink);r(-10,61,342,154,ink)
   g.save();g.beginPath();g.rect(-4,65,330,151);g.clip()
   r(-4,65,330,152,'#de8d67')
   for(let j=0;j<6;j++)r(-4,65+j*14,330,14,['#eee1ac','#ffc675','#eda664','#c16c61','#8d475b','#733b53'][j])
   r(0,75,328,4,'#663448');r(0,79,328,4,paper)
   for(let j=0;j<3;j++){
    let a=j*132-22
    r(a,103,110,85,'#683552');r(a+4,108,102,77,'#573653')
    for(let i=0;i<24;i++){let b=a+4+loop(i*7-t*53,97);r(b,116+i%6*8,8,3,i%4?'#995c6c':gold)}
    r(a+48,107,6,76,ink)
    path('#82455a',2,a+12,85,a+12,96,a+6,102,a+18,102,a+12,96)
   }
   r(-4,85,330,3,'#bd795d')
   for(let j=0;j<5;j++){
    let a=3+j*65
    r(a,158,58,60,ink);r(a+4,154,50,8,ink)
    r(a+3,162,52,55,'#943b50');r(a+5,157,48,6,'#ec816d');r(a+9,161,41,11,'#ffaf7a')
    r(a+7,172,44,3,'#bc524f');r(a+7,176,44,15,'#be4f5d');r(a+4,193,50,5,'#723654');r(a,198,58,6,'#db5660')
    r(a+51,185,9,28,'#2c2136');r(a+52,186,8,3,'#e5926f')
   }
   if(full&&k===0){
    person(5,272,t+1,3,'wait',4.6)
    person(336,277,t,2,'wait',4.65,-1)
    person(207,266,t,1,t>1.9?'joy':'wait',5.65,-1)
    person(132,266,t+.35,0,t>1?'joy':'wait',5.1,1)
    glow(157,100,106,'#ffcf7145')
   }
   for(let j=-1;j<=1;j++) {
    let a=loop(95*t,367)+j*367
    poly('#fff5ec1b',a,65,a+44,65,a-70,216,a-114,216)
    poly('#fff5ec1e',a+62,65,a+74,65,a-40,216,a-52,216)
   }
   g.restore()
   r(-14,227,350,3,'#df9683');r(337,161,20,4,ink)
   glow(145,76,106,'#ffda8829')
  })
 }
 r(0,43,480,3,'#c27b7c');r(0,243,480,5,'#fc996c');r(0,248,480,23,ink)
 for(let k=0;k<88;k++)r(loop(cam+159*k,480),237+sin(k)*2,2,1,'#ffdd97')
 rain(t,full?.2:.73)
}
function busStreet(t){
 sky(t,t*15,.19)
 floorWet(t,192)
 for(let j=0;j<4;j++){
  let x=loop(j*145-t*28,580)
  r(x,97,4,98,ink);r(x-4,95,18,4,ink);r(x+5,99,8,2,sun);glow(x+10,101,29,'#ffb46983')
 }
 shuttle(138+218*ease(t/5),212,t,2.12)
 shuttle(-127+173*ease(t/5),223,t,1.67)
 for(let j=0;j<4;j++){let x=loop(j*196-t*74,784);r(x,235,6,35,ink);r(x,235,6,2,amber)}
 r(0,245,480,6,ink)
 rain(t,.84)
}
function control(t){
 vista(t,'night')
 r(0,0,480,270,'#2317303d')
 for(let x of [4,118,349,469]){r(x,0,8,270,'#171327');r(x+5,0,2,270,'#704260')}
 r(0,210,480,60,ink);r(0,205,480,4,'#bd7585')
 for(let i=0;i<6;i++){
  const x=i*84-17,y=212
  r(x-4,y-4,85,62,'#100f20');r(x,y,76,57,'#5f3454');r(x+1,y+1,74,52,'#261d37')
  for(let j=0;j<7;j++){
   let w=13+(i*3+j*7)%32+sin(t*3+j)*8
   r(x+8,y+6+j*6,7,2,j%2?'#884762':sun);r(x+18,y+6+j*6,w,2,j%3?'#c57289':'#704464')
  }
 }
 silhouette(t,1.42,1)
}
