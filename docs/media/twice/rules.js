// All records are fictional. Times are minutes after 5 pm. One closing rule across the network.
const logs = [
 {ready:30,scheduled:30,count:48000},
 ...[1700,1300,1400,1800,1200,1500,1600,1500].map((count,i)=>({count,ready:41+i,scheduled:33+i}))
]
const stats={lastClose:40,bridge:60,travel:11,seats:60000}
function stamp(t){return (5+Math.floor(t/60))+':'+String(t%60).padStart(2,'0')}
function runAll({source='log',delay=0,flood=stats.bridge,log=logs}={}){
 if(!['log','timetable'].includes(source)||!Number.isInteger(delay)||!Number.isInteger(flood))throw Error('Unknown input')
 if(!log.length||log.some(k=>![k.count,k.ready,k.scheduled].every(Number.isInteger)||k.count<=0)||log.reduce((a,b)=>a+b.count,0)!==stats.seats)throw Error('Incomplete city records')
 return Array.from({length:30},(_,i)=>{
  const close=30+i,finish=close+stats.travel
  const left=log.filter(k=>(source==='log'?k.ready:k.scheduled)+(k.ready===30?0:delay)>close).reduce((a,b)=>a+b.count,0)
  return {close,finish,left,aboard:stats.seats-left,fits:!left&&finish<flood,late:finish>=flood}
 })
}
if(typeof module!=='undefined'&&module.exports)module.exports={logs,stats,runAll,stamp}
