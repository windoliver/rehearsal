const lengthSec=64
let film,screen,pixels,makeLayer
function init(canvas,create){
 makeLayer=create;screen=canvas;film=canvas.getContext('2d');pixels=create(480,270);g=pixels.getContext('2d')
 film.imageSmoothingEnabled=false
}
const C='#faf5f8',amber='#ffcf83',accent='#f19bc8'
function rect(x,y,w,h,c,rad=0){
 const f=film;f.fillStyle=c
 if(rad){f.beginPath();f.roundRect(x,y,w,h,rad);f.fill()}else f.fillRect(x,y,w,h)
}
function text(word,x,y,size,color=C,align='left',weight=640,font='Archivo',maxWidth=1170){
 const f=film;f.font=weight+' '+size+'px '+font;f.fillStyle=color;f.textAlign=align;f.textBaseline='alphabetic'
 if('letterSpacing' in f)f.letterSpacing=font==='Mono'?'1px':(-.029*size)+'px'
 f.fillText(word,x,y,maxWidth)
}
function tag(s,x=60,y=63,c=amber,align='left',sz=21){text(s,x,y,sz,c,align,500,'Mono')}
function overlay(p,fn,y=0){if(p<=0)return;film.save();film.globalAlpha*=sat(p);film.translate(0,(1-sat(p))*y);fn();film.restore()}
function grade(strong=false){
 let a=film.createLinearGradient(0,0,0,372)
 a.addColorStop(0,'#140f1afa');a.addColorStop(.48,strong?'#140f1ac4':'#140f1a91');a.addColorStop(1,'#140f1a00')
 rect(0,0,1280,372,a)
}
function fill(){film.imageSmoothingEnabled=false;film.drawImage(pixels,0,0,1280,720)}
function hd(a,b,t,small=false){
 overlay(ease((t+.09)/.38),()=>text(a,640,128,small?58:68,C,'center',705),16)
 overlay(ease((t-.57)/.49),()=>text(b,640,196,small?38:43,amber,'center',500,'Plex'),15)
}
function clockLabel(s,c=amber){rect(42,611,246,63,'#19131fed',12);tag(s,165,653,c,'center',25)}
function logo(x,y,s){
 const a=['........xx','......xxxx','.....xx..x','....xx....','..xxx.....','xxxx......','..ooo.....','....oo....','.....oo..o','......oooo','........oo']
 a.forEach((row,j)=>[...row].forEach((ch,i)=>{if(ch!=='.')rect(x+s*i,y+s*j,s,s,ch==='x'?accent:amber)}))
}
function shadow(){
 const shade=film.createLinearGradient(0,0,840,10)
 shade.addColorStop(0,'#0e0a18fe');shade.addColorStop(.43,'#130e1de6');shade.addColorStop(.74,'#21132597');shade.addColorStop(1,'#170e1a00')
 rect(0,0,1280,720,shade)
}
function luminous(x,y,rad,hex,f=1){
 overlay(f,()=>{const a=film.createRadialGradient(x,y,0,x,y,rad)
 a.addColorStop(0,hex);a.addColorStop(1,hex+'00');rect(x-rad,y-rad,rad*2,rad*2,a)})
}
function zoom(s,x=640,y=360,dx=0,dy=0){
 film.drawImage(pixels,x*(1-s)+dx,y*(1-s)+dy,1280*s,720*s)
}
function hairline(x,y,x2,y2,c,w=2){film.strokeStyle=c;film.lineWidth=w;film.beginPath();film.moveTo(x,y);film.lineTo(x2,y2);film.stroke()}
function trace(x,y,u,v,t,c='#ffda96',f=.9,bend=0){
 const ctx=film
 ctx.beginPath();ctx.moveTo(x,y)
 const a=x+(u-x)*.4,b=y+bend,d=x+(u-x)*.65,e=v-bend*.3
 ctx.bezierCurveTo(a,b,d,e,u,v)
 ctx.strokeStyle=c;ctx.lineWidth=1.45;ctx.globalAlpha*=f;ctx.stroke()
 const z=t-floor(t),m=1-z,X=x*m**3+3*a*z*m*m+3*d*z*z*m+u*z**3,Y=y*m**3+3*b*z*m*m+3*e*z*z*m+v*z**3
 luminous(X,Y,13,c,.76);rect(X-2,Y-2,5,5,'#fff7db')
 ctx.globalAlpha/=f
}
function flecks(t,amount=124,push=1){
 let f=rng(31249)
 for(let i=0;i<amount;i++){
  const theta=f()*PI*2,rr=loop(f()+t*(f()*.12+.08)*push,1),R=rr*rr*940
  const x=640+cos(theta)*R,y=380+sin(theta)*R*.55
  if(x<0||x>1280||y<0||y>720)continue
  const d=1+floor(rr*4)
  if(push>2)hairline(x,y,x+cos(theta)*d*7,y+sin(theta)*d*4,'#ffdb993c',2)
  else rect(x,y,d,d,i%4?'#ffc48499':'#fff1d6')
 }
}
function flare(p){
 const n=sin(PI*sat(p))
 if(n<=0)return
 luminous(640,364,830,'#ffd5a6',n*.77)
 rect(0,0,1280,720,'rgba(255,239,210,'+(n**3*.47)+')')
 rect(0,362-2*n,1280,4*n,'#fff5eb70')
}
const paths=runAll(),fit=paths.find(s=>s.fits),early=paths.find(s=>s.close===stats.lastClose),late=paths.find(s=>s.close===50)
const fits=paths.filter(s=>s.fits).length,total=stats.seats.toLocaleString('en-US'),miss=early.left.toLocaleString('en-US'),last=logs[logs.length-1],diff=last.ready-stats.lastClose
function brand(x,y,S=1){
 film.save();film.translate(x,y);film.scale(S,S)
 logo(0,-36,3.5);text('Rehearsal',53,0,48,C,'left',720);film.restore()
}
function headline(k,l,a,b,tone=amber,size=68){
 grade(true)
 tag(l,640,61,tone,'center',22)
 overlay(ease((k+.08)/.32),()=>text(a,640,140,size,C,'center',725),11)
 if(b)overlay(ease((k-.48)/.44),()=>text(b,640,206,43,tone,'center',500,'Plex'),13)
}
function caption(s,x=640,y=644){
 const width=28+s.length*14
 rect(x-width/2,y-31,width,50,'#161020eb',9);tag(s,x,y,C,'center',21)
}
function miniature(t,wasLate){
 const m=makeLayer(184,88),s=g
 g=m.getContext('2d')
 r(0,0,184,88,wasLate?'#563a61':'#88405d')
 for(let i=0;i<7;i++)r(0,i*8,184,8,'#ffb75b'+(14+16*i).toString(16))
 oval(133,36,12,12,'#ffcb81')
 for(let i=0;i<14;i++){let h=6+floor(16*abs(sin(1.09*i)));r(i*15,61-h,13,h,'#47314e');r(i*15+3,65-h,2,2,sun)}
 r(0,60,184,28,'#43375f');r(0,53,184,5,ink)
 train(t,loop(t*39,183)+84,54,true,.86)
 if(wasLate) {r(0,47,184,41,'#376486');for(let j=0;j<12;j++)r(j*16,45+sin(j+t*4)*3,16,5,'#90a9c3')}
 else shuttle(101+sin(t*2)*21,84,t,.46)
 g=s
 return m
}
const scenes=[0,3.5,6.65,10.45,14,17.15,19.9,23.96,26.55,30.16,34.25,38,46.25,49.75,53,54.75,56.75,59,64]
const pastReport={missed:12000,closed:40,bus:48}
if(pastReport.missed!==early.left||pastReport.closed!==early.close||last.ready!==pastReport.bus)throw Error('Replay no longer matches the observed record')
const oldCount=pastReport.missed.toLocaleString('en-US')
function title(str,t,Y=117,size=68,c=C){
 overlay(ease((t+.05)/.32),()=>text(str,640,Y,size,c,'center',722),13)
}
function fog(t,n=0){
 heavens(t)
 stardust(t*.34,240,137,169)
 if(n)clockface(t*.75,240,144,146,-1)
 fill()
}
function lens(t,x,y,R,spread,energy=1){
 // The prism is a moving view into the same spell. The subject is redrawn at the new pose.
 film.save();film.translate(x,y)
 luminous(0,0,R*1.85,'#08de97',.25)
 film.beginPath();film.arc(0,0,R,0,PI*2);film.clip()
 rect(-R,-R,2*R,2*R,'#171125')
 heavens(t)
 pulseRing(t,240,128,131,.8)
 seer(t,240,91,1,energy,1,0,spread)
 film.drawImage(pixels,116,0,248,248,-R,-R,2*R,2*R)
 film.restore()
 iris(t,.87,R,x,y)
}
function waking(t){
 const start=smooth((t-.35)/.53),wake=smooth((t-.63)/1.37),surge=smooth((t-2.13)/1.29)
 const vignette=ease((t-.24)/1.69),conjure=sin(PI*sat((t-1.87)/1.46))
 heavens(.64*t)
 clockface(t,240,147,123+round(9*surge),1+surge)
 stardust(t*.8,240,144,155)
 pulseRing(t,240,151,105+27*conjure,wake)
 seer(t,240,122,1,wake,start,0,smooth((t-.84)/1.58))
 const Y=122+126-33*wake+3*sin(3*t)
 pulseRing(t*1.52,240,Y,36+28*surge,conjure*.86)
 zoom(1+(1-vignette)*1.76+surge*.31,640,337+surge*219)
 flecks(t,67+round(wake*43),1.47)
 overlay(smooth((t-.57)/.64),()=>{grade();title('The Timekeeper wakes.',t-.51,91,59)})
}
function flashback(t){
 const w=smooth(t/3.15)
 vista(3.34*(1-w)+.04,'late')
 zoom(1.1+.25*w,640,431)
 rect(0,0,1280,720,'#24133854')
 g.clearRect(0,0,480,270)
 const q=1+1.24*smooth((t-2.06)/1.16)
 clockface(5.38+4.28*w,240,154,round(91*q),1.55)
 pulseRing(t*1.3,240,154,round(78*q),1)
 stardust(6+t*1.9,240,154,142*q)
 const release=1-smooth((t-.15)/2.37)
 if(release>.025)watchFace(240,154,28+51*release,40-60*w)
 fill()
 flecks(t,151,3.14)
 grade()
 title('Her magic runs on memories.',t,107,64)
}
function historic(t){
 station(t+.48)
 zoom(1.13+.025*t,705,449)
 grade(true)
 tag('LAST YEAR’S STATION LOG',640,67,amber,'center',23)
 title('Gates closed at '+stamp(early.close)+' PM.',t,153,68)
 for(let i=0;i<2;i++){
  g.clearRect(0,0,480,270)
  zodiac(i===0?-14:494,140,100,t*.21,60,1)
  fill()
 }
}
function maya(t){
 driver(t);zoom(1+.024*t,415,352)
 const a=smooth((t-.67)/.72),X=909+34*(1-a),Y=76+(1-a)*282
 overlay(a,()=>{
  luminous(X+80,Y+133,290,'#ff9f48',.32)
  rect(X-210,Y,528,272,'#ffce88',25);rect(X-207,Y+3,522,266,'#201426fc',23)
  logo(X-177,Y+31,2.65)
  tag('MAYA  /  BUS DRIVER',X-128,Y+57,accent,'left',23)
  text('“Last bus just arrived.”',X-178,Y+136,47,C,'left',635,'Archivo',465)
  text(stamp(last.ready)+' PM',X-178,Y+223,64,amber,'left',710)
 },14)
 if(t>.62&&t<1.47){
  const k=ease((t-.62)/.85)
  luminous(912+110*k,467-k*239,47,'#ffcb73',1-k)
 }
}
function iris(t,speed,radius,cx,cy){
 for(let k=0;k<4;k++){
  film.save()
  film.translate(cx,cy);film.rotate(speed*t*(1+k*.017)+k*1.7)
  const R=radius*(1+.056*k)
  film.beginPath();film.arc(0,0,R,0,PI*(1.1+.19*k))
  film.strokeStyle=k%2?'#8dffb4a6':'#f8cd8b91';film.lineWidth=k%3?2:4;film.stroke()
  luminous(R,0,19,'#7dffb4',.94);rect(R-4,-4,8,8,'#ffebd2')
  film.restore()
 }
}
function glass(t,j,x,y,w,h,a,img,earlyGlass=false){
 film.save();film.translate(x,y);film.rotate(a)
 const f=film
 f.beginPath();f.moveTo(-w*.5,-h*.29);f.lineTo(-w*.34,-h*.5);f.lineTo(w*.34,-h*.5);f.lineTo(w*.5,-h*.28);f.lineTo(w*.5,h*.29);f.lineTo(w*.35,h*.5);f.lineTo(-w*.35,h*.5);f.lineTo(-w*.5,h*.29);f.closePath()
 f.save();f.clip()
 f.drawImage(img,-w*.5,-h*.5,w,h)
 rect(-w*.5,-h*.5,w,h,earlyGlass?'#c8498d30':'#5ebcff20')
 const cut=loop(t+j*.725,2)*w-w
 f.beginPath();f.moveTo(cut,-h*.5);f.lineTo(cut+w*.21,-h*.5);f.lineTo(cut,-h*.5+h);f.lineTo(cut-w*.21,h*.5);f.closePath();f.fillStyle='#fffdde59';f.fill()
 f.restore()
 f.beginPath();f.moveTo(-w*.5,-h*.29);f.lineTo(-w*.34,-h*.5);f.lineTo(w*.34,-h*.5);f.lineTo(w*.5,-h*.28);f.lineTo(w*.5,h*.29);f.lineTo(w*.35,h*.5);f.lineTo(-w*.35,h*.5);f.lineTo(-w*.5,h*.29);f.closePath()
 f.lineWidth=2.3;f.strokeStyle=earlyGlass?'#ffc486':'#99d8ff';f.stroke()
 f.restore()
}
function openMemories(t){
 fog(t,.8)
 rect(0,0,1280,720,'#100d2285')
 const k=smooth(t/.83),c=smooth((t-2.69)/.83)
 for(let j=0;j<2;j++){
  if(j)busStreet(t+1.5);else station(t+.54)
  const x=640+(j?363:-363)*(1-c)*k,y=398+18*sin(t*1.5+j*3.14)
  const w=428*k*(1-c)
  if(w>1)glass(t,j,x,y,w,w*.57,j?.061:-.061,pixels,true)
  overlay(k*(1-c),()=>tag(j?'LAST BUS  '+stamp(last.ready):'GATES  '+stamp(early.close),x,y+193,amber,'center',29))
  trace(x,y,640,402,t*.91+j*.25,'#9dffcd',.66,110*(j?1:-1))
 }
 lens(t+2.1,640,418,134+61*c,.37+.54*c+.08*sin(t*4),.84+.16*c)
 flecks(t,73,1)
 grade()
 overlay(ease(t/.43),()=>brand(488,82,1.1),11)
 title('Replaying last year’s arrivals.',t-.23,174,58)
}
function prism(t){
 heavens(t)
 zodiac(240,156,88,.31*t,60)
 zodiac(240,156,127,-.21*t,60)
 stardust(t,240,156,113)
 fill()
 const a=miniature(t,false),b=miniature(t,true)
 const k=smooth(t/1.04),dive=smooth((t-3.42)/1.03)
 for(let j=0;j<30;j++){
  const outer=j>=12,n=outer?18:12,r=outer?527:347
  const angle=(j-(outer?12:0))*2*PI/n+(outer?1:-1)*(t*.23+1.51*ease(t/1.5))
  const dist=r*(.12+.88*k)*(1+2.2*dive)
  const x=640+dist*cos(angle),y=419+dist*.492*sin(angle)
  const w=(outer?117:90)*(.8+.16*sin(angle)+.09*k)*(1+1.7*dive)
  if(x<-120||x>1400||y<-83||y>830)continue
  glass(t,j,x,y,w,w*.605,.28*cos(angle),paths[j].late?b:a,!paths[j].late)
 }
 lens(t+5.71,640,418,(193-k*55)*(1+3.25*dive),.78+.21*cos(t*2.53))
 if(dive>.18)luminous(640,524,610,'#64ffb4',.64*dive)
 flecks(t,122,1.38)
 grade()
 title('30 closing times. 30 rehearsals.',t,108,67)
}
function replay(t){
 station(t+.21);zoom(1.08+.053*t,690,494)
 grade(true)
 tag('REPLAY   /   GATES CLOSE AT '+stamp(early.close)+' PM',640,59,accent,'center',24)
 title(miss+' miss the trains.',t,139,68)
 overlay(ease((t-.61)/.4),()=>{
  rect(220,172,840,79,'#24182dea',12)
  text('Matches what happened last year.',640,227,43,amber,'center',560,'Plex')
 },15)
}
function minute(t){
 // Half-open cells. The 6 PM tick is the right edge, outside the 30 choices.
 heavens(t*.4);clockface(t*.29,240,144,124,-1);fill()
 rect(0,0,1280,720,'#140e21e3')
 const offset=85,w=37
 const f=film
 const pre=ease(t/.27),post=smooth((t-3.21)/.42)
 overlay(pre*(1-post),()=>{
  title('The trains need 11 minutes to cross.',t,99,58)
  text('The bridge floods at 6:00 PM.',640,166,40,amber,'center',500,'Plex')
 },12)
 overlay(post,()=>{
  text('In the replay, only '+stamp(fit.close)+' works.',640,98,60,C,'center',716)
  text('That assumes the last bus arrives at 5:48 again.',640,164,40,amber,'center',530,'Plex')
 },16)
 const a='#eda1c8',b='#9cc7f2'
 for(const [label,x,color] of [['Too early',351,a],['Too late',1036,b]]){
  overlay(ease((t-.3)/.41),()=>text(label,x,248,31,color,'center',604,'Plex'))
 }
 for(let j=0;j<paths.length;j++){
  const q=paths[j],v=ease((t-.018*j+.03)/.36)
  const x=offset+j*w,top=301-(q.fits?15:0),h=q.fits?78:48
  if(q.fits)luminous(x+w*.5,325,86,'#ffbc42',.58+.26*sin(t*3))
  rect(x,top+h*(1-v),w-4,h*v,q.fits?'#ffdb92':q.left?'#b86399':'#5687b7',5)
  if(v>.92){
   if(q.fits)text('✓',x+16.5,334,25,ink,'center',500,'Plex')
   else if(q.left){
    rect(x+13,311,7,7,'#ffe1ec',2);rect(x+10,320,13,12,'#ffe1ec',3);rect(x+11,329,4,10,'#ffe1ec');rect(x+18,329,4,10,'#ffe1ec')
   }else{
    for(let p=0;p<2;p++){const y=320+p*9;f.beginPath();f.moveTo(x+5,y);f.quadraticCurveTo(x+10,y-7,x+16,y);f.quadraticCurveTo(x+22,y+7,x+28,y);f.strokeStyle='#e0f5ff';f.lineWidth=2.5;f.stroke()}
   }
  }
 }
 tag('5:30',offset,392,C,'left',24);tag('6:00',offset+w*30,392,C,'right',24)
 const center=offset+w*18+w/2-2
 tag('5:48',center,398,amber,'center',29)
 overlay(ease((t-1.15)/.43),()=>{
  text('1-minute window',center,248,32,amber,'center',610,'Plex')
  hairline(center,254,center,276,amber+'ac',2)
 })
 overlay(ease((t-1.52)/.44),()=>{
  hairline(center-w,365,297,446,a+'85',1.8);hairline(center+w,365,1002,446,b+'85',1.8)
  hairline(center,410,640,448,amber+'ba',2.2)
  for(let k=-1;k<=1;k++){
   const q=paths[18+k],x=640+k*365,col=k===-1?a:k===1?b:amber
   rect(x-171,448,342,171,k?'#2b2038':'#4e2d3b',11)
   rect(x-161,448,322,3,col)
   text(stamp(q.close),x,523,56,col,'center',680)
   text(q.fits?'Across by '+stamp(q.finish):q.left?'Last bus shut out':'Flood at '+stamp(q.finish),x,579,34,C,'center',500,'Plex')
  }
 },12)

}
function crossing(t){
 const v=t*1.51
 vista(v,'fit');zoom(1.18-.054*t,618,423)
}
function parting(t){
 const settle=smooth((t-.11)/1.88),blink=smooth((t-1.73)/.46)
 heavens(t)
 zodiac(240,150,115,t*.15)
 pulseRing(t,240,156,124,1-settle)
 seer(t+6.1,240,128,.98,1-settle,1-blink,settle,1-settle)
 zoom(1+t*.049,640,391)
 flecks(t,91,.57);grade()
 title('Your messages hold clues, too.',t,101,63)
}
function closing(t){
 heavens(t*.54)
 zodiac(240,134,131,t*.091,60)
 fill()
 rect(0,0,1280,720,'#130e1eca');luminous(640,276,521,'#702957',.24)
 flecks(t*.5,110,.71)
 overlay(ease(t/.36),()=>text('Big decisions should happen twice.',640,212,66,C,'center',734),19)
 overlay(ease((t-.91)/.43),()=>text('Once in Rehearsal.',640,319,49,amber,'center',580,'Plex'),12)
 overlay(ease((t-1.63)/.41),()=>text('Once in real life.',640,387,49,amber,'center',580,'Plex'),12)
 overlay(ease((t-1.98)/.4),()=>{
  brand(503,522,.98)
  text('On your machine  ·  github.com/windoliver/rehearsal',640,591,31,C,'center',500,'Plex')
  tag('FICTIONAL STORY  /  SIMPLIFIED MODEL',640,673,'#c2abc8','center',17)
 },12)
}
function frame(T){
 const t=min(lengthSec-.0001,max(0,T)),i=scenes.findIndex(s=>s>t)-1,u=t-scenes[i]
 film.save();film.imageSmoothingEnabled=false;rect(0,0,1280,720,'#141116')
 switch(i){
 case 0:station(u);zoom(1+.038*u,666,525);grade(true);tag('LAST YEAR’S FLOOD',640,66,amber,'center',23)
  title(oldCount+' people missed the trains.',u,151,67);break
 case 1:windowView(u);zoom(1+.029*u);grade(true);title(oldCount+' seats went empty.',u,121,75);break
 case 2:vista(u*.88,'late');zoom(1.17-.044*u,640,440)
  overlay(1-smooth((u-2.34)/.55),()=>{grade(true);title('Tonight, 60,000 must cross this bridge.',u,115,60)});break
 case 3:waking(u);break
 case 4:flashback(u);break
 case 5:historic(u);break
 case 6:maya(u);break
 case 7:station(u,false,true);zoom(1.09+u*.058,710,448);grade(true);title('The gates shut eight minutes too soon.',u,125,61);break
 case 8:openMemories(u);break
 case 9:prism(u);break
 case 10:replay(u);break
 case 11:minute(u);break
 case 12:gateShot(u);break
 case 13:gateShot(u,true);break
 case 14:crossing(1.16+u*1.21);break
 case 15:windowView(u+.7,true);zoom(1.06+.111*u,640,419);break
 case 16:parting(u);break
 case 17:closing(u);break
 }
 for(const s of [10.45,14,17.15,26.55,34.25,46.25,56.75])if(abs(t-s)<.27)flare(.5+(t-s)/.54)
 if(abs(t-59)<.24)rect(0,0,1280,720,'rgba(18,14,28,'+(1-abs(t-59)/.24)+')')
 film.restore();return screen
}
