import { illustration } from './illustration.mjs'
import { text as tr, locales } from './copy.mjs'
import { shapes, cardShape } from './icons.mjs'
export const esc = (s) =>
  String(s ?? '')
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;')
export const glyph = (name, size = 20) =>
  name
    ? `<svg aria-hidden="true" width="${size}" height="${size}" viewBox="0 0 24 24" stroke="currentColor" stroke-width="1.8" fill="none" stroke-linecap="round" stroke-linejoin="round">${shapes[name]}</svg>`
    : ''
export const btn = (action, label, kind = '', icon = '', disabled = false) =>
  `<button class="btn ${kind}" data-action="${action}" ${disabled ? 'disabled' : ''}>${kind === 'back' ? glyph('arrow-left') : ''}${esc(label)}${glyph(icon)}</button>`
export const link = (id, label, icon = 'arrow-up-right') =>
  `<button class="link" data-action="${id}">${glyph(icon, 18)}${esc(label)}</button>`
export const option = (
  id,
  title,
  subtitle = '',
  selected = false,
  icon = '',
  tail = '<i class="radio"></i>',
) =>
  `<button class="opt card ${selected ? 'sel' : ''}" data-action="${esc(id)}" aria-pressed="${selected}">${glyph(icon, 25)}<div class="opttext"><strong>${esc(title)}</strong>${subtitle ? `<small><span>${esc(subtitle)}</span></small>` : ''}</div>${tail}</button>`
export const rows = (items) =>
  '<div class="rows">' +
  items.map(([k, v]) => `<div><span>${esc(k)}</span><b>${esc(v)}</b></div>`).join('') +
  '</div>'
export const note = (msg, cls = '', icon = 'info') =>
  `<div class="note ${cls}">${glyph(icon)}<div>${esc(msg)}</div></div>`
export const check = (key, label, on) =>
  `<label class="check"><input type="checkbox" data-key="${key}" ${on ? 'checked' : ''}>${esc(label)}</label>`
export const heading = (key, desc = '') => `<h1>${tr(key)}</h1>${desc ? `<p>${esc(desc)}</p>` : ''}`
export const status = (label, bad = false) =>
  `<div class="status ${bad ? 'bad' : ''}">${glyph(bad ? 'circle-alert' : 'circle-check', 26)}${esc(label)}</div>`
export const panel = (file, skip = false) =>
  (file
    ? option('panel', file, tr('selected'), !skip, 'file-check-corner', glyph('check', 22)) +
      link('panel', tr('other'), 'folder-open')
    : option('panel', tr('pick'), 'mipi-panel.dtbo', false, 'folder-open', glyph('arrow-right'))) +
  `<section><strong>${tr('need')}</strong><p>${tr('generate')}</p>${link('generator', tr('generator'))}</section>`
export function home(mobile, allowPanel = true) {
  return (
    heading('home', tr('intro')) +
    option('flash', tr('flash'), tr('install'), false, 'hard-drive-download', glyph('arrow-right')) +
    (allowPanel
      ? option(
          'screen',
          tr('display'),
          tr(mobile ? 'virtual' : 'only'),
          false,
          'monitor',
          glyph('arrow-right'),
        )
      : '')
  )
}
export function models(choices, selected) {
  const grid = (items) =>
    '<div class="g2 grid">' +
    items.map(([id, [name, detail]]) => option(id, name, detail, selected === id)).join('') +
    '</div>'
  const items = Object.entries(choices)
  return (
    heading('console', tr('board')) +
    '<div class="group">Game Console</div>' +
    grid(items.filter(([id]) => !id.startsWith('rg'))) +
    '<div class="group">AISLPC</div>' +
    grid(items.filter(([id]) => id.startsWith('rg')))
  )
}
export function updateMeter(pct, detail, stats) {
  const meter = document.querySelector('.meter')
  const value = Math.max(0, Math.min(100, pct))
  meter.querySelector('.value').firstChild.nodeValue = Math.floor(value)
  meter.querySelector('.bar b').style.width = value + '%'
  meter.querySelector('.split b').textContent = detail
  meter.querySelector('.split span').textContent = stats
}
export function meter(pct, detail, stats, labels, current) {
  // Switching steps recreates the SVG. Start it at the current phase of the one-second spin.
  const delay = -Math.round(performance.now() % 1000)
  const tasks = labels.map((label, i) => {
    const state = i < current ? 'ok' : i === current ? 'on' : ''
    const icon = i < current ? 'circle-check' : i === current ? 'loader-circle' : 'circle'
    const style = i === current ? ` style="--spin-delay:${delay}ms"` : ''
    return `<div class="${state}"${style}>${glyph(icon, 21)}${esc(label)}</div>`
  })
  return `<div class="meter"><div class="value">${Math.max(0, Math.min(100, Math.floor(pct)))}<span>%</span></div><div class="bar"><b style="width:${Math.min(100, Math.max(0, pct))}%"></b></div><div class="split"><b>${esc(detail)}</b><span>${esc(stats)}</span></div></div><div class="tasks">${tasks.join('')}</div>`
}
const brand = '<div class="brand"><img src="art/archeros.svg" alt="ArcherOS"><i></i>Flasher</div>'
export function chrome(mobile) {
  const locale = document.documentElement.lang.slice(0, 2)
  const menu = `<label class="lang">${glyph('globe', mobile ? 20 : 18)}${mobile ? '' : esc(locales[locale]) + glyph('chevron-down', 16)}<select aria-label="${tr('language')}">${Object.entries(
    locales,
  )
    .map(([key, v]) => `<option value="${key}" ${locale === key ? 'selected' : ''}>${v}</option>`)
    .join('')}</select></label>`
  const art =
    '<div class="art" aria-hidden="true"><div class="stripe"><b></b><i></i><u></u></div><div class="objects"></div></div>'
  const main = document.querySelector('main')
  if (!mobile)
    document.querySelector('aside').innerHTML =
      brand + art + '<div class="caption"><b></b><span></span></div>' + menu
  main.innerHTML =
    (mobile ? `<header>${brand}${menu}</header>` : '') +
    '<div class="crumb"></div>' +
    (mobile ? art : '') +
    '<article class="body"></article><footer class="foot"></footer>'
}
let previousControls
export function draw({ page, id, steps = [], content, footer, name, detail, capacity = '', busy = false }) {
  const main = document.querySelector('main')
  const scroll = main.dataset.page === String(page) ? main.querySelector('article').scrollTop : 0
  main.dataset.page = page
  document.body.className = (document.querySelector('aside') ? 'desktop' : 'mobile') + ' p' + page
  document.querySelector('select').disabled = busy
  document.querySelector('.crumb').innerHTML = steps
    .map(
      (step, i) =>
        `<div class="${step < page ? 'past' : step === page ? 'now' : ''}">${step < page ? glyph('check', 16) : `<em>0${i + 1}</em>`}${tr(['', 'model', 'image', 'screen', 'card', 'review'][step])}</div>`,
    )
    .join('')
  const caption = document.querySelector('.caption')
  if (caption) {
    caption.firstChild.textContent = name
    caption.lastChild.textContent = detail
  }
  const objects = document.querySelector('.objects')
  const model = illustration(id)
  const isSD = [4, 5, 6, 7, 9, 10].includes(page)
  const key = isSD ? 'sd' : model.id + (page === 0 ? '0' : '')
  if (objects.dataset.key !== key) {
    const last = objects.querySelector('.unit')
    const [x, y, w, h] = model.rect
    const device = `<div class="unit ${model.wide ? 'wide' : ''}" data-model="${model.id}"><img alt="" src="art/${model.shell}"><div class="screen" data-resolution="${model.size.join(' × ')}" style="left:${x}%;top:${y}%;width:${w}%;height:${h}%"><img alt="" src="art/${model.screen}"></div></div>`
    objects.innerHTML = (isSD ? '' : device) + (isSD || page === 0 ? cardShape : '')
    objects.dataset.key = key
    if (
      last &&
      last.dataset.model !== model.id &&
      !isSD &&
      page === 1 &&
      !matchMedia('(prefers-reduced-motion: reduce)').matches
    ) {
      const next = objects.firstChild
      objects.append(last)
      last.animate([{ opacity: 1 }, { opacity: 0 }], { duration: 220, fill: 'forwards' }).finished.then(
        () => last.remove(),
        () => last.remove(),
      )
      next.animate(
        [
          { opacity: 0, translate: '8px' },
          { opacity: 1, translate: '0px' },
        ],
        { duration: 240, easing: 'ease-out' },
      )
    }
  }
  const text = objects.querySelector('text')
  if (text) {
    text.setAttribute('font-size', capacity.length > 6 ? 30 : 38)
    text.textContent = capacity || 'microSD'
  }
  const focus = document.activeElement?.dataset.action
  const checked = document.activeElement?.dataset.key
  main.querySelector('article').innerHTML = content
  const controls = main.querySelector('footer')
  // Keep the cancel button mounted across progress events, including between pointerdown and click.
  if (previousControls !== footer) {
    controls.innerHTML = footer
    previousControls = footer
  }
  main.querySelector('article').scrollTop = scroll
  if (checked)
    [...main.querySelectorAll('input')]
      .find((el) => el.dataset.key === checked)
      ?.focus({ preventScroll: true })
  if (focus)
    [...main.querySelectorAll('button')]
      .find((b) => b.dataset.action === focus)
      ?.focus({ preventScroll: true })
}
