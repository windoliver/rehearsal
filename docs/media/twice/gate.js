// The same shot plays first in the simulation and then at the station.
// The opened passage is at the left of the moving leaf. The hand and the leaf
// use the same anchor, including the slight recoil when the worker catches it.
const labels=['SIMULATION','TONIGHT']
function gateBeat(fraction){
 const p=sat(fraction)
 const catchAt=.217,hold=smooth((p-catchAt)/.276)
 const gate=round(306-64*ease(p/catchAt)+95*hold-3*smooth((p-.49)/.06))
 const grip=smooth((p-.01)/.215),minute=p<.58?fit.close-1:fit.close
 const childX=round(94+204*smooth((p-.23)/.71))
 return {p,minute,gate,grip,hold,holding:p>=.23,childX}
}
const dots={
 '4':['00110','01010','10010','10010','11111','00010','00010'],
 '5':['11111','10000','10000','11110','00001','00001','11110'],
 '7':['11111','00001','00010','00100','00100','01000','01000'],
 '8':['01110','10001','10001','01110','10001','10001','01110'],
 ':':['0','0','1','0','1','0','0']
}
function platformClock(x,y,minute){
 const w=112
 for(const k of [-39,39]){r(x+k-2,0,5,y,ink);r(x+k,0,1,y,'#88607a')}
 r(x-w/2-4,y-5,w+8,53,ink);r(x-w/2-1,y-2,w+2,47,'#996173')
 r(x-w/2,y,w,43,'#231728')
 r(x-w/2,y+1,w,2,'#412236')
 for(const k of [-52,50])for(const j of [4,37])r(x+k,y+j,2,2,'#e6a971')
 let col=x-43
 const d=stamp(minute)
 for(const ch of d){
  const rows=dots[ch]
  rows.forEach((row,i)=>[...row].forEach((on,j)=>{
   if(+on)r(col+j*4,y+8+i*4,4,4,'#ffdd93')
  }))
  col+=rows[0].length*4+7
 }
 glow(x,y+20,54,'#fc974d33')
}
function panelGate(x,t){
 for(let z=x+5;z<500;z+=17){
  r(z,88,5,159,ink);r(z+1,88,1,159,'#9e6582')
 }
 for(const y of [87,100,208,234]){
  r(x,y,480-x,7,ink);r(x,y,480-x,1,'#ce8786')
 }
 r(x,192,480-x,14,ink);r(x,194,480-x,9,'#c8465f')
 for(let z=x;z<488;z+=24)cut('#ffe1a3',z,203,z+9,194,z+19,194,z+10,203)
 r(x-6,77,17,173,ink);r(x-3,80,10,166,'#65405c');r(x-3,80,2,166,'#efa189')
 for(let y of [81,114,192,236]){r(x-8,y,20,7,ink);r(x-6,y,16,4,'#96657a');r(x-5,y,8,2,'#ffc399')}
 r(x-8,136,22,51,ink);r(x-6,138,18,47,'#9e524f');r(x-6,138,3,47,'#ffb272')
 oval(x,248,7,6,ink);r(x-3,246,6,4,'#8b6881')
}
function stationAgent(b){
 const {p,gate,grip,hold}=b
 const t=p*3.3
 const X=round(418-26*grip+27*hold),Y=round(123+9*grip-7*hold+sin(t*3))
 // The station agent turns to the children, checks the clock and catches the sliding gate.
 cut(ink,X-44,Y+37,X+37,Y+11,X+74,Y+46,X+99,277,X-65,277)
 cut('#165074',X-39,Y+38,X+36,Y+17,X+68,Y+48,X+92,277,X-58,277)
 cut('#317d99',X-42,Y+47,X+35,Y+22,X+27,277,X-54,277)
 path('#a3f1f5',7,X-32,Y+50,X-32,256)
 path(ink,6,X-5,Y+31,X-5,269)
 for(let y=Y+57;y<270;y+=19)r(X-4,y,4,5,'#ffca6d')
 at(X,Y,2.17,()=>face(0,0,1,t+.42,1,p>.59),-1)
 // Shoulder, folded elbow and cuff follow the contact point.
 const hx=round(lerp(363,gate+2,grip)),hy=round(lerp(207,155,grip)+4*hold)
 const elbowX=round((hx+X+18)*.5+18*hold),elbowY=round(208+22*hold-14*grip)
 function stroke(col,d,...pts){
  path(col,d,...pts.map(n=>n-floor(d/2)))
 }
 stroke(ink,37,X+17,Y+54,elbowX,elbowY,hx+20,hy+3)
 oval(elbowX,elbowY+2,22,18,ink);oval(X+17,Y+54,21,23,ink)
 stroke('#184565',30,X+17,Y+53,elbowX,elbowY,hx+20,hy+3)
 oval(elbowX,elbowY,18,15,'#184565');oval(X+17,Y+54,18,19,'#184565')
 stroke('#268faa',24,X+16,Y+49,elbowX,elbowY-5,hx+21,hy)
 stroke('#71d2dc',5,X+13,Y+39,elbowX+2,elbowY-14,hx+22,hy-10)
 stroke(ink,29,hx+27,hy+6,hx+18,hy)
 stroke('#d89555',24,hx+27,hy+6,hx+18,hy)
 stroke('#ffe5a1',7,hx+19,hy-9,hx+15,hy+7)
 // Bent thumb and four fingers wrapped around the post.
 at(hx,hy,1,()=>{
  const bend=round(7*(1-grip))
  cut(ink,22,-8,13,-17,3,-20,-4,-17,-12,-11,-14,6,-8,15,9,17,21,9)
  cut('#a34c42',20,-6,12,-15,2,-17,-4,-13,-8,0,-6,12,10,14,20,7)
  cut('#ffc182',13,-7,8,-15,0,-17,-5,-14,2,-9,5,-2,12,2)
  for(let i=0;i<4;i++){
   const x=-14-bend+abs(i-1),y=-9+i*6,w=18+bend-abs(i-1)
   r(x,y-1,w+3,6,'#48273b');r(x+1,y,w+1,4,'#e8915c');r(x+1,y,w-3,2,'#ffe0a2')
   r(x,y,2,4,'#b75846')
  }
  r(13,1,5,5,'#f7a16a')
 })
}
function platform(fraction){
 const b=gateBeat(fraction),t=3.35*b.p
 sky(t,0,.84)
 // A parked train with a bright open door and a clear path through the gate.
 r(0,112,480,106,'#40243e')
 r(0,101,480,9,'#e4ae9f');r(0,105,480,4,'#ffe8bd')
 r(0,112,480,71,'#99697a')
 r(0,124,480,42,ink)
 for(let x=-37;x<480;x+=64){
  r(x,127,55,33,'#f8a670');r(x+1,128,53,8,'#ffe5a3')
  for(let i=0;i<2;i++){oval(x+12+i*26,149,6,7,'#784052');r(x+4+i*26,155,18,6,'#824055')}
  r(x+27,127,2,33,'#854251')
 }
 r(0,170,480,13,'#a53856');r(0,171,480,3,'#fc7f6d')
 r(0,184,480,8,ink);r(0,194,480,5,'#d59c8f')
 r(211,109,116,90,ink);r(216,113,105,81,'#be655b')
 r(224,115,89,79,'#ffd894');r(226,116,86,6,'#fff0c3')
 r(227,132,84,49,'#ef985b');r(232,136,74,45,'#9e5159');r(233,138,72,20,'#fdba74')
 r(226,180,88,14,'#eeb26d');r(220,191,99,3,'#ffe68d')
 glow(273,139,77,'#ffe5a478')
 floorWet(t,197)
 cut('#ffc57036',219,202,322,202,331,270,136,270)
 r(0,246,480,6,'#231b34');r(0,248,480,1,'#db9b7d')
 roofTruss(t,26)
 r(30,0,11,196,ink);r(31,53,2,144,'#72495e')
 platformClock(193,41,b.minute)
 if(b.p>.58)glow(197,64,71,'#ffc94f23')
 // Children pass behind the gate post on their way to the train.
 const advance=smooth((b.p-.22)/.73)
 const scale=1-.23*advance
 const frontX=b.childX,feet=round(248-57*advance)
 const rearX=frontX-55+10*advance
 const pose=b.p<.215||b.p>.93?'wait':'walk'
 person(rearX,feet+6,t+.34,1,pose,3.46*scale)
 person(frontX,feet,t,0,pose,3.15*scale)
 panelGate(b.gate,t)
 stationAgent(b)
 rain(t,.24)
}
// Beveled dial. The clock surrounds the simulated action, then disappears on the cut.
function cutGlass(t){
 const f=film
 heavens(t*.62);clockface(t,240,147,157,1.35);fill()
 rect(0,0,1280,720,'#0f0a2082')
 for(let j=0;j<2;j++)iris(t,.36+j*.05,491+j*26,640,391)
 flecks(t,102,.71)
}
function glassEdge(scale){
 const f=film
 f.beginPath()
 const points=[[-429,-259],[429,-259],[500,-190],[500,184],[429,255],[-429,255],[-500,184],[-500,-190]]
 points.forEach(([x,y],i)=>{f[i?'lineTo':'moveTo'](640+x*scale,389+y*scale)})
 f.closePath()
}
function gateShot(t,real=false){
 if(real){
  platform(t/3.25)
  fill()
  overlay(1-smooth((t-2.14)/.6),()=>{
   rect(40,29,246,68,'#150f20f0',8)
   tag(labels[1],163,76,amber,'center',32)
  })
  return
 }
 cutGlass(t)
 if(t<2.52)platform(t/2.52)
 else windowView(1.46+(t-2.52)*1.53,true)
 for(let j=3;j>0;j--){
  glassEdge(1+.018*j);film.fillStyle=['','#65f4b9','#1c403e','#b5e7b9'][j];film.fill()
 }
 film.save();glassEdge(1);film.clip()
 film.drawImage(pixels,140,107,1000,562.5)
 rect(132,107,1020,573,'#46d4bd18')
 for(let j=0;j<8;j++){
  const x=143+j*121
  hairline(x,140,x+107,140,'#deffea70',2)
 }
 film.restore()
 rect(378,32,524,69,'#20162cfa',10)
 tag(labels[0],640,79,'#aaffe1','center',35)
 for(const side of [-1,1]){
  const x=640+side*513
  luminous(x,389,59,'#69fdb3',.69)
  film.save();film.translate(x,389);film.rotate(PI/4);rect(-12,-12,24,24,'#ccffdb');rect(-8,-8,16,16,'#47ab8e');film.restore()
 }
}
