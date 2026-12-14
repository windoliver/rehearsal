const {chromium}=require('playwright'),assert=require('node:assert/strict')
const fs=require('fs')
;(async()=>{
 const browser=await chromium.launch()
 try{
  const page=await browser.newPage({viewport:{width:720,height:405}})
  page.on('pageerror',err=>console.error('playback error',err.message))
  await page.setContent('<body style="margin:0"><video width="720" height="405" muted playsinline preload="auto" src="data:video/mp4;base64,'+fs.readFileSync('film.mp4').toString('base64')+'"></video></body>')
  const info=await page.evaluate(async()=>{
   const v=document.querySelector('video')
   if(!v)throw new Error('No video element')
   v.muted=true;v.pause()
   if(v.readyState<1)await new Promise((r,j)=>{v.onloadedmetadata=r;v.onerror=()=>j(v.error.message);setTimeout(()=>j('codec unavailable'),5000)})
   v.currentTime=37.5
   await new Promise(r=>v.onseeked=r)
   v.playbackRate=1;await v.play()
   const start=performance.now(),a=v.currentTime,b=v.getVideoPlaybackQuality()
   return new Promise((resolve,reject)=>{
    const frames=[]
    const watch=(w,meta)=>{try{
     if(meta.mediaTime>=57){
      const z=v.getVideoPlaybackQuality()
      v.pause()
      resolve({seconds:(performance.now()-start)/1000,media:v.currentTime-a,frames:z.totalVideoFrames-b.totalVideoFrames,dropped:z.droppedVideoFrames-b.droppedVideoFrames,rate:v.playbackRate,stills:frames})
      return
     }
     const target=[38.4,39.35,40.5,41.9,44.6,45.8,46.8,48.3,49.41,50.45,52,53.67,56][frames.length]
     if(target&&meta.mediaTime>=target){
      const c=document.createElement('canvas');c.width=416;c.height=234
      c.getContext('2d').drawImage(v,0,0,c.width,c.height)
      frames.push({sec:meta.mediaTime,data:c.toDataURL('image/png').split(',')[1]})
     }
     v.requestVideoFrameCallback(watch)
    }catch(e){reject(e)}}
    v.requestVideoFrameCallback(watch)
    setTimeout(()=>reject('timed out'),27000)
   })
  })
  for(const [i,img] of info.stills.entries())fs.writeFileSync('play'+i+'.png',Buffer.from(img.data,'base64'))
  delete info.stills
  console.log(info)
  assert.equal(info.rate,1);assert.ok(Math.abs(info.seconds-info.media)<1.1)
 }finally{await browser.close()}
})().catch(e=>{console.error(e);process.exitCode=1})
