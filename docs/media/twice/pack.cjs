const fs=require('node:fs'),read=f=>fs.readFileSync(f,'utf8'),web=__dirname
const fonts=[['@fontsource-variable/archivo','Archivo','100 900','wght'],['@fontsource/ibm-plex-sans','Plex','400','400'],['@fontsource/ibm-plex-sans','Plex','500','500'],['@fontsource/ibm-plex-sans','Plex','600','600'],['@fontsource/ibm-plex-mono','Mono','500','500']]
const css=fonts.map(([p,font,weight,k])=>{
 const data=fs.readFileSync(web+'/node_modules/'+p+'/files/'+p.split('/')[1]+'-latin-'+k+'-normal.woff2')
 return '@font-face{font-family:'+font+';font-weight:'+weight+';src:url(data:font/woff2;base64,'+data.toString('base64')+') format("woff2")}'
}).join('\n')
const license=[...new Set(fonts.map(f=>f[0]))].map(p=>'<!-- '+read(web+'/node_modules/'+p+'/LICENSE').replaceAll('--','- -')+' -->').join('\n')
const html=read('index.html').replace('/*FONT*/',()=>css).replace('/*STYLE*/',()=>read('page.css')).replace('<!--STAMP-->',()=>read(web+'/stamp.svg')).replace('AUDIOFILE',()=>fs.readFileSync('effects.m4a').toString('base64')).replace('/*SCRIPT*/',()=>['rules.js','art.js','rig.js','magic.js','gate.js','film.js','page.js'].map(read).join('\n')).replace('<!--LICENSES-->',()=>license)
fs.writeFileSync('play.html',html)
