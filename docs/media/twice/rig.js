// Pose tracks measured from the CC0 studio_64 2-bone mannequins in nb3-pixel-character-craft (8cacabad).
const track64={"step":[[6,-7,-2,8,0,-6],[7,-3,-4,5,1,-6],[6,5,-6,0,1,-6],[5,6,-3,-4,0,-6],[6,8,-3,-7,1,-6],[6,5,-2,-3,-1,-6],[5,-3,-4,2,-2,-6],[5,-4,-3,6,0,-6]],"wait":[[6,5,-3,-1,1,-6],[5,5,-3,-1,1,-6],[5,5,-3,-1,1,-6],[5,5,-3,-1,1,-6],[5,5,-4,-1,1,-6],[5,5,-3,-1,1,-6],[5,5,-3,-1,1,-6],[5,5,-3,-1,1,-6]],"beckon":[[10,4,-10,-1,-7,-11],[8,5,-10,-1,-7,-8],[10,0,-7,-4,-7,-7],[9,5,-10,0,-7,-8]]}
// One 64×64 side-facing pose, mirrored by the camera where needed.
// Root (32,58), 9 fps foot cycle, 5 fps wave, 6 fps idle.
function crewCell(t,id,pose='wait'){
 const walk=pose==='walk',wave=pose==='wave'||pose==='joy',actor=id>=2,maya=id===2
 const part=walk?track64.step:wave?track64.beckon:track64.wait,frame=floor(t*(walk?9:wave?5:6))%part.length
 const [head,ax,ay,bx,by,reach]=part[frame],bob=head-(wave?8:5)
 const colors=[
  ['#843732','#c85729','#ffb122','#fff3a5'],
  ['#682244','#a5264d','#e94461','#ffac83'],
  ['#7c2a40','#bc392d','#fc672e','#ffca79'],
  ['#243054','#2e6181','#36acca','#9de9f0']
 ][id]
 const [dark,lo,mid,hi]=colors
 const out='#221930',hair=id===0?'#693338':maya?'#552236':'#342239',skin=id===3?'#dc9069':'#ffba89',lit=id===3?'#ffbc82':'#ffdaa2'
 function stroke(x,y,X,Y,c,n){seg(x-floor(n/2),y-floor(n/2),X-floor(n/2),Y-floor(n/2),c,n)}
 function leg(side,X,Y,back){
  const base=walk?0:side*3
  let u=walk?X:base,w=walk?Y-max(ay,by):0
  u+=walk?side:side*2
  let k=(u+side*2)*.5+2+(w< -2?3:0),j=-11+bob+min(0,w*.36)
  for(const [color,width] of [[out,8],[back?'#3b2945':'#564266',6]]){
    stroke(side*3,-20+bob,k,j,color,width);stroke(k,j,u,w-4,color,width-1)
  }
  r(u-3,w-6,6,6,out);r(u-3,w-3,9,4,out);r(u-2,w-5,5,2,back?'#794c50':'#bb775a');r(u+1,w-2,4,1,'#925967')
  if(!back){r(k-2,j-2,5,3,'#856179');r(u-3,w-8,5,1,hi)}
 }
 leg(1,ax,ay,true);leg(-1,bx,by,false)
 at(0,bob,1,()=>{
  const u=walk?-bx*.79:0
  function arm(x,y,X,Y,back){
   const m=(x+X)/2+((Y< -30)?-3:0),j=(y+Y)/2+3
   for(const [c,w] of [[out,8],[back?lo:mid,6]]){
    stroke(x,y,m,j,c,w);stroke(m,j,X,Y,c,w-1)
   }
   r(m-3,j,6,2,hi);r(X-3,Y-3,7,6,out);r(X-2,Y-2,5,4,skin);r(X,Y-2,2,2,lit)
  }
  arm(5,-31,pose==='drive'?17:8-u,pose==='drive'?-26:-20,true)
  r(-9,-34,19,17,out);r(-8,-31,17,15,out);r(-8,-33,17,14,dark)
  r(-6,-32,14,11,mid);r(-4,-30,3,10,hi);r(6,-30,2,9,lo)
  r(-8,-24,17,3,hi);r(2,-32,2,16,out);r(1,-24,4,2,'#da937b')
  r(-9,-19,18,3,out);r(2,-19,3,2,'#fdc780')
  arm(-6,-30,wave?reach-6:pose==='drive'?8:-8+u,wave?-43+(reach+8)*2:pose==='drive'?-25:-20,false)
  // Hair, ear, cheek and paired 2 × 3 jewel eyes with individual catchlights.
  if(maya){
   r(-15,-49,9,10,out);r(-18,-44,8,10,out);r(-20,-38,8,4,out);r(-15,-45,4,9,hair);r(-13,-47,3,3,hi)
  }
  r(-9,-54,17,22,out);r(-11,-51,21,16,out);r(-12,-48,24,11,out)
  r(-9,-51,18,16,hair);r(-5,-46,15,11,skin);r(-4,-44,14,7,lit);r(-3,-35,10,2,skin)
  r(-6,-40,2,3,'#d57368')
  if(!actor){
   r(-11,-51,5,14,lo);r(-10,-48,4,10,mid);r(-7,-49,4,11,hair)
   r(9,-46,2,4,hair);r(-4,-50,13,4,hair);r(1,-46,3,2,hair)
   r(-9,-36,8,3,lo);r(-10,-37,6,2,hi)
  }else{r(-7,-50,10,9,hair);r(-5,-43,3,7,hair);r(3,-49,6,4,hair)}
  for(let x of [0,7]){
    const shut=sin(t*2.6+id)>.992
    r(x-1,-42,4,1,out);r(x,-41,2,shut?1:3,'#2a1b35')
    if(!shut){r(x,-39,2,1,id===3?'#295479':'#784056');r(x,-41,1,1,'#fffdf3')}
  }
  if(pose==='joy'){for(const x of [0,7]){r(x-1,-42,4,4,lit);r(x-1,-40,4,1,out);r(x,-41,2,1,out)};r(2,-37,4,1,out);r(3,-36,2,1,out)}
  r(-2,-38,3,1,'#f88d79');r(8,-38,2,1,'#f88d79')
  // Hood or a helmet with a distinct reflective stripe.
  r(-7,-57,14,4,out);r(-10,-54,20,7,out);r(-11,-52,22,5,out)
  r(-7,-56,14,4,lo);r(-9,-53,18,5,lo);r(-5,-55,10,6,mid);r(-2,-55,6,2,hi)
  r(-11,-50,21,3,mid);r(-11,-48,19,1,dark)
  if(actor){
    r(-11,-48,25,3,out);r(-10,-49,23,2,mid);r(3,-49,10,1,hi)
    r(1,-54,2,6,paper);r(-1,-52,6,2,paper)
    r(-11,-46,6,10,out);r(-10,-45,4,7,'#624657');r(-10,-43,2,3,hi)
    path(out,1,-8,-38,-5,-34,-1,-34)
  }else{r(-8,-50,7,2,hi); r(-10,-44,2,3,hi)}
 })
}
function person(x,y,t,id,pose='wave',size=1,facing=1){
 at(x,y,.51*size,()=>crewCell(t,id,pose),facing)
}
