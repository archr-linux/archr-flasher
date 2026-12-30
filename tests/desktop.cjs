// SPDX-License-Identifier: GPL-3.0-or-later
// Run with node tests/desktop.cjs, playwright-core and Chromium. No physical I/O.
const { chromium } = require('playwright-core')
const assert = require('node:assert/strict')
const path = require('node:path')
;(async () => {
  const browser = await chromium.launch({ executablePath: process.env.CHROMIUM || '/usr/bin/chromium' })
  try {
    const p = await browser.newPage({ viewport: { width: 900, height: 600 }, reducedMotion: 'reduce' })
    const errors = []
    p.on('pageerror', (e) => errors.push(e.message))
    p.setDefaultTimeout(3000)
    await p.route('https://flasher.test/**', (r) =>
      r.fulfill({ path: path.join(__dirname, '../src', new URL(r.request().url()).pathname) }),
    )
    await p.addInitScript(() => {
      window.jobs = []
      window.prompts = []
      window.__TAURI__ = {
        event: {
          listen: async (name, handler) => {
            if (name === 'flash-progress') window.emitProgress = handler
          },
        },
        dialog: {
          open: async () => window.file,
          ask: async (text) => {
            window.prompts.push(text)
            return !!window.confirmed
          },
        },
        core: {
          invoke: async (cmd, args) => {
            switch (cmd) {
              case 'get_locale':
                return 'en'
              case 'get_version':
                return '1.7.3'
              case 'check_app_update':
                return null
              case 'check_latest_release':
                throw 'offline'
              case 'list_disks':
                return [{ name: 'Card (64 GB)', size_human: '64 GB', device: 'test-1' }]
              case 'flash_image':
                window.jobs.push(args)
                await new Promise((done) => (window.finish = done))
                throw 'verify_failed'
              case 'get_flash_log':
                return '<b>verbatim</b>'
              case 'find_archr_sd':
                return ['card-A', 'card-B']
              case 'read_overlay':
                return { has_archr: args.bootPath === 'card-B' }
              case 'apply_custom_overlay':
                window.jobs.push(args)
                return
              default:
                throw Error(cmd)
            }
          },
        },
      }
    })
    await p.goto('https://flasher.test/index.html')
    const action = (id) => p.locator('[data-action="' + id + '"]').first()
    const click = (id) => action(id).click()
    await click('flash')
    assert.deepEqual(await p.locator('.g2 .card[data-action^="rg"]').allTextContents(), [
      'RG43V PRO',
      'RG43H PRO',
      'RG52 MINI',
    ])
    assert.equal(await p.locator('.g2 .card small').count(), 3)
    assert.equal(await action('g350').locator('small').innerText(), 'Clone image')
    assert.equal(await action('r36ultra').locator('small').innerText(), 'Original image')
    assert.equal(await action('xf35h').locator('strong').innerText(), 'XiFan XF35H')
    assert.equal(await action('xf35h').locator('small').innerText(), 'Clone image')
    // Its device tree carries the screen: the panel step is skipped.
    await click('xf35h')
    assert.equal(await p.locator('.unit').getAttribute('data-model'), 'xf35h')
    await click('next')
    await p.evaluate(() => (window.file = '/tmp/ArcherOS-clone.img.gz'))
    await click('local')
    assert.equal(await action('local').getAttribute('aria-pressed'), 'true')
    await click('next')
    assert.equal(await action('disk-0').count(), 1)
    assert.equal(await action('panel').count(), 0)
    await click('back')
    await click('back')
    await click('rg43h-pro')
    assert.equal(await p.locator('.unit').getAttribute('data-model'), 'rg43h-pro')
    await click('next')
    await p.evaluate(() => (window.file = '/tmp/ArcherOS-clone.img.gz'))
    await click('local')
    assert.equal(await action('local').getAttribute('aria-pressed'), 'false')
    assert.match(await p.locator('.note').last().innerText(), /RG43H PRO/)
    await p.evaluate(() => (window.file = '/tmp/ArcherOS-aislpc.img.gz'))
    await click('local')
    await click('next')
    assert(await action('next').isDisabled())
    await click('disk-0')
    await click('next')
    await click('write')
    assert.deepEqual(await p.evaluate(() => window.jobs), [])
    assert.match(await p.evaluate(() => window.prompts[0]), /test-1/)
    await p.evaluate(() => (window.confirmed = true))
    await click('write')
    await p.waitForFunction(() => !!window.finish)
    await p.emulateMedia({ reducedMotion: 'no-preference' })
    const angles = await p.evaluate(() => {
      // Read each newly rendered SVG at the first frame, crossing the one-second wrap.
      const sample = (ms, done) => {
        performance.now = () => ms
        window.emitProgress({
          payload: { stage: 'writing', bytes_done: done, bytes_total: 100, percent: done },
        })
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
    assert.deepEqual(await p.evaluate(() => window.jobs), [
      {
        device: 'test-1',
        imagePath: '/tmp/ArcherOS-aislpc.img.gz',
        overlayPath: '',
        variant: 'rg43h-pro',
        verify: true,
      },
    ])
    await click('report')
    assert.match(await p.locator('dialog pre').textContent(), /<b>verbatim<\/b>/)
    await click('close')
    await click('refresh')
    assert(await action('next').isDisabled())
    await click('back')
    await click('back')
    await click('back')
    await click('screen')
    await p.evaluate(() => (window.file = '/tmp/mipi-panel.dtbo'))
    await click('panel')
    await click('boot-0')
    assert(await action('apply').isDisabled())
    await click('boot-1')
    await click('apply')
    assert.deepEqual(await p.evaluate(() => window.jobs[1]), {
      bootPath: 'card-B',
      dtboPath: '/tmp/mipi-panel.dtbo',
    })
    assert.deepEqual(errors, [])
    console.log('Desktop wizard OK')
  } finally {
    await browser.close()
  }
})()
