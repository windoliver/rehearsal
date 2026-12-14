const fs = require('node:fs')
const { GlobalFonts } = require('@napi-rs/canvas')
const w2 = require('wawoff2')
async function fonts() {
  const web = __dirname + '/node_modules/'
  for(const [f,alias] of [
    ['@fontsource-variable/archivo/files/archivo-latin-wght-normal.woff2','Archivo'],
    ...[400,500,600].map(w=>['@fontsource/ibm-plex-sans/files/ibm-plex-sans-latin-'+w+'-normal.woff2','Plex']),
    ['@fontsource/ibm-plex-mono/files/ibm-plex-mono-latin-500-normal.woff2','Mono']
  ]) {
    const file=fs.readFileSync(web+f)
    GlobalFonts.register(Buffer.from(await w2.decompress(file)),alias)
  }
}
module.exports=fonts
