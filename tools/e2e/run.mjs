// End-to-end test: a host and a friend play a whole game in two headless
// browsers, against a real host program.
//
// Needs Linux with PulseAudio (tools/e2e/setup-audio.sh), ffmpeg, espeak-ng,
// Playwright with Chromium, a built host program and a test clip from
// tools/make_test_clip.py. The friend joins from 10.99.0.1, an address on
// this machine that is not loopback, so the host program treats it as a
// friend: add it once with `ip addr add 10.99.0.1/32 dev lo`.
//
//   node tools/e2e/run.mjs TEST_CLIP_FOLDER OUTPUT_FOLDER [MODEL_FILE]
//
// MODEL_FILE, if given, is copied in so the voice model is not downloaded.
// Writes screenshots, screen recordings and the exported dub to OUTPUT_FOLDER.

import { createRequire } from 'node:module'
import { spawn, execFileSync } from 'node:child_process'
import fs from 'node:fs'
import path from 'node:path'
import os from 'node:os'

const require = createRequire(import.meta.url)
const { chromium } = require('playwright')

const [clipDir, outDir, modelFile] = process.argv.slice(2)
if (!clipDir || !outDir) {
  console.error('usage: run.mjs TEST_CLIP_FOLDER OUTPUT_FOLDER [MODEL_FILE]')
  process.exit(2)
}
const repo = path.resolve(path.dirname(new URL(import.meta.url).pathname), '../..')
const PORT = 7990
const FRIEND_ADDRESS = '10.99.0.1'
fs.mkdirSync(outDir, { recursive: true })
const truth = JSON.parse(fs.readFileSync(path.join(clipDir, 'test-clip-lines.json'), 'utf8'))

const failures = []
function check(ok, what) {
  console.log(`${ok ? 'PASS' : 'FAIL'} ${what}`)
  if (!ok) failures.push(what)
}

// The host program, with its own data folder.
const data = fs.mkdtempSync(path.join(os.tmpdir(), 'opendub-e2e-'))
if (modelFile) {
  fs.mkdirSync(path.join(data, 'models'), { recursive: true })
  fs.copyFileSync(modelFile, path.join(data, 'models', 'Kim_Vocal_2.onnx'))
}
const host = spawn(path.join(repo, 'target/release/opendub'), ['--data', data, '--port', String(PORT)], { stdio: ['ignore', 'inherit', 'inherit'] })
await new Promise((r) => setTimeout(r, 1000))

// The "players" in the second round: each line spoken by a different voice.
const performerDir = path.join(data, 'performers')
fs.mkdirSync(performerDir)
const performerVoices = { alice: 'en-us+m7', bob: 'en-gb+f4' }
for (const [i, line] of truth.lines.entries()) {
  const raw = path.join(performerDir, `${i}.raw.wav`)
  execFileSync('espeak-ng', ['-v', performerVoices[line.character], '-s', '165', '-p', '70', '-w', raw, line.text])
  // Trim espeak's leading silence so the voice starts on cue.
  execFileSync('ffmpeg', ['-v', 'error', '-y', '-i', raw, '-af', 'silenceremove=start_periods=1:start_threshold=-45dB', '-ar', '44100', path.join(performerDir, `${i}.wav`)])
}

async function browser(name, sink) {
  const b = await chromium.launch({
    channel: 'chromium',
    ignoreDefaultArgs: ['--mute-audio'],
    args: ['--use-fake-ui-for-media-stream', '--autoplay-policy=no-user-gesture-required'],
    env: { ...process.env, PULSE_SINK: `loop${sink}`, PULSE_SOURCE: `mic${sink}` },
    proxy: process.env.HTTPS_PROXY ? { server: process.env.HTTPS_PROXY, bypass: `${FRIEND_ADDRESS},localhost,127.0.0.1` } : undefined,
  })
  const context = await b.newContext({
    ignoreHTTPSErrors: true,
    viewport: { width: 1280, height: 800 },
    deviceScaleFactor: 1,
    recordVideo: { dir: path.join(outDir, `video-${name}`), size: { width: 1280, height: 800 } },
  })
  context.setDefaultTimeout(20000)
  const page = await context.newPage()
  page.on('pageerror', (e) => console.log(`[${name} page error]`, e.message))
  page.on('console', (m) => m.type() === 'error' && console.log(`[${name} console]`, m.text()))
  // Performer voices, served to the page from disk.
  await page.route('**/__performer/*', (route) => {
    const file = path.join(performerDir, path.basename(new URL(route.request().url()).pathname))
    route.fulfill({ path: file, contentType: 'audio/wav' })
  })
  return { b, context, page }
}

async function shot(page, name) {
  await page.screenshot({ path: path.join(outDir, `${name}.png`) })
}

async function join(page, url, name) {
  await page.goto(url)
  await page.getByPlaceholder('Your name').fill(name)
  if (name === 'Robin') await page.waitForTimeout(600).then(() => shot(page, '0-join'))
  await page.getByRole('button', { name: 'Join' }).click()
  await page.getByRole('heading', { name: 'Players' }).waitFor()
}

/** Opens a line in the editor's list, unless it is open already. */
const openLine = async (line) => (await line.evaluate((e) => e.classList.contains('selected'))) || line.click({ position: { x: 20, y: 12 } })

async function calibrate(page) {
  await page.getByRole('button', { name: /Sound check/ }).first().click()
  await page.getByRole('button', { name: 'Start' }).click()
  await page.getByText(/All set|only heard you|uneven|did not start/).waitFor({ timeout: 30000 })
  const text = await page.locator('.modal').innerText()
  const ms = Number(text.match(/Your delay: (\d+) ms/)?.[1] ?? NaN)
  await page.getByRole('button', { name: /Done|Close/ }).click()
  return ms
}

const A = await browser('host', 'A')
const B = await browser('friend', 'B')
const hostPage = A.page
const friendPage = B.page
let clipId = ''

try {
  // Joining and calibrating.
  await join(hostPage, `https://localhost:${PORT}`, 'Hosty')
  await join(friendPage, `https://${FRIEND_ADDRESS}:${PORT}`, 'Robin')
  const [hostDelay, friendDelay] = await Promise.all([calibrate(hostPage), calibrate(friendPage)])
  console.log(`calibrated: host ${hostDelay} ms, friend ${friendDelay} ms`)
  check(hostDelay > 0 && hostDelay < 400 && friendDelay > 0 && friendDelay < 400, 'both players calibrate')
  check(await friendPage.getByText('Waiting for the host to choose a clip').isVisible(), 'the friend is not the host')

  // Importing.
  await hostPage.locator('input[type=file][accept^="video"]').setInputFiles(path.join(clipDir, 'test-clip.mp4'))
  await hostPage.getByRole('button', { name: 'Play this clip' }).waitFor({ timeout: 60000 })
  await shot(hostPage, '1-lobby-after-import')
  check(true, 'the host imports a video')

  // Editing: separate voices, find the lines, name the characters.
  await hostPage.getByRole('button', { name: 'Edit' }).first().click()
  await hostPage.getByRole('button', { name: 'Isolate voices' }).click()
  await hostPage.getByText('Voices isolated').waitFor({ timeout: 240000 })
  await hostPage.getByText(/^Speech model/).click()
  await hostPage.getByRole('button', { name: 'Only find where people speak' }).click()
  await hostPage.locator('.line').first().waitFor()
  const found = await hostPage.locator('.line').count()
  check(found >= 4 && found <= 6, `finding lines finds the speech (${found} lines; the clip has 4, one with a pause)`)
  // A second character, then names.
  await hostPage.getByRole('button', { name: /^Characters/ }).click()
  await hostPage.getByRole('button', { name: 'Add a character' }).click()
  const characters = hostPage.locator('.editor .character')
  await characters.nth(0).locator('input.grow').fill('Alice')
  await characters.nth(1).locator('input.grow').fill('Bob')
  // Pictures of the characters from the video.
  const video = hostPage.locator('.editor video')
  for (const [i, at] of [[0, 3], [1, 6.5]]) {
    await video.evaluate((v, t) => new Promise((r) => { v.onseeked = r; v.currentTime = t }), at)
    await characters.nth(i).getByRole('button', { name: /Picture from frame/ }).click()
    await hostPage.getByRole('button', { name: 'Use this picture' }).click()
    await hostPage.waitForTimeout(500)
  }
  // Give each line its character and text, from what the clip really says.
  await hostPage.getByRole('button', { name: /^Lines/ }).click()
  const lines = hostPage.locator('.line')
  for (let i = 0; i < (await lines.count()); i++) {
    const line = lines.nth(i)
    await openLine(line)
    const start = Number(await line.getAttribute('data-start'))
    const real = truth.lines.reduce((best, l) => (Math.abs(l.start - start) < Math.abs(best.start - start) || (start >= l.start && start <= l.end) ? l : best))
    await line.getByRole('button', { name: real.character === 'alice' ? 'Alice' : 'Bob', exact: true }).click()
    await line.locator('textarea').fill(real.text)
  }
  await hostPage.getByRole('button', { name: /Scene cut/ }).click()
  await shot(hostPage, '2-editor')
  await hostPage.getByRole('button', { name: 'Save', exact: true }).click()
  await hostPage.getByRole('button', { name: 'Saved' }).waitFor()
  await hostPage.getByRole('button', { name: '← Back' }).click()
  check(true, 'the host edits the clip')

  // Casting.
  await hostPage.getByRole('button', { name: 'Play this clip' }).click()
  await friendPage.getByRole('heading', { name: 'Characters' }).waitFor()
  await hostPage.locator('.chip', { hasText: 'Hosty' }).dragTo(hostPage.locator('.character', { hasText: 'Alice' }))
  await friendPage.locator('.character', { hasText: 'Alice' }).locator('.cast', { hasText: 'Hosty' }).waitFor()
  await friendPage.locator('.character', { hasText: 'Bob' }).getByRole('button', { name: "I'll voice this" }).click()
  await friendPage.locator('.character', { hasText: 'Bob' }).locator('.cast', { hasText: 'Robin' }).waitFor()
  await shot(friendPage, '3-lobby-friend')
  await hostPage.getByRole('button', { name: 'Start recording' }).click()
  await friendPage.getByRole('heading', { name: 'Your lines' }).waitFor()
  check(true, 'players are cast and recording starts')

  // Round 1: each player's microphone hears the original line (the guide is
  // on), so the takes must line up with the original exactly.
  async function recordAll(page, { guide, perform }) {
    await page.getByLabel(guide ? 'Everything' : 'All but my character', { exact: true }).check()
    const takes = page.locator('.take')
    const count = await takes.count()
    for (let i = 0; i < count; i++) {
      const take = takes.nth(i)
      const text = (await take.locator('.text').innerText()).trim()
      const index = truth.lines.findIndex((l) => l.text === text)
      await take.getByRole('button', { name: /Record|Try again/ }).click()
      if (i === 0 && page === friendPage && perform) {
        // The friend chose a 5 second lead-in: the clip starts that far back.
        await page.waitForTimeout(700)
        const at = await page.locator('.record video').evaluate((v) => v.currentTime)
        const want = Math.max(0, truth.lines[index].start - 5)
        console.log(`  lead-in: playing at ${at.toFixed(2)}s, line at ${truth.lines[index].start.toFixed(2)}s`)
        check(Math.abs(at - (want + 0.4)) < 0.6, `the player's own lead-in is used (from ${want.toFixed(2)}s)`)
      }
      if (i === 0 && page === friendPage && !perform) {
        // The countdown dial, part way through a second.
        await page.locator('.dial').waitFor({ timeout: 15000 })
        await page.waitForTimeout(400)
        await shot(page, '4-countdown-friend')
      }
      if (perform) {
        // Speak (play the performer's voice) when the line's cue comes up.
        await page.locator('.count', { hasText: 'Now' }).waitFor({ timeout: 15000 })
        await page.evaluate(async (url) => {
          const ctx = (window.__performerContext ??= new AudioContext())
          const data = await (await fetch(url)).arrayBuffer()
          const source = ctx.createBufferSource()
          source.buffer = await ctx.decodeAudioData(data)
          source.connect(ctx.destination)
          source.start()
        }, `/__performer/${index}.wav`)
      }
      await page.locator('.rec').waitFor({ state: 'detached', timeout: 30000 })
      await take.locator('.score').waitFor({ timeout: 15000 }).catch(() => {})
    }
    return count
  }
  const [hostLines, friendLines] = await Promise.all([
    recordAll(hostPage, { guide: true, perform: false }),
    recordAll(friendPage, { guide: true, perform: false }),
  ])
  await shot(friendPage, '4-recording-friend')
  check(hostLines > 0 && friendLines > 0, `both players have lines (host ${hostLines}, friend ${friendLines})`)

  // How far off is each take? The lag that best lines up the envelopes.
  const manifestLines = await hostPage.evaluate(async () => {
    const id = document.querySelector('video').src.split('/clips/')[1].split('/')[0]
    const m = await (await fetch(`/clips/${id}/manifest.json`, { cache: 'no-store' })).json()
    return { id, lines: m.lines }
  })
  clipId = manifestLines.id
  let worst = 0
  for (const line of manifestLines.lines) {
    const c = await hostPage.evaluate(async (id) => (await fetch(`/api/compare/${id}`)).json(), line.id)
    let best = { r: -2, lag: 0 }
    for (let lag = -30; lag <= 30; lag++) {
      let sxy = 0, sx = 0, sy = 0, sxx = 0, syy = 0, n = 0
      for (let i = 0; i < c.reference.length; i++) {
        const j = i + lag
        if (j < 0 || j >= c.take.length) continue
        const x = c.reference[i], y = c.take[j]
        sxy += x * y; sx += x; sy += y; sxx += x * x; syy += y * y; n++
      }
      const r = (n * sxy - sx * sy) / Math.sqrt((n * sxx - sx * sx) * (n * syy - sy * sy))
      if (r > best.r) best = { r, lag }
    }
    console.log(`  line at ${line.start.toFixed(2)}s: off by ${best.lag * 10} ms, score ${c.score}`)
    worst = Math.max(worst, Math.abs(best.lag * 10))
  }
  // On a quiet machine this is 0 to 30 ms. A busy one (two browsers drawing
  // without a graphics card) swings by tens of milliseconds between runs.
  check(worst <= 80, `takes line up with the clip (worst ${worst} ms off)`)

  // Round 2: retake every line in another voice, as real players would.
  await friendPage.getByLabel('Lead-in').selectOption('5')
  await friendPage.getByLabel('Run-out').selectOption('2')
  await Promise.all([recordAll(hostPage, { guide: false, perform: true }), recordAll(friendPage, { guide: false, perform: true })])
  check(await friendPage.locator('.take .score').count() > 0, 'takes show a score out of 100')
  await shot(hostPage, '5-recording-host')
  check(true, 'players retake their lines')

  // Watching.
  await hostPage.getByRole('button', { name: 'Finish and watch' }).click()
  const playButton = hostPage.getByRole('button', { name: '▶ Play', exact: true })
  await playButton.waitFor({ timeout: 60000 })
  await friendPage.locator('.watch .state').waitFor()
  await hostPage.getByText('Loading the dub…').waitFor({ state: 'detached' })
  await friendPage.getByText('Loading the dub…').waitFor({ state: 'detached' })
  const seekWidths = (p) => p.locator('.scrub').evaluate((e) => e.getBoundingClientRect().width)
  const widths = await Promise.all([hostPage, friendPage].map(seekWidths))
  await playButton.click()
  // Everyone starts together straight away, with no countdown.
  await friendPage.waitForTimeout(1200)
  check((await friendPage.locator('.watch .dial').count()) === 0, 'watching starts with no countdown')
  const started = await friendPage.locator('.watch video').evaluate((v) => v.currentTime)
  check(started > 0.3 && started < 1.2, `the friend's video starts within a moment (${started.toFixed(2)}s in after 1.2 s)`)
  const steps = []
  let last = await friendPage.locator('.watch video').evaluate((v) => v.currentTime)
  for (let i = 0; i < 20; i++) {
    const t0 = Date.now()
    await hostPage.waitForTimeout(300)
    widths.push(...(await Promise.all([hostPage, friendPage].map(seekWidths))))
    const t = await friendPage.locator('.watch video').evaluate((v) => v.currentTime)
    steps.push(t - last - (Date.now() - t0) / 1000)
    last = t
  }
  const worstStep = Math.max(...steps.map(Math.abs))
  check(worstStep < 0.12, `the friend's video plays smoothly, no jumps (worst ${Math.round(worstStep * 1000)} ms off a steady pace)`)
  const hostW = widths.filter((_, i) => i % 2 === 0), friendW = widths.filter((_, i) => i % 2 === 1)
  const spread = (w) => Math.max(...w) - Math.min(...w)
  check(spread(hostW) < 0.5 && spread(friendW) < 0.5, `the seek bar keeps its size while playing (${spread(hostW)}, ${spread(friendW)} px)`)
  check(await hostPage.locator('.watch .score').count() > 0, 'the watch page shows scores')
  const times = await Promise.all([hostPage, friendPage].map((p) => p.locator('.watch video').evaluate((v) => v.currentTime)))
  console.log(`  six seconds in: host at ${times[0].toFixed(3)}s, friend at ${times[1].toFixed(3)}s`)
  check(Math.abs(times[0] - times[1]) < 0.15 && times[0] > 3, 'host and friend watch in step')
  await shot(friendPage, '6-watching-friend')
  await hostPage.waitForTimeout(13000)

  // Export.
  const response = await hostPage.request.get(`https://localhost:${PORT}/api/export`)
  fs.writeFileSync(path.join(outDir, 'dub.mp4'), await response.body())
  const duration = Number(execFileSync('ffprobe', ['-v', 'error', '-show_entries', 'format=duration', '-of', 'csv=p=0', path.join(outDir, 'dub.mp4')]))
  check(response.ok() && Math.abs(duration - 20) < 0.5, `the dub exports as a video (${duration.toFixed(1)} s)`)

  // Export with every extra, through the panel under the video.
  await hostPage.getByRole('button', { name: 'Download the video…' }).click()
  await hostPage.getByRole('button', { name: /Title and names/ }).click()
  await hostPage.locator('.export .names').getByLabel('Title', { exact: true }).fill('Test Night')
  await hostPage.getByLabel('Name for Alice').fill('Alicia')
  await hostPage.getByLabel('Who played Bob').fill('Robin the Great')
  await hostPage.getByLabel(/Subtitles on the picture/).check()
  await hostPage.locator('.export select').selectOption('both')
  await hostPage.getByLabel('White with an outline').check()
  await hostPage.locator('.export .names').scrollIntoViewIfNeeded()
  await shot(hostPage, '9-export-names')
  await hostPage.getByLabel(/Opening cast card/).check()
  await hostPage.locator('.export .preview img').waitFor({ timeout: 30000 })
  check(true, 'the opening card shows a preview')
  await hostPage.getByLabel('A line under the title').fill('A test night production')
  await hostPage.getByLabel(/Cross-fade: the card dissolves/).check()
  await hostPage.waitForTimeout(1500)
  await hostPage.getByLabel(/End credits/).check()
  await hostPage.getByLabel(/Your text above the cast/).fill('A test night\nwith friends')
  await hostPage.getByLabel(/Your text below the cast/).fill('Thanks for watching!')
  await hostPage.locator('.export .speed input[type=range]').fill('2')
  await hostPage.getByLabel(/Show "Dubbed with OpenDubOnline"/).uncheck()
  await shot(hostPage, '9-export-panel')
  const downloading = hostPage.waitForEvent('download', { timeout: 180000 })
  await hostPage.getByRole('button', { name: 'Make and download' }).click()
  const download = await downloading
  const extras = path.join(outDir, 'dub-extras.mp4')
  await download.saveAs(extras)
  const extrasLength = Number(execFileSync('ffprobe', ['-v', 'error', '-show_entries', 'format=duration', '-of', 'csv=p=0', extras]))
  check(extrasLength > 20 + 3 + 5 && extrasLength < 20 + 10 + 30, `the video with extras has an intro and credits (${extrasLength.toFixed(1)} s)`)
  check(/^Test Night.*\.mp4$/.test(download.suggestedFilename()), `it downloads under the new title as ${download.suggestedFilename()}`)
  for (const [t, name] of [[2, 'intro'], [8, 'subtitles'], [extrasLength - 4, 'credits']]) {
    execFileSync('ffmpeg', ['-v', 'error', '-y', '-ss', String(t), '-i', extras, '-frames:v', '1', path.join(outDir, `9-extras-${name}.png`)])
  }

  // What the host keeps on disk: readable names, FLAC rather than WAV.
  const files = []
  const walk = (dir) => {
    for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
      const p = path.join(dir, e.name)
      if (e.isDirectory()) { if (e.name !== 'performers') walk(p) } else files.push(path.relative(data, p))
    }
  }
  walk(data)
  check(files.includes('README.txt'), 'the data folder has a README')
  check(!files.some((f) => f.endsWith('.wav')), `no WAV files are kept (${files.filter((f) => f.endsWith('.wav')).join(', ')})`)
  const takeFiles = files.filter((f) => /dubs\/dub-1\/takes\/\d\d .+ \[[^\]]+\]\.flac$/.test(f))
  check(takeFiles.length === manifestLines.lines.length, `takes are kept as named FLAC files (${takeFiles[0]})`)
  check(files.some((f) => /^clips\/[a-z0-9-]+\/original\.flac$/.test(f)), 'clips are kept in folders named after them')

  // Saved dubs. Back in the lobby, the dub just made is kept.
  await hostPage.getByRole('button', { name: 'Back to the lobby' }).click()
  const dubCard = (page, name) => page.locator('.dub', { hasText: name })
  await dubCard(hostPage, 'Dub 1').waitFor()
  const total = manifestLines.lines.length
  check((await dubCard(hostPage, 'Dub 1').innerText()).includes(`${total} of ${total} lines`), 'the first dub is saved with every line')

  // Redo Bob in a new dub, keeping Alice's takes.
  await dubCard(hostPage, 'Dub 1').getByRole('button', { name: /Redo some characters/ }).click()
  await dubCard(hostPage, 'Dub 1').getByLabel(/Keep Bob/).uncheck()
  await dubCard(hostPage, 'Dub 1').getByRole('button', { name: 'Make the new dub' }).click()
  await dubCard(hostPage, 'Dub 2').locator('.badge', { hasText: 'Recording into this' }).waitFor()
  await friendPage.getByText('Recording into: Dub 2').waitFor()
  check((await hostPage.locator('.character', { hasText: 'Alice' }).innerText()).includes('recorded by Hosty'), "the new dub keeps Alice's takes")
  await shot(hostPage, '8-dubs-lobby')
  await hostPage.getByRole('button', { name: 'Record into Dub 2' }).click()
  await friendPage.getByRole('heading', { name: 'Your lines' }).waitFor()
  await hostPage.getByRole('heading', { name: 'Your lines' }).waitFor()
  await hostPage.waitForFunction((n) => document.querySelectorAll('.take .score').length === n, hostLines, { timeout: 5000 }).catch(() => {})
  const friendTodo = await friendPage.locator('.take .badge', { hasText: 'To do' }).count()
  const hostKept = await hostPage.locator('.take .score').count()
  check(friendTodo === friendLines && hostKept === hostLines, `Bob starts over and Alice's takes are there (${friendTodo} to do, ${hostKept} kept)`)
  // Removing a take.
  hostPage.once('dialog', (d) => d.accept())
  await hostPage.locator('.take').first().getByRole('button', { name: /Remove take/ }).click()
  await hostPage.locator('.take .badge', { hasText: 'To do' }).waitFor()
  check((await hostPage.locator('.take .score').count()) === hostLines - 1, 'a take can be removed')
  await friendPage.locator('.take').first().getByRole('button', { name: /Record|Try again/ }).click()
  await friendPage.locator('.rec').waitFor({ state: 'detached', timeout: 30000 })
  await friendPage.locator('.take .score').first().waitFor({ timeout: 15000 })
  await hostPage.getByRole('button', { name: 'Finish and watch' }).click()
  await hostPage.getByRole('button', { name: '▶ Play', exact: true }).waitFor({ timeout: 60000 })
  await hostPage.getByRole('button', { name: 'Back to the lobby' }).click()
  await dubCard(hostPage, 'Dub 2').waitFor()
  const dub1 = await dubCard(hostPage, 'Dub 1').innerText()
  const dub2 = await dubCard(hostPage, 'Dub 2').innerText()
  console.log(`  ${dub1.split('\n').join(' | ')}\n  ${dub2.split('\n').join(' | ')}`)
  check(dub1.includes(`${total} of ${total} lines`) && dub2.includes(`${hostLines} of ${total} lines`), 'both dubs are kept, the first unchanged')

  // A fresh start: no takes at all, and an empty dub is not kept.
  await hostPage.getByRole('button', { name: /New dub/ }).click()
  await hostPage.getByRole('button', { name: 'Start recording a new dub' }).click()
  await hostPage.getByRole('heading', { name: 'Your lines' }).waitFor()
  check((await hostPage.locator('.take .score').count()) === 0, 'a new dub starts with no takes')
  await hostPage.getByRole('button', { name: 'Back to the lobby' }).click()
  await dubCard(hostPage, 'Dub 2').waitFor()
  check((await hostPage.locator('.dub', { hasText: 'Dub 3' }).count()) === 0, 'a dub with nothing recorded is not kept')

  // Watching an old dub again.
  await dubCard(hostPage, 'Dub 1').getByRole('button', { name: /Watch/ }).click()
  await friendPage.locator('.watch').waitFor({ timeout: 60000 })
  check((await friendPage.locator('.watch aside').innerText()).includes('Robin as Bob'), 'an old dub can be watched again')
  await hostPage.getByRole('button', { name: 'Back to the lobby' }).click()

  // A package opens again as a new clip, voices and all.
  const pkg = await hostPage.request.get(`https://localhost:${PORT}/api/clips/${clipId}/package`)
  const pkgFile = path.join(data, 'clip.odub')
  fs.writeFileSync(pkgFile, await pkg.body())
  await hostPage.locator('input[type=file][accept^=".odub"]').setInputFiles(pkgFile)
  await hostPage.waitForFunction(() => document.querySelectorAll('.clip').length === 2 && !document.querySelector('.clip .progress'), null, { timeout: 60000 })
  const second = hostPage.locator('.clip').nth(1)
  check((await hostPage.locator('.clip', { hasText: 'voices isolated' }).count()) === 2, 'an .odub package opens with its separated voices')
  void second
  await shot(hostPage, '7-lobby-two-clips')
} catch (error) {
  failures.push(String(error))
  console.log('FAIL', error)
  await shot(hostPage, 'failure-host').catch(() => {})
  await shot(friendPage, 'failure-friend').catch(() => {})
} finally {
  await A.context.close()
  await B.context.close()
  await A.b.close()
  await B.b.close()
  host.kill()
}

console.log(failures.length ? `\n${failures.length} FAILED` : '\nALL PASSED')
process.exit(failures.length ? 1 : 0)
