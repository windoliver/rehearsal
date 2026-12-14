const fs=require('fs'),{createCanvas}=require('@napi-rs/canvas')
const run=new Function('make',['rules.js','art.js','rig.js','magic.js','gate.js','film.js'].map(f=>fs.readFileSync(f,'utf8')).join('\n')+`
const canvas=make(480,270);g=canvas.getContext("2d");return (t,energy)=>{
 heavens(t)
 zodiac(240,151,120,t*.21)
 seer(t,240,116,1,energy,energy,.12)
 return canvas
}`)
const paint=run(createCanvas)
for(const k of [0,.4,1,1.4]){
 const canvas=createCanvas(960,540),ctx=canvas.getContext("2d");ctx.imageSmoothingEnabled=false
 ctx.drawImage(paint(k,Math.min(1,k)),0,0,960,540)
 fs.writeFileSync("p"+k+".png",canvas.toBuffer("image/png"))
}
