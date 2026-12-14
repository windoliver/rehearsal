// Harbor City nonmusical foley. Filtered noise, rail joints, rain, crowd, gates and thunder.
const fs=require('node:fs')
let seed=110233
const rnd=()=>((seed=seed*16807%2147483647)/2147483647)*2-1
const rate=48000,N=rate*64,track=[new Float32Array(N),new Float32Array(N)]
const {sin,abs,min,max,exp,PI,floor}=Math
function noise(at,len,vol,high,low,attack,decay,pan=0,pulse=0){
 let l=0,h=0,m=0,a=1-exp(-2*PI*high/rate),b=1-exp(-2*PI*low/rate)
 let offset=floor(at*rate),end=min(N-offset,Math.floor(rate*len)),left=Math.sqrt((1-pan)*.5),right=Math.sqrt((1+pan)*.5)
 for(let i=0;i<end;i++){
  const t=i/rate,j=offset+i
  l+=a*(rnd()-l);h+=b*(l-h);m+=.00013*(rnd()-m)
  const e=min(1,t/attack,(len-t)/decay)
  const v=(l-h)*vol*e*(1+min(.38,max(-.38,m*28)))*(pulse?1+.47*sin(t*pulse*(1+.035*sin(t*2.1))):1)
  track[0][j]+=v*left;track[1][j]+=v*right
 }
}
function crash(s,v){
 noise(s,.19,1.05*v,2300,50,.005,.21)
 noise(s,1.22,4.3*v,117,25,.025,1.35)
 for(let j=0;j<10;j++)noise(s+.09+j*.162+.049*rnd(),1.25,.77*v,190,34,.09,1.29,rnd()*.85)
}
function splash(t,a=1,pan=0){
 noise(t,.39,.68*a,820,130,.04,.32,pan)
 noise(t+.09,.78,.215*a,5500,570,.12,.76,pan)
 for(let i=0;i<23;i++)noise(t+.14+.27*(rnd()+1),.064,.16*a,3000+1000*rnd(),800,.004,.062,rnd()*.8)
}
function surge(t,d,size=1,reverse=false){
  for(let j=0;j<7;j++){
    let k=j/6,pan=(k-.5)*1.56*(reverse?-1:1)
    noise(t+d*k*.64,d*.38,size*(.3-k*.17),400+2600*k,90+k*300,d*.145,d*.2,pan)
  }
  noise(t+d*.32,d*.72,1.58*size,120,31,d*.18,d*.32)
}
function rainBed(t,d,v){
 for(const p of [-.83,.83]){
   noise(t,d,.069*v,6000,1600,.18,1.6,p)
   noise(t,d,.22*v,720,100,.29,1.4,p)
   noise(t,d,.34*v,120,33,.51,1.4,p)
 }
 for(let i=0;i<d*55;i++)noise(t+(rnd()+1)*d*.5,.018+.014*rnd(),v*(.055+.032*rnd()),4100+rnd()*1300,480,.001,.028,rnd())
}
function heartbeat(t,v){
  noise(t,.18,1.9*v,108,28,.022,.13,-.07)
  noise(t+.175,.14,1.35*v,133,35,.018,.117,.09)
}
function rail(t,d,v,start=-.65,stop=.72){
 for(let j=0;j<7;j++){
  const tau=t+d*j*.122,pan=start+(stop-start)*j/6
  noise(tau,d*.27,v*1.15,152,30,d*.085,d*.17,pan,132)
  noise(tau,d*.24,v*.32,843,113,d*.072,d*.15,pan,164)
  noise(tau,d*.221,v*.12,3570,1070,d*.079,d*.13,pan)
 }
 let n=0
 for(let x=.07;x<d-.18;x+=.41+.01*rnd()){
  const p=start+(stop-start)*x/d
  for(const k of [0,.091]){
   noise(t+x+k,.06,v*.34,2140,263,.002,.061,p)
   noise(t+x+k,.14,v*1.32,366,75,.004,.136,p)
  }
 }
}
function door(t,v,p){
 noise(t,.68,v*.21,3200,526,.16,.45,p)
 noise(t+.12,.48,v*.46,1241,130,.064,.22,p,90)
 for(const k of [.54,.598]){noise(t+k,.136,.34*v,4750,293,.003,.131,p);noise(t+k,.26,1.65*v,337,51,.005,.29,p)}
}
function footsteps(t,n,v){
 for(let j=0;j<n;j++){
  const when=t+.215*j+.021*rnd()
  noise(when,.13,.75*v,365,52,.004,.116,-.3+j*.07)
  noise(when+.018,.08,v*.35,1250,120,.009,.07,-.3+j*.07)
 }
}
rainBed(0,10.72,.76);rainBed(13.99,6.29,.54);rainBed(19.9,4.64,.24)
rainBed(23.79,3.32,.65);rainBed(34.25,4.05,.78);rainBed(46.25,3.7,.22);rainBed(49.75,5.36,.69);rainBed(54.75,2.12,.24)
for(const [s,d,v] of [[.1,3.5,.45],[3.45,3.3,.63],[6.66,1.95,.4],[14.04,3.12,.32],[17.06,3.12,.48],[23.92,2.71,.32],[34.26,3.81,.42],[48.76,1.13,.23],[52.86,2.04,.66],[54.76,2.16,.33]])rail(s,d,v)
footsteps(.01,7,.47);footsteps(34.36,6,.44);footsteps(46.94,7,.23);footsteps(50.59,10,.55);footsteps(50.66,10,.37)
function catchGate(at,d,v){
 const latch=at+.217*d
 noise(at,d*.217,.18*v,1350,200,.037,.051,.32,110)
 noise(latch,.16,1.3*v,340,62,.002,.16,.17)
 noise(latch+.017,.11,.34*v,2980,292,.005,.092,.17)
 noise(latch+.06,d*.24,.27*v,605,173,.052,.09,.31,87)
 noise(at+d*.49,.25,.89*v,281,84,.005,.23,.49)
}
catchGate(46.25,2.52,.55);catchGate(49.75,3.25,1.05)
for(const [s,v] of [[.02,.46],[7.55,.74],[8.41,.53],[9.31,.21],[14.91,.26],[16.23,.23],[52.99,.32]])crash(s,v)
for(const [s,v,p] of [[.36,.61,.34],[17.14,.59,.33],[24.5,.37,.44],[34.25,.52,.43],[52.39,.37,.49]])door(s,v,p)
for(const [s,v] of [[1,.23],[6.88,.56],[7.81,.72],[8.44,1.13],[8.85,.75],[9.7,.49],[15.46,.45],[24.47,.31],[53.11,.44],[53.61,.56],[54.21,.42]])splash(s,v)
for(const s of [10.52,11.55,16.66,21.12,22.3,24.38,25.4,39.2,40.25,41.3,42.3,45.2,46.3,47.4,58.21])heartbeat(s,.47)
function tick(t,v){
 noise(t,.024,.42*v,3750,672,.001,.023,-.18);noise(t+.021,.066,.87*v,794,160,.003,.08,.18)
}
for(const s of [10.71,11.64,12.41,13.12,13.68,14.22,14.62,14.97,15.29,15.55,15.79,15.99,16.17,16.33,16.47,16.59,16.67,16.75,16.82,16.89,17.1,20.7,20.78,26.79,27.33,34.25,38.06,41.64,47.71,51.64,59,59.92,60.68])tick(s,s===20.7?1.04:.6)
for(let i=0;i<30;i++)noise(30.29+i*.041,.074,.117,4200,220,.006,.067,rnd()*.86)
for(const [s,d,v] of [[3.19,.62,.45],[6.26,.75,.52],[9.76,1.15,.76],[11.46,1.26,.49],[13.67,.67,.66],[14.24,2.19,.51],[16.71,.77,.65],[20.66,.59,.33],[23.71,.57,.26],[26,.91,.7],[29.7,.93,.71],[30.81,2.52,.45],[33.83,.95,.75],[37.62,.72,.41],[41,.77,.44],[45.76,1.09,.64],[49.52,.55,.48],[52.61,.86,.52],[54.37,.66,.35],[56.36,.8,.39],[58.52,.86,.26]])surge(s,d,v,s===14.24||s===34.1)
const prelude=require('./score.cjs')(rate,N)
let out=Buffer.alloc(N*4)
for(let i=0;i<N;i++)for(let k=0;k<2;k++){
 const mix=track[k][i]*.84+prelude[k][i]*1.27
 out.writeInt16LE(Math.round(Math.tanh(mix*1.29)*30100*min(1,(N-i)/47500)),i*4+k*2)
}
fs.writeFileSync('effects.raw',out)
