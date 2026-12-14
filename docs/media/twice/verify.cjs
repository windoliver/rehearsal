// Compare the files readers download with the current source after a rebuild.
const fs = require('node:fs')
const assert = require('node:assert/strict')
const { execFileSync } = require('node:child_process')
const { createCanvas } = require('@napi-rs/canvas')
const read = (f) => fs.readFileSync(f, 'utf8')
const run = (args, input) => execFileSync('ffmpeg', ['-v', 'error', '-xerror', ...args], {input, maxBuffer: 12 << 20})
const info = file => JSON.parse(execFileSync('ffprobe', [
  '-v', 'error', '-show_streams', '-of', 'json', file
])).streams

async function verify() {
  const [video, sound] = info('film.mp4')
  assert.equal(video.codec_name, 'h264')
  assert.equal(video.width, 1920)
  assert.equal(video.height, 1080)
  assert.equal(video.avg_frame_rate, '24/1')
  assert.equal(Number(video.nb_frames), 1536)
  assert.equal(sound.codec_name, 'aac')
  assert.equal(sound.channels, 2)
  assert.ok(Math.abs(Number(sound.duration) - 64) < 0.05)
  assert.ok(fs.statSync('film.mp4').size < 50_000_000)
  const [gif] = info('preview.gif')
  assert.equal(gif.codec_name, 'gif')
  assert.ok(Number(gif.nb_frames) > 1)
  const html = read('play.html')
  const source = ['rules.js','art.js','rig.js','magic.js','gate.js','film.js'].map(read).join('\n')
  assert.ok(html.includes(source + '\n' + read('page.js')), 'Offline demo is stale')
  const audio = html.match(/data:audio\/mp4;base64,([A-Za-z0-9+/=]+)/)
  assert.ok(audio, 'Missing embedded soundtrack')
  const digest = ['-map','0:a','-c:a','copy','-f','hash','-hash','sha256','-']
  // The M4A embeds its index after the samples, so FFmpeg needs a seekable file.
  const dir = fs.mkdtempSync(require('node:path').join(require('node:os').tmpdir(), 'twice-'))
  const track = require('node:path').join(dir, 'demo.m4a')
  try {
    fs.writeFileSync(track, Buffer.from(audio[1], 'base64'))
    assert.deepEqual(run(['-i','film.mp4', ...digest]), run(['-i',track, ...digest]))
  } finally {
    if (fs.existsSync(track)) fs.unlinkSync(track)
    fs.rmdirSync(dir)
  }
  await require('./fonts.cjs')()
  const canvas = createCanvas(1920,1080)
  canvas.getContext('2d').scale(1.5,1.5)
  const frame = new Function('canvas','make',source + '\ninit(canvas,make);return frame')(canvas,createCanvas)
  // Compare luma at a reduced size so video compression and font rasterization
  // differences are tolerated while a missing cut or a swapped shot still fails.
  const pixels = ['-frames:v','1','-vf','scale=480:270:flags=area,format=gray','-f','rawvideo','-']
  for (const second of [12, 25, 32, 36, 43, 48, 49.25, 50.5, 52.5, 55, 62]) {
    const saved = run(['-ss', String(second), '-i','film.mp4', ...pixels])
    const fresh = run(['-f','rawvideo','-s','1920x1080','-pix_fmt','rgba','-i','pipe:0', ...pixels],frame(second).data())
    assert.equal(saved.length, 480 * 270)
    const error = saved.reduce((sum, y, i) => sum + Math.abs(y - fresh[i]), 0) / saved.length
    assert.ok(error < 9, 'Film differs from render at ' + second + 's (' + error.toFixed(2) + ')')
  }
  console.log('PASS · 11 rendered scenes, 64s film, shared demo code and soundtrack, animated preview')
}
verify().catch(e => {console.error(e); process.exitCode = 1})
