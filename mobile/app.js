// SPDX-License-Identifier: GPL-3.0-or-later
import { languages, language, t } from './i18n.js'

const {
  core: { invoke },
  event: { listen },
} = window.__TAURI__
const native = (action, arg = '') => invoke('native', { action, arg })
const main = document.querySelector('main')
const icon = (id) => document.getElementById(id).innerHTML
const escape = (value) =>
  String(value).replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('>', '&gt;')
const gb = (size) => (size / 1e9).toLocaleString(language, { maximumFractionDigits: 2 }) + ' GB'
const consoles = {
  original: ['R36S Original'],
  clone: ['R36S Clone'],
  soysauce: ['R36S Soysauce'],
  g350: ['BatleXP G350', t('clone')],
  r36ultra: ['R36 Ultra', t('original')],
  'rg43v-pro': ['RG43V PRO', '1024×768'],
  'rg52-mini': ['RG52 MINI', '720×1280'],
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
const button = (id, label, cls = '', disabled = false) =>
  `<button class="btn ${cls}" data-action="${id}" ${disabled ? 'disabled' : ''}>${label}</button>`
const card = (id, title, subtitle, selected = false, svg = '') =>
  `<button class="card ${selected ? 'sel' : ''} ${svg ? 'big' : ''}" data-action="${id}" aria-pressed="${selected}">
    ${svg}<div><b>${escape(title)}</b>${subtitle ? `<span>${escape(subtitle)}</span>` : ''}</div></button>`
const check = (id, key) =>
  `<label class="chk"><input type="checkbox" data-key="${id}" ${state[id] ? 'checked' : ''}>${t(key)}</label>`
const box = (text, cls = 'note') => `<div class="${cls}">${escape(text)}</div>`
const row = (key, value) => `<div class="row"><span>${t(key)}</span>${escape(value)}</div>`
const grid = (ids) =>
  '<div class="g2">' +
  ids
    .map((id) => {
      const [title, subtitle] = consoles[id]
      return card(id, title, subtitle, id === state.console)
    })
    .join('') +
  '</div>'
const titles = [
  'ArcherOS Flasher',
  t('console'),
  t('image'),
  t('display'),
  t('reader'),
  t('confirm'),
  t('writing'),
]
const sourceName = () =>
  state.source === 'latest'
    ? release || t('latest')
    : state.source === 'sample'
      ? t('sample')
      : state.image
const stages = () =>
  state.only_panel
    ? [1]
    : [...(state.source === 'latest' ? [0] : []), 1, 2, ...(state.verify ? [3] : [])]

const physical = () => usb && !state.only_panel && state.source !== 'sample'
const selected = () => physical() && rows.find((d) => d.token && d.token === state.card)

function readers() {
  let html = `<div class="usb">${icon('usb')}</div>`
  html += rows.length ? box(physical() ? t('found') : t('found') + ' · ' + t('readonly'), 'okb') : box(t('none'))
  for (const device of rows) {
    if (!device.granted) html += card('grant-' + Number(device.id), device.name, t(usb ? 'access' : 'grant'))
    else if (device.error)
      html += box([device.name, device.slot, t('missing')].filter(Boolean).join(' · '), 'warn')
    else if (physical() && device.token) {
      html += card('usb-' + device.token, device.name, device.slot + ' · ' + gb(device.capacity),
        device.token === state.card)
    } else html += row('reader', device.name) +
        '<div class="note">' +
        escape(device.slot || 'USB') +
        '</div>' +
        (device.capacity ? row('card', gb(device.capacity)) : '…')
    if (device.capacity) {
      html += row('partitions', device.partitions)
      if (device.blocks) html += box(device.blocks + ' × ' + device.blockSize + ' B')
      if (physical() && !device.token) html += box(t('readonly'), 'warn')
    }
  }
  return (
    html +
    button('refresh', t('refresh')) +
    (demo ? card('sim', t('sim'), '32 GB', state.card === 'sim') : '')
  )
}

function render() {
  let html = '',
    footer = button('back', t('back'))
  const disk = selected()
  let enabled = true
  switch (page) {
    case 0:
      html =
        card('flash', t('flash'), t('install'), true, icon('flash')) +
        card('screen', t('screen'), t('update'), false, icon('screen')) +
        box(t(usb ? 'usbIntro' : 'intro'), 'okb bottom')
      footer =
        `<select class="btn ghost" aria-label="${t('language')}">` +
        Object.entries(languages)
          .map(
            ([id, label]) =>
              `<option value="${id}" ${id === language ? 'selected' : ''}>${t('language')} · ${label}</option>`,
          )
          .join('') +
        '</select>'
      break
    case 1:
      html =
        box('Game Console', 'grp') +
        grid(Object.keys(consoles).slice(0, 5)) +
        box('AISLPC', 'grp') +
        grid(Object.keys(consoles).slice(5))
      break
    case 2:
      html =
        card(
          'latest',
          t('latest'),
          release || 'ArcherOS · ' + consoles[state.console][0],
          state.source === 'latest',
        ) +
        card(
          'local',
          t('local'),
          state.image || '.img.gz · .img.xz · .img',
          !['latest', 'sample'].includes(state.source),
        ) +
        (demo ? card('sample', t('sample'), '16 MiB · ' + t('sim'), state.source === 'sample') : '') +
        box(t('downloadNote')) +
        (state.source === 'latest' ? check('wifi', 'wifiOnly') : '')
      break
    case 3:
      html =
        box(t('generate')) +
        button('generator', t('generator') + ' (arch-r.io)', 'pri') +
        (state.file ? card('panel', state.file, '.dtbo', !state.skip) : '') +
        button('panel', t(state.file ? 'other' : 'pick')) +
        box(t('black'), 'warn') +
        (state.only_panel ? '' : check('skip', 'skip'))
      enabled = panel() || state.skip
      break
    case 4:
      html = readers()
      enabled = !!disk || (demo && state.card === 'sim')
      break
    case 5:
      html =
        (state.only_panel ? '' : row('model', consoles[state.console][0]) + row('image', sourceName())) +
        (ais() ? '' : row('display', panel() ? state.file : t('skip'))) +
        (disk
          ? row('reader', disk.name) + row('card', disk.slot + ' · ' + gb(disk.capacity)) +
            box(t('eraseUsb'), 'warn') + check('confirmed', 'acceptUsb')
          : row('card', '32 GB · ' + t('sim')) +
        (state.only_panel
          ? box(t('update'), 'okb bottom')
          : check('verify', 'verifyOption') + box(t('erase'), 'warn bottom')))
      footer += button('write', t(state.only_panel ? 'screen' : 'write'), 'red', !!disk && !state.confirmed)
      break
    case 6: {
      const { stage, done, total } = progress
      const pct = total ? Math.floor((done / total) * 100) : 0
      const speed = (done - firstByte) / 1e3 / Math.max(1, performance.now() - started)
      const stats =
        speed > 0 ? `${speed.toFixed(1)} MB/s · ~${Math.ceil((total - done) / 1e6 / speed)} s` : disk ? disk.name : t('sim')
      html =
        box(total > 1 ? pct + '%' : '…', 'pct') +
        `<div class="pb"><i style="width:${pct}%"></i></div>` +
        box(stats, 'note stats') +
        stages()
          .map(
            (n, i) =>
              `<div class="stg ${n < stage ? 'done' : n === stage ? 'now' : ''}"><em>${n < stage ? '✓' : i + 1}</em>${t(state.only_panel ? 'update' : ['download', 'validate', 'transfer', 'check'][n])}</div>`,
          )
          .join('') +
        box(t('wait'), 'okb bottom')
      footer = button('stop', t('stop'), '', busy)
      break
    }
    case 7:
      html =
        `<div class="center">${error ? '' : icon('ready')}<strong>${t(!error ? (disk ? 'usbReady' : 'ready') : error === 'cancel' ? 'cancel' : 'error')}</strong>` +
        box(t(disk ? (error || 'usbDone') : error === 'cancel' ? 'paused' : !error ? 'untouched' : error), error ? 'warn' : 'note') +
        (disk && error ? box(t('partial'), 'warn') : '') + '</div>'
      footer = disk && error ? button('home', t('back')) : error
        ? button('home', t('back')) + button('retry', t('retry'), 'pri')
        : button('home', t('again')) + button('finish', t('finish'), 'pri')
      break
  }
  if (page > 0 && page < 5) footer += button('next', t('next'), 'pri', !enabled)
  if (error && page !== 7) html += box(t(error), 'warn')
  const dots =
    page > 0 && page < 6
      ? '<div class="dots">' +
        [1, 2, 3, 4, 5].map((n) => `<i class="${n <= page ? 'on' : ''}"></i>`).join('') +
        '</div>'
      : ''
  const top =
    page === 7
      ? ''
      : `<div class="top">${page === 0 ? icon('logo') : ''}<span class="t">${titles[page]}</span></div>`
  const scroll = main.dataset.page === String(page) ? main.querySelector('.body').scrollTop : 0
  main.dataset.page = page
  main.innerHTML =
    top +
    dots +
    `<section class="body ${page ? '' : 'home'}">${html}</section><footer class="foot">${footer}</footer>`
  main.querySelector('.body').scrollTop = scroll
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
    release = `ArcherOS ${info.version} · ${consoles[id][0]} · ${gb(info.size_bytes)}`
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
    ].find((k) => message.includes(k)) ||
    (/offline|release|JSON|HTTP/.test(message) ? 'network' : 'invalid')
  )
}
async function write() {
  if (state.card !== 'sim' && (!selected() || !state.confirmed)) return
  progress = { stage: stages()[0], done: 0, total: 0 }
  started = performance.now()
  firstByte = 0
  go(6)
  try {
    const { card, console, source, only_panel, verify, wifi, digest } = state
    await invoke('start', {
      request: { card, console, source, only_panel, verify, wifi, digest, panel: panel(),
        confirmed: !!state.confirmed },
    })
  } catch (e) {
    error = reason(e)
  }
  busy = false
  page = 7
  render()
}

async function pick(kind) {
  busy = true
  const btn = main.querySelector(`[data-action="${kind}"]`)
  btn.textContent = '…'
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
  const el = event.target
  if (el.tagName === 'SELECT') {
    localStorage.language = el.value
    location.reload()
    return
  }
  state[el.dataset.key] = el.checked
  if (el.dataset.key === 'wifi' && !release) previewRelease()
  render()
}
main.onclick = async (event) => {
  const action = event.target.closest('button')?.dataset.action
  if (!action || busy) return
  try {
    if (action === 'retry') {
      if (error === 'changed') await native('restart')
      return write()
    }
    error = ''
    if (action === 'home') return go(0)
    if (action === 'back') return window.goBack()
    if (action === 'next') return go(flow()[flow().indexOf(page) + 1])
    if (action === 'flash' || action === 'screen') {
      state.only_panel = action === 'screen'
      return go(state.only_panel ? 3 : 1)
    }
    if (action === 'local' || action === 'panel') return pick(action)
    if (action === 'finish' || action === 'generator') return await native(action)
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
    if (action === 'latest' || action === 'sample') state.source = action
    if (action === 'sim') state.card = 'sim'
    if (action.startsWith('usb-') && physical()) {
      state.card = action.slice(4)
      state.verify = true
      state.confirmed = false
    }
    if (Object.hasOwn(consoles, action)) {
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

async function init() {
  await listen('progress', ({ payload }) => {
    if (page !== 6) return
    if (progress.stage !== payload.stage) {
      started = performance.now()
      firstByte = payload.done
    }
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
