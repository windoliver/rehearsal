const {createCanvas}=require('@napi-rs/canvas'),{spawn}=require('node:child_process'),{once}=require('node:events'),fs=require('node:fs')
async function main(){
 await require('./fonts.cjs')()
 const run=new Function('canvas','make',[...['rules.js','art.js','rig.js','magic.js','gate.js','film.js'].map(f=>fs.readFileSync(f,'utf8')),'init(canvas,make);return frame'].join('\n'))
 const canvas=createCanvas(1920,1080);canvas.getContext("2d").scale(1.5,1.5);const frm=run(canvas,createCanvas)
 if(process.argv[2]!=='render'){
  const small=createCanvas(448,252),gg=small.getContext('2d')
  for(const k of process.argv.slice(2)){const t=Number(k);frm(t);gg.drawImage(canvas,0,0,448,252);fs.writeFileSync('i'+k+'.png',small.toBuffer('image/png'))}
  return
 }
 const fps=24
 const proc=spawn('ffmpeg',['-v','error','-y','-f','rawvideo','-s','1920x1080','-pix_fmt','rgba','-r','24','-i','pipe:0','-an','-vf','scale=out_color_matrix=bt709:out_range=tv,format=yuv420p','-colorspace','bt709','-color_trc','bt709','-color_primaries','bt709','-c:v','libx264','-threads','5','-preset','medium','-crf','22','-maxrate','4500k','-bufsize','8000k','-movflags','+faststart','storm-silent.mp4'],{stdio:['pipe','inherit','inherit']})
 const done=once(proc,'exit')
 for(let i=0;i<64*fps;i++){const f=frm(i/fps);if(!proc.stdin.write(f.data()))await once(proc.stdin,'drain');if(i%120===0)console.log(i/fps)}
 proc.stdin.end();if((await done)[0]!==0)throw Error('ffmpeg')
}
main().catch(e=>{console.error(e);process.exitCode=1})
