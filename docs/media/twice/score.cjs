// J.S. Bach, Prelude in C major BWV 846. Adapted from the 1866 Bach-Gesellschaft
// edition, ed. Franz Kroll (vol. XIV, printed pp. 3–4, IMSLP #02206).
// Broken chords are reduced to five notes per half measure. Dynamics,
// octave doublings, sustained strings, bell colours and pacing are for this film.
const groups=[
 [60,64,67,72,76],[60,62,69,74,77],[59,62,67,74,77],[60,64,67,72,76],
 [60,64,69,76,81],[60,62,66,69,74],[59,62,67,74,79],[59,60,64,67,72],
 [57,60,64,67,72],[50,57,62,66,72],[55,59,62,67,71],
 [55,58,64,67,73],[53,57,62,69,74],[53,56,62,65,71],[52,55,60,67,72],
 [52,53,57,60,65],[50,53,57,60,65],[43,50,55,59,65],[48,52,55,60,64],
 [48,55,58,60,64],[41,53,57,60,64],[42,48,57,60,63],[44,53,59,60,62],
 [43,53,55,59,62],[43,52,55,60,64],[43,50,55,60,65],[43,50,55,59,65],
 [43,51,57,60,66],[43,52,55,60,67],[43,50,55,60,65],[43,50,55,59,65],
 [36,48,55,58,64],
 [36,48,53,57,60,65,60,57,60,57,53,57,53,50,53,50],
 [36,47,67,71,74,77,74,71,74,71,67,71,62,65,64,62],
 [36,48,64,67,72]
]
function prelude(rate,N){
 const {sin,cos,PI,floor,max,min,pow,sqrt,exp}=Math
 const L=new Float32Array(N),R=new Float32Array(N)
 let seed=177
 const random=()=>((seed=seed*16807%2147483647)/2147483647)
 const impulse=(note,T,len,gain,kind=0,pan=0)=>{
  const w=440*pow(2,(note-69)/12)*2*PI/rate,base=floor(T*rate),N0=min(N-base,floor(rate*len))
  const a=gain*sqrt((1-pan)*.5),b=gain*sqrt((1+pan)*.5)
  const bell=kind===1,strings=kind===2
  const table=strings?[[1,1],[2,.52],[3,.28],[4,.14],[5,.085],[6,.063],[7,.035]]:bell?[[1,1],[2.003,.28],[3.011,.11],[4.078,.19],[6.006,.04]]:[[1,1],[2.0011,.36],[3.003,.16],[4.010,.074],[5.004,.044]]
  const params=table.map(([h,v],n)=>{
   const phi=random()*PI*2,u=w*h
   const tau=strings?0:(bell?.59:.92)*pow(2,(60-note)/50)/(1+n*.69)
   const damping=strings?1:exp(-1/(rate*tau))
   return [cos(phi)*v,sin(phi)*v,cos(u)*damping,sin(u)*damping]
  })
  const atk=rate*(strings?.27:bell?.004:.006),release=rate*(strings?.56:bell?.55:.27)
  for(let i=0;i<N0;i++){
   const f=i/rate
   let s=0
   for(let k=0;k<params.length;k++){
    const P=params[k],X=P[0],Y=P[1]
    s+=Y;P[0]=P[2]*X-P[3]*Y;P[1]=P[3]*X+P[2]*Y
   }
   let v=min(1,i/atk,(N0-i)/release)
   if(strings)v*=.94+.053*sin(11*f)+.024*sin(19*f)
   L[base+i]+=s*v*a;R[base+i]+=s*v*b
  }
 }
 const hits=[[0,.15],[4,6.65],[6,10.45],[10,17.15],[15,26.55],[20,34.6],[25,43.01],[28,48],[31,53.75],[33,57.3],[34,59.92],[35,64]]
 const pos=i=>{const j=hits.findIndex(([x])=>x>=i);if(!j)return hits[0][1]
  const [l,y]=hits[j-1],[r,z]=hits[j];return y+(z-y)*(i-l)/(r-l)}
 const pulse=[0,1,2,3,4,2,3,4,0,1,2,3,4,2,3,4]
 for(let m=0;m<35;m++){
  const chord=groups[m],start=pos(m),bar=pos(m+1)-start,ending=m===34
  const notes=m<32?pulse.map(j=>chord[j]):chord
  let energy=m<=3?.50:m<6?.73:m<9?.99:m<15?.48:m<20?.77:m<24?.58:m<28?.84:m<32?1.07:m===32?.85:m===33?.69:.84
  const hold=m<=3?.44:m<6?.92:m<9?1.22:m<15?.51:m<20?.92:m<24?.47:m<28?.96:m<32?1.15:.64
  for(let j=0;j<notes.length;j++){
   const n=notes[j],at=start+(ending?.028*j:bar*j/16)+.004*random()
   const level=(j%8===0?1:.72)*(random()*.095+.93)
   impulse(n,at,ending?4.1:1.18,level*.081*energy,0,(n-60)*.016)
   if(j%4===0||ending||m===6||m===7||m===28||m===29)
    impulse(n+12,at+.004,ending?3.85:1.61,.031*level*energy,1,j%3===0?-.5:.55)
  }
  const layer=m<32||ending?chord:[chord[0],chord[1],chord[2],chord[4]]
  for(let j=0;j<layer.length;j++){
   let n=layer[j]
   if(j===0&&n>=47)n-=12
   for(const side of [-1,1]){
    const gain=(j===0?.022:.0073)*hold
    impulse(n+side*.041,start+random()*.039,bar+.26,gain,2,side*(j===0?.18:.73))
   }
  }
 }
 // Stereo room and long diffused tail.
 for(const [delay,feedback,level] of [[.039,.46,.15],[.059,.46,.14],[.087,.51,.12],[.122,.51,.089],[.171,.46,.072],[.234,.35,.046]]){
  const len=floor(rate*delay),u=new Float32Array(len),v=new Float32Array(len+27)
  let l=0,r=0
  for(let i=0;i<N;i++){
   const a=i%len,b=i%v.length
   l+=.71*(u[a]-l);r+=.71*(v[b]-r)
   u[a]=L[i]+r*feedback;v[b]=R[i]+l*feedback
   L[i]+=level*l;R[i]+=level*r
  }
 }
 return [L,R]
}
module.exports=prelude
