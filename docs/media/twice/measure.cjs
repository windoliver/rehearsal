const {loadImage,createCanvas}=require('@napi-rs/canvas'),fs=require('node:fs')
;(async()=>{
const config={}
for(const [id,src,row,count] of [['step','studio_64/topdown4/walk',1,8],['wait','studio_64/topdown4/idle',1,8],['beckon','actions/uni_wave_beckon_skeleton',0,4]]){
const a=await loadImage('craft/mannequins/'+src+'.png'),g=createCanvas(a.width,a.height).getContext('2d');g.drawImage(a,0,0)
let result=[]
for(let i=0;i<count;i++){
 const d=g.getImageData(i*64,64*row,64,64).data
 const pix=(x,y)=>d[(y*64+x)*4]
 let foot=[],head=[],arm=[]
 for(let y=0;y<64;y++)for(let x=0;x<64;x++){
 const v=pix(x,y)
 if(v>144&&v<200&&y<23)head.push(y)
 if(y>40&&v>30)foot.push([x,y,v])
 if(v>30&&y<42&&y>=22)arm.push([x,y])
 }
 let l=foot.filter(q=>q[2]<125),r=foot.filter(q=>q[2]>205)
 function toe(set){
 if(!set.length)return [0,0]
 const mx=Math.max(...set.map(a=>a[1])),xs=set.filter(a=>a[1]>mx-4).map(a=>a[0])
 return [Math.round((Math.max(...xs)+Math.min(...xs))/2-32),mx-58]
 }
 const xx=arm.length?Math.min(...arm.map(a=>a[0]))-32:0
 result.push([Math.min(...head),...toe(l),...toe(r),xx])
}
config[id]=result
}
console.log(JSON.stringify(config))
const curr=fs.readFileSync('rig.js','utf8');fs.writeFileSync('rig.js','// Pose tracks measured from the CC0 studio_64 2-bone mannequins in nb3-pixel-character-craft (8cacabad).\nconst track64='+JSON.stringify(config)+'\n'+curr.slice(curr.indexOf('// One 64')))
})()
