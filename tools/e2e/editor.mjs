// Editor test: transcribe a clip, split a line at a word, undo, merge, drag
// a line on the timeline, cut a new clip from part of it and join clips, in
// a headless browser against a real host program.
//
//   node tools/e2e/editor.mjs VIDEO MODELS_FOLDER OUTPUT_FOLDER [SPEECH_MODEL] [LINES_JSON]
//
// MODELS_FOLDER holds models the host would otherwise download:
// Kim_Vocal_2.onnx and whisper-<model> folders. SPEECH_MODEL defaults to
// small. LINES_JSON, if given, is the clip's real lines (as made by
// tools/make_test_clip.py), to check the transcription against.

import { createRequire } from 'node:module'
import { spawn } from 'node:child_process'
import fs from 'node:fs'
import path from 'node:path'
import os from 'node:os'

const require = createRequire(import.meta.url)
const { chromium } = require('playwright')

const [videoFile, modelsDir, outDir, speechModel = 'small', linesFile] = process.argv.slice(2)
if (!videoFile || !modelsDir || !outDir) {
  console.error('usage: editor.mjs VIDEO MODELS_FOLDER OUTPUT_FOLDER [SPEECH_MODEL] [LINES_JSON]')
  process.exit(2)
}
const repo = path.resolve(path.dirname(new URL(import.meta.url).pathname), '../..')
const PORT = 7991
fs.mkdirSync(outDir, { recursive: true })

const failures = []
function check(ok, what) {
  console.log(`${ok ? 'PASS' : 'FAIL'} ${what}`)
  if (!ok) failures.push(what)
}

const data = fs.mkdtempSync(path.join(os.tmpdir(), 'opendub-editor-'))
fs.mkdirSync(path.join(data, 'models'), { recursive: true })
for (const name of fs.readdirSync(modelsDir)) fs.symlinkSync(path.resolve(modelsDir, name), path.join(data, 'models', name))
const host = spawn(path.join(repo, 'target/release/opendub'), ['--data', data, '--port', String(PORT)], { stdio: ['ignore', 'inherit', 'inherit'] })
await new Promise((r) => setTimeout(r, 1000))

const browser = await chromium.launch({
  channel: 'chromium',
  proxy: process.env.HTTPS_PROXY ? { server: process.env.HTTPS_PROXY, bypass: 'localhost,127.0.0.1' } : undefined,
})
const context = await browser.newContext({ ignoreHTTPSErrors: true, viewport: { width: 1400, height: 900 }, deviceScaleFactor: Number(process.env.SCALE ?? 1) })
context.setDefaultTimeout(20000)
const page = await context.newPage()
page.on('pageerror', (e) => console.log('[page error]', e.message))
page.on('console', (m) => m.type() === 'error' && console.log('[console]', m.text()))
const shot = (name) => page.screenshot({ path: path.join(outDir, `${name}.png`) })
const lines = page.locator('.line')
/** Opens a line in the editor's list, unless it is open already. */
const openLine = async (line) => (await line.evaluate((e) => e.classList.contains('selected'))) || line.click({ position: { x: 20, y: 12 } })


try {
  await page.goto(`https://localhost:${PORT}`)
  await page.getByPlaceholder('Your name').fill('Editor')
  await page.getByRole('button', { name: 'Join' }).click()
  await page.locator('input[type=file][accept^="video"]').setInputFiles(videoFile)
  await page.getByRole('button', { name: 'Play this clip' }).waitFor({ timeout: 120000 })
  await page.getByRole('button', { name: 'Edit' }).first().click()

  // Transcribing: separates the voices first, then writes the lines.
  await page.getByRole('button', { name: /Transcribe/ }).waitFor()
  await shot('0-empty')
  // With known lines, tell it how many people talk, as a host would.
  if (linesFile) {
    const people = new Set(JSON.parse(fs.readFileSync(linesFile, 'utf8')).lines.map((l) => l.character)).size
    await page.locator('select[title^="How many people"]').selectOption(String(people))
  }
  await page.getByText(/^Speech model/).click()
  await page.locator('select[title="Speech model"]').selectOption(speechModel)
  const started = Date.now()
  await page.getByRole('button', { name: 'Transcribe' }).click()
  await page.locator('.notice').filter({ hasText: /Added|No new speech/ }).waitFor({ timeout: 20 * 60000 })
  const count = await lines.count()
  console.log(`transcribed in ${((Date.now() - started) / 1000).toFixed(0)} s: ${count} lines`)
  const textOf = (l) => l.getAttribute('data-text')
  const startOf = async (l) => Number(await l.getAttribute('data-start'))
  const texts = await lines.evaluateAll((els) => els.map((e) => e.dataset.text))
  for (const t of texts) console.log(`  ${t}`)
  check(count > 0, 'transcribing adds lines')
  if (linesFile) {
    const truth = JSON.parse(fs.readFileSync(linesFile, 'utf8')).lines
    const words = (s) => s.toLowerCase().replace(/[^a-z' ]/g, ' ').split(/\s+/).filter(Boolean)
    const heard = new Set(words(texts.join(' ')))
    const real = truth.flatMap((l) => words(l.text))
    const hit = real.filter((w) => heard.has(w)).length / real.length
    check(hit >= 0.85, `the transcript has the clip's words (${Math.round(hit * 100)}%)`)
    // Who is talking: lines by one person get one character, and different people different ones.
    const said = await lines.evaluateAll((els) => els.map((e) => ({ start: Number(e.dataset.start), who: e.dataset.character })))
    const byPerson = new Map()
    for (const l of said) {
      const real = truth.find((t) => l.start >= t.start - 0.5 && l.start <= t.end)
      if (real) byPerson.set(real.character, new Set([...(byPerson.get(real.character) ?? []), l.who]))
    }
    const given = [...byPerson.values()]
    console.log('  voices:', [...byPerson.entries()].map(([k, v]) => `${k} → ${[...v].join('/')}`).join(', '))
    check(
      given.every((v) => v.size === 1) && new Set(given.map((v) => [...v][0])).size === given.length,
      'each person\'s lines go to their own character',
    )
  }
  await shot('1-transcribed')

  // Splitting a line at a word.
  let target = -1
  for (let i = 0; i < count; i++) {
    if ((await textOf(lines.nth(i))).split(/\s+/).length >= 4) {
      target = i
      break
    }
  }
  check(target >= 0, 'a line has four words or more')
  const line = lines.nth(target)
  const before = await textOf(line)
  await openLine(line)
  await line.getByRole('button', { name: 'Split at a word' }).click()
  await line.locator('.words').waitFor({ timeout: 120000 })
  await shot('2-words')
  const splitter = line.locator('.splitter').nth(1)
  const at = Number((await splitter.getAttribute('title')).match(/(\d+):(\d+\.\d+)/).slice(1).reduce((m, s) => m * 60 + Number(s), 0))
  await splitter.click()
  check((await lines.count()) === count + 1, 'splitting at a word makes two lines')
  const second = lines.nth(target + 1)
  const secondStart = await startOf(second)
  check(Math.abs(secondStart - at) < 0.02, `the new line starts where its first word is spoken (${secondStart} s)`)
  const firstText = await textOf(lines.nth(target))
  const secondText = await textOf(second)
  console.log(`  split: "${firstText}" | "${secondText}"`)
  check(firstText.split(/\s+/).length === 2 && `${firstText} ${secondText}`.split(/\s+/).length === before.split(/\s+/).length, 'the text is split at that word')
  await shot('3-split')

  // Undo and redo (after a pause, so the split is recorded).
  await page.waitForTimeout(500)
  await page.locator('body').click({ position: { x: 5, y: 5 } })
  await page.keyboard.press('Control+z')
  check((await lines.count()) === count, 'undo takes the split back')
  await page.keyboard.press('Control+y')
  check((await lines.count()) === count + 1, 'redo splits again')

  // Merging it back.
  await openLine(lines.nth(target))
  await lines.nth(target).getByRole('button', { name: 'Merge ↓' }).click()
  check((await lines.count()) === count, 'merging joins the two lines')
  check((await textOf(lines.nth(target))).split(/\s+/).length === before.split(/\s+/).length, 'merged text has every word')

  // Dragging a line on the timeline.
  const bar = page.locator('.bar').first()
  const startBefore = await startOf(lines.first())
  const box = await bar.boundingBox()
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2)
  await page.mouse.down()
  await page.mouse.move(box.x + box.width / 2 + 40, box.y + box.height / 2, { steps: 5 })
  await page.mouse.up()
  const startAfter = await startOf(lines.first())
  check(startAfter > startBefore, `dragging a line moves it (${startBefore} → ${startAfter} s)`)

  // Scrubbing: drag along the timeline's ruler, and along the bar under the
  // video; the picture follows the whole way, not only where the drag ends.
  const currentTime = () => page.locator('.editor video').evaluate((v) => v.currentTime)
  for (const [where, selector, y] of [['timeline', '.scroller', 8], ['bar under the video', '.transport .scrub', 12]]) {
    const area = await page.locator(selector).boundingBox()
    const seen = []
    await page.mouse.move(area.x + area.width * 0.1, area.y + y)
    await page.mouse.down()
    for (let i = 1; i <= 4; i++) {
      await page.mouse.move(area.x + area.width * (0.1 + 0.15 * i), area.y + y, { steps: 3 })
      await page.waitForTimeout(80)
      seen.push(await currentTime())
    }
    await page.mouse.up()
    const rising = seen.every((t, i) => i === 0 || t > seen[i - 1])
    check(rising, `dragging the ${where} moves the playhead along (${seen.map((t) => t.toFixed(1)).join(', ')} s)`)
  }
  await page.keyboard.press('Control+z')

  // A character's picture, cropped from the frame.
  await page.getByRole('button', { name: /^Characters/ }).click()
  const people = page.locator('.editor .character')
  const cast = await people.count()
  await people.first().getByRole('button', { name: /Picture from frame/ }).click()
  const square = page.locator('.square')
  const before1 = await square.boundingBox()
  await page.locator('.frame').hover()
  await page.mouse.wheel(0, -400)
  await page.waitForTimeout(200)
  const zoomed = await square.boundingBox()
  await page.mouse.move(zoomed.x + zoomed.width / 2, zoomed.y + zoomed.height / 2)
  await page.mouse.down()
  await page.mouse.move(zoomed.x + zoomed.width / 2 + 40, zoomed.y + zoomed.height / 2 - 20, { steps: 4 })
  await page.mouse.up()
  const moved = await square.boundingBox()
  check(zoomed.width < before1.width && Math.abs(moved.x - zoomed.x - 40) < 2, 'the picture square zooms and moves')
  await shot('5-picture')
  await page.getByRole('button', { name: 'Use this picture' }).click()
  await people.first().locator('img.avatar').waitFor()
  check(true, 'a character gets a picture cropped from the frame')

  // Merging one character into another, then undoing it.
  if (cast >= 2) {
    await people.nth(1).locator('select.merge').selectOption({ index: 1 })
    check((await people.count()) === cast - 1, 'merging two characters leaves one')
    await page.waitForTimeout(500)
    await page.locator('body').click({ position: { x: 5, y: 5 } })
    await page.keyboard.press('Control+z')
    check((await people.count()) === cast, 'undo splits them again')
  }

  // The big timeline: a lane for each character; dragging a line down a lane gives it to the next character.
  await page.getByRole('button', { name: /^Lines/ }).click()
  await page.getByRole('button', { name: /Bigger timeline/ }).click()
  check((await page.locator('.lane').count()) === cast, 'the big timeline has a lane per character')
  await shot('6-big-timeline')
  if (cast >= 2) {
    const first = page.locator('.bar').first()
    const who = await lines.first().getAttribute('data-character')
    const b = await first.boundingBox()
    const lane = await page.locator('.lane').first().boundingBox()
    const down = (await page.locator('.lane').nth(1).boundingBox()).y > b.y ? lane.height : -lane.height
    await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2)
    await page.mouse.down()
    await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2 + down, { steps: 5 })
    await page.mouse.up()
    const now = await lines.first().getAttribute('data-character')
    check(now !== who, `dragging a line to another lane changes who says it (${who} → ${now})`)
    await page.keyboard.press('Control+z')
  }

  await page.getByRole('button', { name: 'Save', exact: true }).click()
  await page.getByRole('button', { name: 'Saved' }).waitFor()

  // A new clip from part of this one, marked with I and O.
  const video = page.locator('.editor video')
  const duration = await video.evaluate((v) =>
    v.readyState >= 1 ? v.duration : new Promise((r) => v.addEventListener('loadedmetadata', () => r(v.duration), { once: true })),
  )
  const seekTo = (t) => video.evaluate((v, t) => new Promise((r) => { v.onseeked = r; v.currentTime = t }), t)
  await seekTo(duration * 0.1)
  await page.keyboard.press('i')
  await seekTo(duration * 0.6)
  await page.keyboard.press('o')
  await shot('4-range')
  await page.getByRole('button', { name: 'Extract to new clip' }).click()
  await page.locator('.notice').filter({ hasText: 'new clip' }).waitFor()
  await page.getByRole('button', { name: '← Back' }).click()
  await page.getByRole('button', { name: 'Play this clip' }).nth(1).waitFor({ timeout: 120000 })
  check(true, 'a new clip is cut from in to out')

  // Joining the two clips.
  await page.getByRole('button', { name: 'Join clips' }).click()
  const picks = page.locator('.pick')
  await picks.nth(1).click()
  await picks.nth(0).click()
  await page.getByRole('button', { name: /^Join 2 clips/ }).click()
  await page.getByRole('button', { name: 'Play this clip' }).nth(2).waitFor({ timeout: 240000 })
  const clips = await page.locator('.clip').allInnerTexts()
  console.log(clips.map((c) => c.split('\n').slice(0, 2).join(' ')).join('\n'))
  check(clips.length === 3 && clips.some((c) => c.includes(' + ')), 'two clips join into a third')
  await shot('5-library')
} catch (e) {
  console.log('error:', e)
  failures.push(String(e))
  await shot('error').catch(() => {})
} finally {
  await browser.close()
  host.kill()
}

console.log(failures.length ? `${failures.length} failed` : 'all passed')
process.exit(failures.length ? 1 : 0)
