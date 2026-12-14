const fs=require('node:fs'),{createCanvas}=require('@napi-rs/canvas')
const src=['art.js','rig.js'].map(f=>fs.readFileSync(f,'utf8')).join('\n')
const paint=new Function('canvas','id','pose',src+'\ng=canvas.getContext("2d");for(let i=0;i<8;i++) at(i*64+32,58,1,()=>crewCell((i+.05)/(pose==="wave"?5:9),id,pose))')
const proof=createCanvas(1024,512),p=proof.getContext('2d')
p.imageSmoothingEnabled=false;p.fillStyle='#382e49';p.fillRect(0,0,1024,512)
for(let i=0;i<4;i++){
 const strip=createCanvas(512,64);paint(strip,i,i<2?'wave':'walk')
 p.drawImage(strip,0,i*128,1024,128)
 fs.writeFileSync('actor'+i+'.png',strip.toBuffer('image/png'))
}
fs.writeFileSync('cast.png',proof.toBuffer('image/png'))
