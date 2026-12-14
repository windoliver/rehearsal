const el=s=>document.getElementById(s),put=(s,t)=>el(s).textContent=t
const playhead=el('foley'),range=el('slider')
const format=n=>n.toLocaleString('en-US')
let scenario='log',shift=0,selected,results,target,watching=false,motion=!matchMedia('(prefers-reduced-motion: reduce)').matches,started=0,now=0,playedAt=-1
init(el('scene'),(w,h)=>{const c=document.createElement('canvas');c.width=w;c.height=h;return c})
function pressed(s,state){el(s).setAttribute('aria-pressed',String(state))}
function message(){
 const past=scenario==='log'
 put('from',past?'MAYA  /  LAST FLOOD  /  '+stamp(last.ready)+' PM':'CITY TIMETABLE  /  '+stamp(last.scheduled)+' PM')
 put('quote',past?'“Last bus just arrived.”':'All buses due by 5:40 PM.')
 pressed('record',past);pressed('schedule',!past);pressed('delay',!!shift)
 put('delay',shift?'Buses 1 minute later · Undo':'What if the buses run 1 minute later?')
}
function refresh(){
 results=runAll({source:scenario,delay:shift})
 const matches=results.filter(k=>k.fits)
 const q=selected=results[+range.value-30]
 const lastAt=(scenario==='log'?last.ready:last.scheduled)+shift
 message()
 put('gate',stamp(q.close)+' PM')
 range.setAttribute('aria-valuetext',stamp(q.close)+' PM')
 put('count',matches.length+' OF 30 PLANS FIT'+(matches.length===1?'S':'')+'  /  '+(scenario==='log'?'LAST FLOOD':'TIMETABLE')+(shift?' + 1 MIN':''))
 let result=q.left?format(q.left)+' miss the trains.':q.late?'The bridge floods too soon.':'All 60,000 get across.'
 let why=q.left?'The last bus arrives at '+stamp(lastAt)+', '+(lastAt-q.close)+' min after the gates close.':q.late?'The trains need until '+stamp(q.finish)+'. The bridge floods at 6:00.':'The last bus arrives at '+stamp(lastAt)+'. The trains clear the bridge at '+stamp(q.finish)+'.'
 if(scenario==='log'&&!shift&&q.close===pastReport.closed&&q.left===pastReport.missed)why='Matches what happened last year. Maya arrived eight minutes after the gates closed.'
 if(q.fits&&matches.length===1)why='The window is one minute wide. This assumes the last bus arrives at 5:48 again.'
 if(!matches.length) why='The last bus arrives at '+stamp(lastAt)+'. Even then, the trains need until '+stamp(lastAt+stats.travel)+'.'
 put('result',result);put('why',why)
 target=!matches.length?'undo':q.fits?scenario==='timetable'?'log':'replay':matches[0].close
 put('try',target==='undo'?'Undo delay':target==='replay'?'Replay plan':target==='log'?'Use last flood':'Try '+stamp(target)+' PM')
 const cells=el('options').children
 results.forEach((p,i)=>{
  const k=cells[i]
  k.className=p.fits?'good':''
  k.setAttribute('aria-pressed',String(q===p));k.lastChild.textContent=p.fits?'All across':p.left?format(p.left)+' miss':'Too late'
  const tick=el('line').children[i];tick.className=(p.fits?'fit':p.left?'early':'late')+(q===p?' selected':'');tick.title=stamp(p.close)+' PM · '+k.lastChild.textContent
 })
 started=performance.now()/1000;now=motion?0:2.5;preview(now)
}
function preview(v){
 const q=selected
 let a,b
 if(q.left){
  if(v>4.25&&scenario==='log'&&!shift){maya((v-4.25)*1.25);return}
  station(v>4.25?v-4.25:min(v,3.7),false,v>4.25)
  a=format(q.left)+' miss the trains.'
  b='Last bus at '+stamp((scenario==='log'?last.ready:last.scheduled)+shift)+' PM'
 }else if(q.late){
  vista(min(v,3.5),'late')
  a='Too late to cross.'
  b='Crossing would take until '+stamp(q.finish)+' PM'
 }else{
  if(v<2.06)station(v*1.8,true)
  else if(v<6.35){crossing((v-2.06)*.765);return}
  else windowView(1.9+min(1.62,v-6.35),true)
  a='All 60,000 get across.'
  b='Across by '+stamp(q.finish)+' PM'
 }
 fill();if(v>=6.35&&q.fits)return;grade(true);tag('SIMULATION   /   CLOSE AT '+stamp(q.close)+' PM',640,68,accent,'center',25)
 text(a,640,148,68,C,'center',720)
 if(!q.fits||v<6.35)text(b,640,211,42,amber,'center',500,'Plex')
 if(v<.96&&motion)overlay(.63*(1-smooth(v/.96)),()=>{g.clearRect(0,0,480,270);zodiac(240,170,68+round(ease(v/.96)*117),-2*v);stardust(v*2,240,168,142,62);fill()})
}
for(const q of paths){
 el('line').appendChild(document.createElement('i'))
 const b=document.createElement('button'),info=document.createElement('span')
 b.append(stamp(q.close),info)
 b.onclick=()=>{range.value=q.close;refresh();el('stage').scrollIntoView({block:'start'})}
 el('options').appendChild(b)
}
logs.forEach((r,i)=>{
 const row=document.createElement('tr')
 for(const s of [i?'Buses '+i:'At station',format(r.count),stamp(r.scheduled),stamp(r.ready)]){const cell=document.createElement('td');cell.textContent=s;row.appendChild(cell)}
 el('history').appendChild(row)
})
range.oninput=refresh
el('reset').onclick=()=>{scenario='log';shift=0;range.value=40;refresh()}
el('schedule').onclick=()=>{scenario='timetable';refresh()}
el('record').onclick=()=>{scenario='log';refresh()}
el('delay').onclick=()=>{shift=1-shift;refresh()}
el('try').onclick=()=>{
 if(target==='undo')shift=0
 else if(target==='log')scenario='log'
 else if(target!=='replay')range.value=target
 else if(!motion){motion=true;motionIcon()}
 refresh()
}
el('compare').onclick=()=>{
 const c=el('choices')
 c.hidden=!c.hidden
 el('compare').setAttribute('aria-expanded',String(!c.hidden))
 put('compare',c.hidden?'Compare all 30 times ↓':'Hide comparison ↑')
 if(!c.hidden)c.scrollIntoView({block:'nearest'})
}
function motionIcon(){put('motion',motion?'Ⅱ':'▶');el('motion').setAttribute('aria-label',motion?'Pause animation':'Play animation')}
el('motion').onclick=()=>{
 motion=!motion;motionIcon()
 if(motion)started=performance.now()/1000-now
}
function displayMovie(){
 const tt=playhead.currentTime
 frame(tt);el('seek').value=tt;playedAt=tt
 put('current',floor(tt/60)+':'+String(floor(tt%60)).padStart(2,'0'))
 put('play',playhead.paused?playhead.ended?'Replay':'Play':'Pause')
}
function movie(on){
 watching=on
 document.body.classList.toggle('movie',on)
 el('tools').hidden=!on
 put('watch',on?'Back to choices':'▶  Watch film · 1:04')
 if(on){
  playhead.currentTime=0;displayMovie()
  playhead.play().catch(displayMovie)
  window.scrollTo(0,0)
 }else{
  playhead.pause();started=performance.now()/1000-now;preview(now)
 }
}
el('watch').onclick=()=>movie(!watching)
el('back').onclick=()=>movie(false)
el('play').onclick=()=>{if(playhead.paused)playhead.play().catch(displayMovie);else playhead.pause()}
for(const event of ['pause','play','ended'])playhead.addEventListener(event,()=>{if(watching)displayMovie()})
el('seek').oninput=()=>{playhead.currentTime=Number(el('seek').value);displayMovie()}
window.addEventListener('keydown',e=>{if(e.key==='Escape'&&watching)movie(false)})
let lastDraw=-999
function tick(ms){
 if(ms-lastDraw>=1000/30-1){
  if(watching){if(playhead.currentTime!==playedAt)displayMovie()}
  else if(motion){
   now=loop(ms/1000-started,selected.fits?9.6:selected.left?7.2:3.9)
   preview(now)
  }
  lastDraw=ms
 }
 requestAnimationFrame(tick)
}
motionIcon();refresh()
Promise.all(['700 40px Archivo','500 30px Plex','500 28px Mono'].map(font=>document.fonts.load(font))).then(()=>{if(watching)displayMovie();else preview(now)})
requestAnimationFrame(tick)
