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
  rows,
  panel,
  home,
} from './ui.mjs'
const {
  core: { invoke },
  event: { listen },
  dialog,
} = window.__TAURI__
let lang = {}
const SUPPORTED_LOCALES = ['en', 'pt-BR', 'es', 'zh', 'ru']

async function initI18n() {
  try {
    const osLocale = localStorage.language || (await invoke('get_locale'))
    const normalized = (osLocale || 'en').replace('_', '-')
    let locale = SUPPORTED_LOCALES.find((l) => normalized.startsWith(l))
    if (!locale) {
      const langPart = normalized.split('-')[0]
      locale = SUPPORTED_LOCALES.find((l) => l.startsWith(langPart)) || 'en'
    }
    document.documentElement.lang = locale
    const resp = await fetch(`i18n/${locale}.json`)
    lang = await resp.json()
  } catch (_) {
    document.documentElement.lang = 'en'
    try {
      const r = await fetch('i18n/en.json')
      lang = await r.json()
    } catch (_) {}
  }
}

function t(key, rep) {
  let s = lang[key] || key
  if (rep) for (const [k, v] of Object.entries(rep)) s = s.split(`{${k}}`).join(v)
  return s
}

const CONSOLES = {
  original: { family: 'original', name: () => t('original_name') },
  clone: { family: 'clone', name: () => t('clone_name') },
  soysauce: { family: 'original', name: () => t('soysauce_name') },
  g350: { family: 'clone', name: () => t('g350_name') },
  r36ultra: { family: 'original', name: () => t('r36ultra_name') },
  // The XF35H device tree carries its screen: no panel overlay step.
  xf35h: { family: 'clone', name: () => t('xf35h_name'), overlay: false },
  'rg43v-pro': { family: 'aislpc', name: () => 'RG43V PRO' },
  'rg43h-pro': { family: 'aislpc', name: () => 'RG43H PRO' },
  'rg52-mini': { family: 'aislpc', name: () => 'RG52 MINI' },
}
const FAMILY_NAMES = { original: 'original_name', clone: 'clone_name', aislpc: 'aislpc_name' }

function familyOf(id) {
  return CONSOLES[id]?.family || null
}
function isAislpc(id) {
  return familyOf(id) === 'aislpc'
}
function takesOverlay(id) {
  return !isAislpc(id) && CONSOLES[id]?.overlay !== false
}
function consoleName(id) {
  return CONSOLES[id] ? CONSOLES[id].name() : String(id)
}

function isNoImageError(e) {
  return /no image found for/i.test(String(e))
}

// ---------------------------------------------------------------------------
// Image selection
// ---------------------------------------------------------------------------
// Release images name their family (...-original.img.gz / ...-clone.img.gz /
// ...-aislpc.img.gz). A local file of another family would get this
// console's boot setup on the wrong bootloader or board, so it is refused.
// R36S names without a marker (older releases) are left to the user on
// Game Console entries, but are never an AISLPC image.
function imageVariantOf(name) {
  const base = String(name).split(/[/\\]/).pop().toLowerCase()
  if (/-aislpc(?![a-z])/.test(base)) return 'aislpc'
  if (/-clone(?![a-z])/.test(base)) return 'clone'
  if (/-original(?![a-z])/.test(base)) return 'original'
  if (base.startsWith('archr-r36s')) return 'r36s'
  return null
}

function imageMismatch(name) {
  const expected = familyOf(selectedConsole)
  let found = imageVariantOf(name)
  if (found === 'r36s') {
    if (expected !== 'aislpc') return null
    found = 'original'
  }
  if (!found || !expected || found === expected) return null
  return t('image_variant_mismatch', {
    image: t(FAMILY_NAMES[found]),
    console: consoleName(selectedConsole),
  })
}
const FLASHER_ISSUES_URL = 'https://github.com/archr-linux/archr-flasher/issues/new'
function buildIssueUrl(rawMsg, log, appVersion, osName) {
  // First line of the raw error doubles as the issue title; err:* tokens
  // are stable and searchable.
  const firstLine = (rawMsg.split('\n')[0] || 'flash error').slice(0, 120)
  const title = `[flash-error] ${firstLine} (v${appVersion}, ${osName})`
  const bodyFor = (logPart, truncated) =>
    `**Error:** \`${firstLine}\`\n**Version:** ${appVersion}\n**OS:** ${osName}\n\n` +
    `<!-- Please describe what you were doing. -->\n\n**Flash log${truncated ? ' (older lines trimmed to fit)' : ''}:**\n` +
    '```\n' +
    logPart +
    '\n```\n'
  const urlFor = (body) =>
    `${FLASHER_ISSUES_URL}?title=${encodeURIComponent(title)}&body=${encodeURIComponent(body)}`

  let logPart = log || '(log file empty)'
  let truncated = false
  let url = urlFor(bodyFor(logPart, truncated))
  while (url.length > 6000 && logPart.length > 0) {
    truncated = true
    // Drop from the start, a line at a time, keeping the failing tail.
    const cut = logPart.indexOf(
      '\n',
      Math.max(200, logPart.length - Math.floor((logPart.length * 5000) / url.length)),
    )
    logPart =
      cut > 0 && cut < logPart.length - 1
        ? logPart.slice(cut + 1)
        : logPart.slice(Math.floor(logPart.length / 2))
    url = urlFor(bodyFor(logPart, truncated))
  }
  return url
}
async function openExternalUrl(url) {
  if (window.__TAURI__?.opener?.openUrl) {
    await window.__TAURI__.opener.openUrl(url)
  } else if (window.__TAURI__?.shell?.open) {
    await window.__TAURI__.shell.open(url)
  } else {
    window.open(url, '_blank', 'noopener')
  }
}
function translateError(msg) {
  if (typeof msg !== 'string') msg = String(msg)
  const patterns = [
    [/cancelled|canceled/i, 'flash_cancelled'],
    [/not enough temp space/i, 'error_no_space'],
    [/device not found|was the sd card removed/i, 'error_device_removed'],
    [/not a removable/i, 'error_not_removable'],
    // Explicit storage errors take precedence over incidental words in paths.
    [
      /err:image_no_board_config\s+extlinux\/extlinux\.conf\.rg43h-pro\b(?: is (?:empty|not in this image)| \(missing extlinux\/extlinux\.conf\.rg43h-pro\)| \(no FDT directive\)|$)/i,
      'error_rg43h_config',
    ],
    [/err:image_no_board_config/i, 'error_no_board_config'],
    [/err:verify_read/i, 'error_verify_read'],
    [/err:write_protected/i, 'error_write_protected'],
    [/err:folder_protection/i, 'error_folder_protection'],
    [/err:device_busy/i, 'error_device_busy'],
    [/err:card_in_use/i, 'error_card_in_use'],
    [/err:media/i, 'error_media'],
    [/err:open_device/i, 'error_open_device'],
    [/err:dd_write|err:write_failed/i, 'error_write_failed'],
    [/err:mount_boot/i, 'error_mount_boot'],
    [/verify_failed/i, 'error_verify_failed'],
    [/no image found for 'aislpc'/i, 'error_no_image_aislpc'],
    [/no.*image.*found/i, 'error_no_image'],
    [/^offline:|network|dns|connect|timeout|reqwest::Error|tcp.*reset/i, 'error_network'],
    [/checksum.*fail|sha256 mismatch/i, 'error_checksum_failed'],
    [
      /failed to run pkexec|osascript error|failed to run powershell|failed to run authopen/i,
      'error_privilege',
    ],
    [/not authorized|dismissed/i, 'error_privilege'],
    [/decompress error|xzdecoder/i, 'error_decompress'],
    [/write error|flush error/i, 'error_write_failed'],
    [/cannot open image/i, 'error_open_image'],
    [/cannot write helper|cannot set script|cannot write params|cannot create temp/i, 'error_prepare_flash'],
    [/dd error:/i, null],
    [/flash failed/i, 'error_flash_failed'],
    [/invalid device|invalid disk/i, 'error_invalid_device'],
  ]
  const cause = msg.replace(/ \(log: [^\n]*\)$/, '')
  for (const [regex, key] of patterns) {
    if (regex.test(cause)) {
      if (key === null) break
      return t(key)
    }
  }
  return t('error') + ': ' + msg
}
let page = 0,
  busy = false,
  selectedConsole = 'original',
  selectedDisk = null,
  disks = []
let imagePath = '',
  local = false,
  release = null,
  releaseNote = '',
  download = null
let dtbo = '',
  skip = false,
  verify = true,
  boots = [],
  overlay = null,
  applied = false
let progress = {},
  speed = '',
  error = '',
  notice = '',
  version = ''
const basename = (path) => path.split(/[/\\]/).pop()
const size = (n) =>
  (n / 1e9).toLocaleString(document.documentElement.lang, { maximumFractionDigits: 2 }) + ' GB'
const model = () => consoleName(selectedConsole)
const flow = () => (takesOverlay(selectedConsole) ? [1, 2, 3, 4, 5] : [1, 2, 4, 5])
const remote = () => ({ variant: familyOf(selectedConsole) })
const releaseName = () => (release ? 'ArcherOS ' + release.version : 'ArcherOS')
const diskName = (d) => d?.name.replace(' (' + d.size_human + ')', '') || ''
function render() {
  const id = selectedConsole,
    disk = selectedDisk
  const capacity = disk?.size_human || ''
  const target = diskName(disk)
  const image = local ? basename(imagePath) : releaseName()
  const summary = [
    [tr('model'), model()],
    [tr('image'), image],
  ]
  const device = [
    [tr('reader'), target],
    [tr('card'), disk?.device + ' · ' + capacity],
  ]
  const back = btn('back', tr('back'), 'back')
  let content = '',
    footer = back,
    enabled = true,
    name = model(),
    detail = image
  const bytes = progress.bytes_total ? size(progress.bytes_done) + ' / ' + size(progress.bytes_total) : ''
  switch (page) {
    case 0:
      detail = 'Flasher ' + version
      content = home(false)
      footer = link('guide', tr('guide'), 'book-open')
      break
    case 1: {
      detail = isAislpc(id) ? 'AISLPC' : 'Game Console'
      const subtitles = {
        g350: tr('clone'),
        r36ultra: tr('original'),
        xf35h: tr('clone'),
      }
      content = models(
        Object.fromEntries(Object.keys(CONSOLES).map((key) => [key, [consoleName(key), subtitles[key]]])),
        id,
      )
      break
    }
    case 2:
      content =
        heading('system', tr('from')) +
        option(
          'latest',
          tr('latest'),
          release
            ? releaseName() + (release.size_bytes ? ' · ' + size(release.size_bytes) : '')
            : releaseNote || t('checking_version'),
          !local,
          'cloud-download',
        ) +
        option('local', tr('local'), local ? image : '.img.gz · .img.xz · .img', local, 'folder-open') +
        link('save', tr('save'), 'download') +
        (download
          ? meter(
              download.percent,
              size(download.downloaded_bytes) + ' / ' + size(download.total_bytes),
              '',
              [],
              0,
            )
          : release?.expected_sha256
            ? note(tr('integrity'), '', 'shield-check')
            : '')
      break
    case 3:
      content =
        heading('panel', tr('match')) +
        panel(basename(dtbo), skip) +
        check('skip', tr('skip'), skip) +
        (skip ? note(t('overlay_skip_hint'), 'warn', 'triangle-alert') : '')
      enabled = skip || !!dtbo
      break
    case 4:
      name = 'microSD'
      detail = target
      content =
        heading('choose', tr('capacity')) +
        disks
          .map((d, i) =>
            option(
              'disk-' + i,
              diskName(d),
              d.device,
              disk === d,
              'hard-drive',
              '<b>' + esc(d.size_human) + '</b><i class="radio"></i>',
            ),
          )
          .join('') +
        (disk
          ? rows([
              [tr('device'), disk.device],
              [tr('card'), capacity],
            ])
          : '') +
        link('refresh', tr('refresh'), 'refresh-cw') +
        note(tr('erase'), 'warn', 'triangle-alert')
      enabled = !!disk
      break
    case 5:
      content =
        heading('confirm') +
        rows([
          ...summary,
          ...(takesOverlay(id) ? [[tr('screen'), skip ? tr('skip') : basename(dtbo)]] : []),
          ...device,
        ]) +
        check('verify', tr('verify'), verify) +
        note(tr('danger'), 'danger', 'triangle-alert')
      footer += btn('write', tr('write'), 'red')
      break
    case 6:
    case 7: {
      const labels = [tr('prepare'), tr('transfer'), ...(verify ? [tr('check')] : [])]
      content =
        heading(page === 7 ? 'checking' : 'writing', target + ' · ' + capacity) +
        meter(
          progress.percent || 0,
          bytes || t(progress.stage),
          progress.stats || '',
          labels,
          progress.step,
        ) +
        note(tr('wait'), '', 'unplug')
      footer = ''
      break
    }
    case 8:
      content =
        (verify ? status(tr('verified')) : '') +
        heading('done', tr('eject')) +
        rows([...summary, [tr('card'), target + ' · ' + capacity]]) +
        note(tr('boot'))
      footer = btn('home', tr('again'), 'secondary') + btn('finish', tr('finish'), 'primary', 'check')
      break
    case 9:
    case 10: {
      const mismatch = page === 10
      name = target
      detail = 'microSD · ' + capacity
      content =
        status(tr(mismatch ? 'different' : 'interrupted'), true) +
        heading(
          mismatch
            ? 'mismatch'
            : /device not found|was the sd card removed/i.test(error)
              ? 'lost'
              : 'interrupted',
          translateError(error),
        ) +
        rows([...device, ...(bytes ? [[tr(mismatch ? 'check' : 'transfer'), bytes]] : [])]) +
        (/verify_failed|err:media|device not found|sd card removed/i.test(error)
          ? note(tr(mismatch ? 'retry' : 'reconnect'), 'warn', mismatch ? 'refresh-cw' : 'unplug')
          : '') +
        link('report', tr('report'), 'file-text')
      footer = btn('home', tr('start'), 'back') + btn('refresh', tr('select'), 'primary', 'arrow-right')
      break
    }
    case 11:
      name = tr('panel')
      detail = '.dtbo'
      content =
        heading('display', tr('only')) +
        (boots.length > 1
          ? boots
              .map((path, i) => option('boot-' + i, path, '', overlay?.boot_path === path, 'hard-drive'))
              .join('')
          : '') +
        (overlay
          ? rows([
              [tr('card'), overlay.boot_path],
              [
                tr('screen'),
                [overlay.current_panel_name, overlay.variant].filter(Boolean).join(' · ') ||
                  t('overlay_none'),
              ],
            ])
          : boots.length
            ? ''
            : note(t('overlay_no_sd'))) +
        (applied
          ? status(t('overlay_applied'))
          : link('rescan', tr('refresh'), 'refresh-cw') + panel(basename(dtbo)))
      footer = applied
        ? btn('home', tr('finish'), 'primary', 'check')
        : back + btn('apply', tr('apply'), 'primary', 'check', !overlay || !dtbo)
      break
  }
  if (page >= 5 && page <= 7) {
    name = 'microSD · ' + capacity
    detail = model()
  }
  if (page >= 1 && page <= 4)
    footer += btn('next', tr(page === 4 ? 'reviewBtn' : 'next'), 'primary', 'arrow-right', !enabled)
  if (error && page !== 9 && page !== 10)
    content = note(translateError(error), 'danger', 'triangle-alert') + content
  if (notice) content += note(notice)
  if (speed && page >= 6 && page <= 8) content += note(speed)
  draw({
    page,
    id,
    steps: page >= 1 && page <= 5 ? flow() : [],
    content,
    footer,
    name,
    detail,
    capacity,
    busy,
  })
  document.querySelector('main').inert = busy
}
function resetImage() {
  imagePath = ''
  local = false
  release = null
  releaseNote = ''
  dtbo = ''
  skip = false
  selectedDisk = null
}
async function refreshDisks() {
  page = 4
  disks = []
  selectedDisk = null
  render()
  disks = await invoke('list_disks')
}
async function readOverlay(bootPath) {
  overlay = null
  const info = await invoke('read_overlay', { bootPath })
  if (!info.has_archr) {
    notice = t('overlay_not_archr')
    return
  }
  overlay = { ...info, boot_path: bootPath }
}
async function scan() {
  page = 11
  boots = []
  overlay = null
  applied = false
  render()
  boots = await invoke('find_archr_sd')
  if (boots.length === 1) await readOverlay(boots[0])
}
async function preview() {
  const id = selectedConsole
  try {
    const result = await invoke('check_latest_release', remote())
    if (id === selectedConsole && page === 2 && !imagePath) release = result
  } catch (e) {
    if (id === selectedConsole) releaseNote = t(isNoImageError(e) ? 'not_in_release' : 'offline')
  }
  if (page === 2) render()
}
async function next() {
  if (page === 2) {
    if (!local && !imagePath) {
      download = { percent: 0, downloaded_bytes: 0, total_bytes: release?.size_bytes || 0 }
      render()
      const file = await invoke('download_image', remote())
      release = { ...release, ...file }
      imagePath = file.path
    }
    const mismatch = imageMismatch(imagePath)
    if (mismatch) {
      notice = mismatch
      return
    }
  }
  if ((page === 3 && !dtbo && !skip) || (page === 4 && !selectedDisk)) return
  const steps = flow()
  const target = steps[steps.indexOf(page) + 1]
  if (target === 4) return refreshDisks()
  page = target
  if (page === 2 && !release) void preview()
}
async function write() {
  if (page !== 5 || !selectedDisk || !imagePath || (takesOverlay(selectedConsole) && !dtbo && !skip)) return
  const mismatch = imageMismatch(imagePath)
  if (mismatch) {
    notice = mismatch
    return
  }
  const disk = selectedDisk.name + ' · ' + selectedDisk.device
  if (
    !(await dialog.ask(t('confirm_text', { disk }) + '\n\n' + t('confirm_warning'), {
      title: t('confirm_title'),
      kind: 'warning',
    }))
  )
    return
  page = 6
  speed = ''
  progress = { stage: 'writing', step: 0, start: performance.now(), first: 0 }
  render()
  try {
    await invoke('flash_image', {
      imagePath,
      device: selectedDisk.device,
      overlayPath: !takesOverlay(selectedConsole) || skip ? '' : dtbo,
      variant: selectedConsole,
      verify,
    })
    page = 8
  } catch (e) {
    if (String(e) === 'cancelled') {
      notice = t('flash_cancelled')
      page = 5
      return
    }
    error = String(e)
    page = /verify_failed/i.test(error) ? 10 : 9
  }
}
async function showReport() {
  const report = document.querySelector('dialog')
  let log = ''
  try {
    log = await invoke('get_flash_log')
  } catch {}
  report.innerHTML =
    '<h2>' +
    esc(t('error_report_title')) +
    '</h2><p>' +
    esc(t('error_report_hint')) +
    '</p><pre></pre><footer>' +
    btn('close', t('error_report_close'), 'secondary') +
    btn('github', t('error_report_github'), 'primary') +
    '</footer>'
  report.querySelector('pre').textContent = error + '\n' + log
  report.onclick = async (event) => {
    const action = event.target.closest('button')?.dataset.action
    if (action === 'close') report.close()
    if (action === 'github') {
      const os = /Mac/.test(navigator.userAgent)
        ? 'macOS'
        : /Win/.test(navigator.userAgent)
          ? 'Windows'
          : 'Linux'
      await openExternalUrl(buildIssueUrl(error, log, version, os))
    }
  }
  report.showModal()
}
async function handle(action) {
  if (action === 'report') return showReport()
  error = ''
  notice = ''
  if (Object.hasOwn(CONSOLES, action)) {
    if (action !== selectedConsole) resetImage()
    selectedConsole = action
    return
  }
  if (action.startsWith('disk-')) {
    selectedDisk = disks[Number(action.slice(5))]
    return
  }
  if (action.startsWith('boot-')) return readOverlay(boots[Number(action.slice(5))])
  switch (action) {
    case 'guide':
      return openExternalUrl(
        'https://arch-r.io/' +
          (document.documentElement.lang === 'pt-BR' ? 'pt-BR/' : '') +
          'docs/installation',
      )
    case 'generator':
      if (await dialog.ask(t('generator_warn_text'), { title: t('generator_warn_title'), kind: 'warning' }))
        await openExternalUrl('https://arch-r.io/overlay-generator/')
      break
    case 'home':
    case 'finish':
      page = 0
      selectedConsole = 'original'
      resetImage()
      verify = true
      break
    case 'flash':
      page = 1
      break
    case 'screen':
    case 'rescan':
      return scan()
    case 'apply':
      if (!overlay || !dtbo) return
      await invoke('apply_custom_overlay', { bootPath: overlay.boot_path, dtboPath: dtbo })
      applied = true
      overlay.current_panel_name = basename(dtbo)
      break
    case 'next':
      return next()
    case 'back':
      if (page === 5) return refreshDisks()
      if (page === 11 || page === 1) {
        page = 0
        resetImage()
        selectedConsole = 'original'
      } else page = flow()[flow().indexOf(page) - 1]
      break
    case 'refresh':
      return refreshDisks()
    case 'write':
      return write()
    case 'latest':
      if (local) imagePath = ''
      local = false
      if (!release) void preview()
      break
    case 'local': {
      const path = await dialog.open({
        filters: [{ name: 'ArcherOS Image', extensions: ['img', 'xz', 'gz'] }],
      })
      if (path) {
        const mismatch = imageMismatch(path)
        if (mismatch) {
          notice = mismatch
          return
        }
        local = true
        imagePath = path
      }
      break
    }
    case 'panel': {
      const file = await dialog.open({
        filters: [{ name: 'Overlay (mipi-panel.dtbo)', extensions: ['dtbo'] }],
      })
      if (file) {
        dtbo = String(file.path || file)
        skip = false
      }
      break
    }
    case 'save': {
      const info = await invoke('check_latest_release', remote())
      const dest = await dialog.save({
        defaultPath: info.image_name,
        filters: [{ name: 'ArcherOS Image', extensions: ['gz', 'xz'] }],
      })
      if (dest) {
        download = { percent: 0, downloaded_bytes: 0, total_bytes: info.size_bytes }
        render()
        const file = await invoke('save_image', { ...remote(), dest: String(dest) })
        notice = t('image_saved', { path: file.path })
      }
      break
    }
  }
}
document.querySelector('main').onclick = async (event) => {
  const action = event.target.closest('button')?.dataset.action
  if (!action || busy) return
  busy = true
  render()
  try {
    await handle(action)
  } catch (e) {
    error = String(e)
  } finally {
    busy = false
    download = null
    render()
  }
}
document.onchange = (event) => {
  if (busy) return
  const el = event.target
  if (el.tagName === 'SELECT') {
    localStorage.language = el.value
    location.reload()
    return
  }
  if (el.dataset.key === 'skip') skip = el.checked
  if (el.dataset.key === 'verify') verify = el.checked
  render()
}
function onProgress({ payload }) {
  if (page !== 6 && page !== 7) return
  const { stage, bytes_done, bytes_total } = payload
  const step = stage === 'verifying' ? 2 : stage.startsWith('writing') ? 1 : progress.step
  const now = performance.now()
  const start = progress.stage === stage ? progress.start : now
  const first = progress.stage === stage ? progress.first : bytes_done
  const rate = (bytes_done - first) / 1e3 / (now - start)
  const stats =
    bytes_total && rate > 0 && Number.isFinite(rate)
      ? rate.toFixed(1) + ' MB/s · ' + Math.ceil((bytes_total - bytes_done) / 1e6 / rate) + ' s'
      : ''
  progress = { ...payload, step, start, first, stats }
  page = step === 2 ? 7 : 6
  render()
}
async function init() {
  await initI18n()
  chrome(false)
  await listen('download-progress', ({ payload }) => {
    if (download) {
      download = payload
      render()
    }
  })
  await listen('flash-progress', onProgress)
  await listen('sd-speed-result', ({ payload: { quality, speed_mbs } }) => {
    speed = t(
      quality === 'slow' ? 'sd_slow_warning' : quality === 'medium' ? 'sd_medium_info' : 'sd_fast_info',
      { speed: speed_mbs },
    )
    render()
  })
  version = await invoke('get_version').catch(() => '')
  render()
  try {
    const update = await invoke('check_app_update').catch(() => null)
    if (update && !busy && page === 0) {
      busy = true
      render()
      const [version] = update.split('|')
      if (
        await dialog.ask(t('app_update_text', { version }), { title: t('app_update_title'), kind: 'info' })
      ) {
        notice = t('app_updating')
        render()
        await invoke('install_app_update')
      }
    } else return
  } catch (e) {
    error = String(e)
    notice = ''
  }
  busy = false
  render()
}
init()
