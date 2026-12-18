// SPDX-License-Identifier: GPL-3.0-or-later
import { text as tr } from './copy.mjs'
import {
  btn,
  link,
  option,
  check,
  heading,
  status,
  models,
  draw,
  chrome,
  esc,
  note,
  meter,
  updateMeter,
  rows as details,
  panel as panelView,
  home,
} from './ui.mjs'
import { language, t } from './i18n.js'

const {
  core: { invoke },
  event: { listen },
} = window.__TAURI__
const native = (action, arg = '') => invoke('native', { action, arg })
const main = document.querySelector('main')
const gb = (size) => (size / 1e9).toLocaleString(language, { maximumFractionDigits: 2 }) + ' GB'
const consoles = {
  original: ['R36S Original'],
  clone: ['R36S Clone'],
  soysauce: ['R36S Soysauce'],
  g350: ['BatleXP G350', t('clone')],
  r36ultra: ['R36 Ultra', t('original')],
  'rg43v-pro': ['RG43V PRO'],
  'rg43h-pro': ['RG43H PRO'],
  'rg52-mini': ['RG52 MINI'],
}
const defaults = () => ({
  console: 'original',
  source: 'latest',
  wifi: true,
  skip: false,
  verify: true,
  only_panel: false,
})
let state = defaults()
let page = 0,
  demo = false,
  usb = false,
  busy = false,
  error = '',
  usbDetail = '',
  timer,
  scanId = 0
let rows = [],
  signature = '',
  release = '',
  progress,
  started,
  firstByte
const ais = () => state.console.startsWith('rg')
const flow = () => (state.only_panel ? [0, 3, 4, 5] : ais() ? [0, 1, 2, 4, 5] : [0, 1, 2, 3, 4, 5])
const panel = () => !ais() && !state.skip && !!state.file
const sourceName = () =>
  state.source === 'latest' ? release || t('latest') : state.source === 'sample' ? t('sample') : state.image
const stages = () =>
  state.only_panel ? [1] : [...(state.source === 'latest' ? [0] : []), 1, 2, ...(state.verify ? [3] : [])]

const physical = () => usb && !state.only_panel && state.source !== 'sample'
const selected = () => physical() && rows.find((d) => d.token && d.token === state.card)

function readers() {
  let html = rows.length ? '' : note(t('none'))
  for (const d of rows) {
    if (!d.granted)
      html += option('grant-' + Number(d.id), d.name, t(usb ? 'access' : 'grant'), false, 'hard-drive')
    else if (d.error) html += note([d.name, d.slot, t('missing')].filter(Boolean).join(' · '), 'warn')
    else {
      if (physical() && d.token)
        html += option(
          'usb-' + d.token,
          d.name,
          d.slot,
          d.token === state.card,
          'hard-drive',
          '<b>' + gb(d.capacity) + '</b><i class="radio"></i>',
        )
      else
        html += note(
          [d.name, d.slot, d.capacity && gb(d.capacity), t('readonly')].filter(Boolean).join(' · '),
          'warn',
        )
      if (d.capacity)
        html += details([
          ...(d.blocks
            ? [[tr('blocks'), d.blocks.toLocaleString(language) + ' × ' + d.blockSize + ' B']]
            : []),
          [t('partitions'), d.partitions],
        ])
    }
  }
  return (
    html +
    link('refresh', tr('refresh'), 'refresh-cw') +
    (demo ? option('sim', t('sim'), '32 GB', state.card === 'sim') : '') +
    (physical() ? note(tr('erase'), 'warn', 'triangle-alert') : '')
  )
}
function meterValues() {
  const { done, total } = progress
  const speed = (done - firstByte) / 1e3 / Math.max(1, performance.now() - started)
  const stats =
    speed > 0 ? speed.toFixed(1) + ' MB/s · ~' + Math.ceil((total - done) / 1e6 / speed) + ' s' : ''
  return [total ? (100 * done) / total : 0, total > 1 ? gb(done) + ' / ' + gb(total) : '…', stats]
}

function render() {
  let content = '',
    footer = btn('back', tr('back'), 'back'),
    view = page,
    enabled = true
  const disk = selected()
  const name = consoles[state.console][0]
  const capacity = disk ? gb(disk.capacity) : state.card === 'sim' ? '32 GB' : ''
  const target = disk ? disk.name + ' · ' + capacity : t('sim')
  const summary = [
    [tr('model'), name],
    [tr('image'), state.source === 'latest' ? sourceName().split(' · ')[0] : sourceName()],
  ]
  switch (page) {
    case 0:
      content = home(true, demo) + (!usb ? note(t('intro')) : '')
      footer = link('guide', tr('guide'), 'book-open')
      break
    case 1:
      content = models(consoles, state.console)
      break
    case 2:
      content =
        heading('system', tr('from')) +
        option(
          'latest',
          tr('latest'),
          release || 'ArcherOS · ' + name,
          state.source === 'latest',
          'cloud-download',
        ) +
        option(
          'local',
          tr('local'),
          state.image || '.img.gz · .img.xz · .img',
          !['latest', 'sample'].includes(state.source),
          'folder-open',
        ) +
        (demo ? option('sample', t('sample'), '16 MiB · ' + t('sim'), state.source === 'sample') : '') +
        (state.source === 'latest'
          ? check('wifi', t('wifiOnly'), state.wifi) + note(t('downloadNote'), '', 'shield-check')
          : '')
      break
    case 3:
      if (state.only_panel) view = 11
      content =
        heading(state.only_panel ? 'display' : 'panel', tr(state.only_panel ? 'virtual' : 'match')) +
        (state.only_panel ? details([[tr('card'), t('sim') + ' · 32 GB']]) : '') +
        panelView(state.file, state.skip) +
        (state.only_panel
          ? ''
          : check('skip', tr('skip'), state.skip) +
            (state.skip ? note(t('black'), 'warn', 'triangle-alert') : ''))
      enabled = panel() || state.skip
      break
    case 4:
      content = heading('choose', physical() ? tr('capacity') : tr('virtual')) + readers()
      enabled = !!disk || (demo && state.card === 'sim')
      break
    case 5:
      content =
        heading('confirm') +
        details([
          ...(state.only_panel ? [] : summary),
          ...(ais() ? [] : [[tr('screen'), panel() ? state.file : tr('skip')]]),
          ...(disk
            ? [
                [tr('reader'), disk.name],
                [tr('card'), disk.slot + ' · ' + capacity],
              ]
            : [[tr('card'), target + ' · ' + capacity]]),
        ]) +
        (disk
          ? note(t('eraseUsb'), 'danger', 'triangle-alert') +
            check('confirmed', t('acceptUsb'), state.confirmed)
          : state.only_panel
            ? note(t('update'))
            : check('verify', tr('verify'), state.verify) + note(t('erase'), 'warn', 'triangle-alert'))
      footer += btn(
        'write',
        tr(state.only_panel ? 'apply' : 'write'),
        state.only_panel ? 'primary' : 'red',
        '',
        !!disk && !state.confirmed,
      )
      break
    case 6: {
      const { stage } = progress
      if (stage === 3) view = 7
      const phases = stages().filter((n) => n !== 0 || stage === 0)
      const labels = phases.map((n) =>
        state.only_panel
          ? t('update')
          : n === 0
            ? t('download')
            : tr(['', 'prepare', 'transfer', 'check'][n]),
      )
      content =
        heading(stage === 3 ? 'checking' : 'writing', target) +
        meter(...meterValues(), labels, phases.indexOf(stage)) +
        note(t('wait'), '', 'unplug')
      footer = btn('stop', t('stop'), 'secondary', '', busy)
      break
    }
    case 7: {
      const verify = error === 'verify'
      view = !error ? 8 : verify ? 10 : 9
      if (error) {
        content =
          status(tr(verify ? 'different' : 'interrupted'), true) +
          '<h1>' +
          esc(
            error === 'detached'
              ? tr('lost')
              : verify
                ? tr('mismatch')
                : t(error === 'cancel' ? 'cancel' : 'error'),
          ) +
          '</h1><p>' +
          esc(t(error)) +
          '</p>' +
          (disk
            ? details([
                [tr('reader'), disk.name],
                [tr('card'), disk.slot + ' · ' + capacity],
                ...(usbDetail ? [['USB', usbDetail]] : []),
                [tr(verify ? 'check' : 'transfer'), gb(progress.done) + ' / ' + gb(progress.total)],
              ]) + note(verify ? tr('retry') : t('partial'), 'warn', 'unplug')
            : '')
        footer =
          btn('home', tr('start'), 'back') +
          (disk
            ? btn('reselect', tr('select'), 'primary', 'arrow-right')
            : btn('retry', t('retry'), 'primary'))
      } else {
        content =
          status(disk ? tr('verified') : t('ready')) +
          heading('done', disk ? tr('eject') : t('untouched')) +
          details([
            ...(state.only_panel ? [] : summary),
            [tr('card'), target],
            ...(usbDetail ? [['USB', usbDetail]] : []),
          ]) +
          (disk ? note(tr('boot')) : '')
        footer = btn('home', tr('again'), 'secondary') + btn('finish', tr('finish'), 'primary', 'check')
      }
      break
    }
  }
  if (page > 0 && page < 5)
    footer += btn('next', tr(page === 4 ? 'reviewBtn' : 'next'), 'primary', 'arrow-right', !enabled)
  if (error && page !== 7) content = note(t(error), 'warn') + content
  draw({
    page: view,
    id: state.console,
    steps: !state.only_panel && page > 0 && page < 6 ? flow().slice(1) : [],
    content,
    footer,
    capacity,
    busy: busy || page === 6,
  })
}

async function scan(force = false) {
  const id = ++scanId
  clearTimeout(timer)
  try {
    const status = await native('readers')
    if (id !== scanId || page !== 4) return
    const key = JSON.stringify(status.readers)
    if (force || signature !== key) {
      const report = await native('readers', 'scan')
      if (id !== scanId || page !== 4) return
      if (state.card !== 'sim') state.card = null
      rows = report.readers
      demo = report.demo
      signature = key
      error = ''
      render()
    }
  } catch {
    if (page === 4) {
      rows = []
      signature = ''
      error = 'missing'
      render()
    }
  } finally {
    if (page === 4 && id === scanId) timer = setTimeout(scan, 1800)
  }
}

async function previewRelease() {
  const id = state.console
  try {
    const info = await invoke('latest', { console: id, wifi: state.wifi })
    if (page !== 2 || state.console !== id || busy) return
    state.digest = info.expected_sha256
    release = `ArcherOS ${info.version} · ${gb(info.size_bytes)}`
    render()
  } catch {
    // Keep both offline paths available. A download rechecks the network.
  }
}

function go(n) {
  clearTimeout(timer)
  scanId++
  page = n
  error = ''
  if (n === 0) {
    state = defaults()
    release = ''
  }
  if (n === 2 && !release) previewRelease()
  if (n === 4) {
    state.confirmed = false
    state.card = null
    rows = []
    signature = ''
    scan(true)
  }
  render()
}
window.goBack = () => {
  if (!page) return false
  if (!busy && page !== 6) go(page === 7 ? 0 : flow()[flow().indexOf(page) - 1])
  return true
}

function reason(e) {
  const message = String(e)
  return (
    [
      'detached',
      'usbTransfer',
      'replaced',
      'dismissed',
      'space',
      'overlay',
      'capacity',
      'changed',
      'cancel',
      'network',
      'checksum',
      'noCard',
      'missing',
      'wifi',
      'verify',
      'readonly',
      'invalid',
    ].find((k) => message.includes(k)) || (/offline|release|JSON|HTTP/.test(message) ? 'network' : 'invalid')
  )
}
async function write() {
  if (state.card === 'sim' ? !demo : !selected() || !state.confirmed || !state.verify) return
  progress = { stage: stages()[0], done: 0, total: 0 }
  started = performance.now()
  firstByte = 0
  go(6)
  usbDetail = ''
  try {
    const { card, console, source, only_panel, verify, wifi, digest } = state
    const recoveries = await invoke('start', {
      request: {
        card,
        console,
        source,
        only_panel,
        verify,
        wifi,
        digest,
        panel: panel(),
        confirmed: !!state.confirmed,
      },
    })
    if (recoveries > 0) usbDetail = t('recovered') + ' ' + recoveries + '×'
  } catch (e) {
    const [code, recoveries] = String(e).split('|')
    const usbFailure = /^(usbTimeout|detached|usbTransfer):([A-Z_]+):(\d+)$/.exec(code)
    if (usbFailure) {
      error = usbFailure[1]
      usbDetail = usbFailure[2] + ' · errno ' + usbFailure[3]
    } else if (/^(?:sense:[0-9A-F]{2}\/[0-9A-F]{2}\/[0-9A-F]{2}|phase:[A-Z0-9_]+)$/.test(code)) {
      error = /^sense:(06\/28|02\/3A)\//.test(code) ? 'replaced' : 'usbTransfer'
      usbDetail = code
    } else {
      error = reason(e)
      usbDetail = error
    }
    if (/^[1-9]\d?$/.test(recoveries)) usbDetail += ' · ' + t('recovered') + ' ' + recoveries + '×'
  }
  busy = false
  page = 7
  render()
}

async function pick(kind) {
  busy = true
  document.querySelector('select').disabled = true
  const picker = main.querySelector(`[data-action="${kind}"]`)
  picker.textContent = '…'
  try {
    const file = await native('pick', kind)
    if (kind === 'panel') {
      state.file = file.name
      state.skip = false
    } else {
      state.source = file.ext
      state.image = file.name
    }
  } catch (e) {
    if (reason(e) !== 'dismissed') error = reason(e)
  } finally {
    busy = false
    render()
  }
}

main.onchange = (event) => {
  if (busy || page === 6) return
  const el = event.target
  if (el.tagName === 'SELECT') {
    localStorage.language = el.value
    location.reload()
    return
  }
  if (!['skip', 'wifi', 'verify', 'confirmed'].includes(el.dataset.key)) return
  state[el.dataset.key] = el.checked
  if (el.dataset.key === 'wifi' && !release) previewRelease()
  render()
}
main.onclick = async (event) => {
  const action = event.target.closest('button')?.dataset.action
  if (!action || busy) return
  try {
    if (action === 'retry' && state.card === 'sim') {
      if (error === 'changed') await native('restart')
      return write()
    }
    error = ''
    if (action === 'reselect') return go(4)
    if (action === 'home') return go(0)
    if (action === 'back') return window.goBack()
    if (action === 'screen' && !demo) return
    if (action === 'next') return go(flow()[flow().indexOf(page) + 1])
    if (action === 'flash' || action === 'screen') {
      state.only_panel = action === 'screen'
      return go(state.only_panel ? 3 : 1)
    }
    if (action === 'local' || action === 'panel') return pick(action)
    if (action === 'finish' || action === 'generator' || action === 'guide') return await native(action)
    if (action === 'write') return write()
    if (action === 'stop') {
      busy = true
      render()
      await native('cancel')
      return
    }
    if (action === 'refresh') return scan(true)
    if (action.startsWith('grant-')) {
      await native('permission', action.slice(6))
      return scan()
    }
    if (action === 'latest' || (demo && action === 'sample')) state.source = action
    if (action === 'sim' && demo) state.card = 'sim'
    if (action.startsWith('usb-') && physical()) {
      state.card = action.slice(4)
      state.verify = true
      state.confirmed = false
    }
    if (Object.hasOwn(consoles, action)) {
      if (state.console !== action) {
        state.file = null
        state.skip = false
        state.source = 'latest'
        state.image = null
      }
      state.console = action
      state.digest = null
      release = ''
    }
  } catch (e) {
    error = reason(e)
    busy = false
  }
  render()
}

chrome(true)
async function init() {
  await listen('progress', ({ payload }) => {
    if (page !== 6) return
    // Keep the running animation mounted between updates of the same step.
    if (progress.stage === payload.stage) {
      progress = payload
      updateMeter(...meterValues())
      return
    }
    started = performance.now()
    firstByte = payload.done
    progress = payload
    render()
  })
  const status = await native('readers')
  demo = status.demo
  usb = status.usb
  render()
}
init().catch((e) => {
  console.error(e)
  error = 'missing'
  render()
})
