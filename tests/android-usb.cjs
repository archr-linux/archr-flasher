// SPDX-License-Identifier: GPL-3.0-or-later
// Run in the repository root with playwright-core and Chromium.
const { chromium } = require('playwright-core')
const assert = require('node:assert/strict')
const path = require('node:path')
;(async () => {
  const browser = await chromium.launch({ executablePath: process.env.CHROMIUM || '/usr/bin/chromium' })
  try {
    for (const locale of ['pt', 'en', 'es', 'ru', 'zh']) {
      const p = await browser.newPage({ locale, viewport: { width: 360, height: 740 } })
      p.setDefaultTimeout(3000)
      await p.route('https://flasher.test/**', (route) =>
        route.fulfill({
          path: path.join(process.cwd(), 'mobile', new URL(route.request().url()).pathname),
        }),
      )
      await p.addInitScript(() => {
        const device = {
          id: '47',
          name: 'Storage USB',
          granted: true,
          slot: 'USB 0 · LUN 0',
          capacity: 64000000000,
          blocks: 125000000,
          blockSize: 512,
          token: 'abc',
          partitions: 4,
        }
        window.jobs = []
        window.__TAURI__ = {
          event: {
            listen: async (name, handler) => {
              if (name === 'progress') window.emitProgress = handler
            },
          },
          core: {
            invoke: async (cmd, args) => {
              if (cmd === 'start') {
                window.jobs.push(args.request)
                if (window.jobs.length === 1) await new Promise((done) => (window.finish = done))
                throw window.jobs.length === 1 ? 'usbTimeout:CSW:110' : 'detached:DATA:19'
              }
              if (cmd === 'latest') throw 'network'
              if (args.action === 'pick') return { name: 'original.img.gz', ext: 'gz' }
              return { demo: true, usb: true, readers: [device] }
            },
          },
        }
      })
      await p.goto('https://flasher.test/index.html')
      const action = (id) => p.locator('[data-action="' + id + '"]')
      const click = (id) => action(id).click()
      await click('flash')
      assert.deepEqual(await p.locator('.g2 .card[data-action^="rg"]').allTextContents(), [
        'RG43V PRO',
        'RG52 MINI',
      ])
      assert.equal(await p.locator('.g2 .card small').count(), 2)
      if (locale === 'pt') {
        assert.equal(await action('g350').locator('small').innerText(), 'Imagem clone')
        assert.equal(await action('r36ultra').locator('small').innerText(), 'Imagem original')
      }
      await click('next')
      await click('sample')
      await click('next')
      await p.locator('[data-key=skip]').check()
      await click('next')
      await action('sim').waitFor()
      assert.equal(await action('usb-abc').count(), 0)
      await click('back')
      await click('back')
      await click('local')
      await click('next')
      await click('next')
      await action('sim').waitFor()
      assert.equal(await action('usb-abc').count(), 1, 'physical target for real images')
      assert(await action('next').isDisabled())
      await click('usb-abc')
      await click('next')
      const summary = await p.locator('main').innerText()
      assert.match(summary, /Storage USB/)
      assert.match(summary, /64 GB/)
      assert(!summary.includes('32 GB'))
      assert(await action('write').isDisabled())
      assert.equal(await p.locator('[data-key=verify]').count(), 0)
      await p.locator('[data-key=confirmed]').check()
      await click('back')
      await click('usb-abc')
      await click('next')
      assert(await action('write').isDisabled())
      await p.locator('[data-key=confirmed]').check()
      assert(
        await p.evaluate(() =>
          [...document.querySelectorAll('main,.body,.foot,.card,.btn')].every(
            (e) => e.scrollWidth <= e.clientWidth + 1,
          ),
        ),
      )
      if (process.env.SHOTS) await p.screenshot({ path: process.env.SHOTS + '/usb-' + locale + '.png' })
      await click('write')
      await p.waitForFunction(() => !!window.finish)
      await p.emulateMedia({ reducedMotion: 'no-preference' })
      const angles = await p.evaluate(() => {
        // Read each newly rendered SVG at the first frame, crossing the one-second wrap.
        const sample = (ms, done) => {
          performance.now = () => ms
          window.emitProgress({ payload: { stage: 2, done, total: 100 } })
          const svg = document.querySelector('.tasks .on svg')
          const matrix = new DOMMatrix(getComputedStyle(svg).transform)
          return Math.round((Math.atan2(matrix.b, matrix.a) * 180) / Math.PI)
        }
        try {
          return [sample(875, 1), sample(1000, 2), sample(1125, 3)]
        } finally {
          delete performance.now
        }
      })
      assert.deepEqual(angles, [-45, 0, 45])
      await p.emulateMedia({ reducedMotion: 'reduce' })
      assert.equal(
        await p.locator('.tasks .on svg').evaluate((svg) => getComputedStyle(svg).animationName),
        'none',
      )
      await p.evaluate(() => window.finish())
      await action('home').waitFor()
      const [job] = await p.evaluate(() => window.jobs)
      assert.equal(job.card, 'abc')
      assert.equal(job.confirmed, true)
      assert.equal(job.verify, true)
      assert.equal(await action('retry').count(), 0)
      const timeout = await p.locator('main').innerText()
      assert.match(timeout, /CSW · errno 110/)
      if (locale === 'pt') assert.match(timeout, /tempo limite/i)
      await click('reselect')
      await click('usb-abc')
      await click('next')
      assert(await action('write').isDisabled())
      await p.locator('[data-key=confirmed]').check()
      await click('write')
      await action('home').waitFor()
      const removed = await p.locator('main').innerText()
      assert.match(removed, /DATA · errno 19/)
      assert.doesNotMatch(removed, /errno 110/)
      if (locale === 'pt') assert.match(removed, /desconectado/i)
      assert.equal(await action('retry').count(), 0)
      console.log(locale, 'OK')
      await p.close()
    }
  } finally {
    await browser.close()
  }
})()
