const models = [
  ['original', 'r36s', [6.5, 4.85, 83.7, 41.9]],
  ['clone', 'clone', [6.5, 4.85, 83.7, 41.9]],
  ['soysauce', 'soysauce', [6.5, 4.85, 83.7, 41.9]],
  ['g350', 'g350', [6.67, 4.86, 84.44, 44.36]],
  ['r36ultra', 'r36ultra', [6.5, 4.85, 83.7, 41.9]],
  // No XF35H art yet: it previews the clone shell.
  ['xf35h', 'clone', [6.5, 4.85, 83.7, 41.9]],
  ['rg43v-pro', 'rg43v-pro', [6.5, 4.45, 87, 47.45], [1024, 768]],
  ['rg43h-pro', 'rg43h-pro', [22.58, 6.36, 53.96, 83.64], [1024, 768], true],
  ['rg52-mini', 'rg52-mini', [22.63, 11.87, 54.74, 73.13], [1280, 720], true],
]
const frames = new Map(
  models.map(([id, name, rect, size = [640, 480], wide = false]) => {
    const screen = (size[0] === 1280 ? 'wide-' : 'home-') + size.join('x') + '.png'
    return [id, { id, shell: name + '.svg', rect, size, screen, wide }]
  }),
)
export function illustration(id) {
  return frames.get(id) ?? frames.get('original')
}
