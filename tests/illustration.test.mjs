import test from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { illustration } from '../mobile/illustration.mjs'

test('each supported console has its own shell and a matching Ellegance capture', () => {
  const ids = ['original', 'clone', 'soysauce', 'g350', 'r36ultra', 'rg43v-pro', 'rg43h-pro', 'rg52-mini']
  const seen = new Set()
  for (const id of ids) {
    const art = illustration(id)
    assert.equal(art.id, id)
    const shell = readFileSync(new URL('../mobile/art/' + art.shell, import.meta.url), 'utf8')
    assert.match(shell, /<svg /)
    seen.add(shell)
    const png = readFileSync(new URL('../mobile/art/' + art.screen, import.meta.url))
    assert.deepEqual([png.readUInt32BE(16), png.readUInt32BE(20)], art.size)
    assert.deepEqual(
      art.size,
      id === 'rg52-mini' ? [1280, 720] : id.startsWith('rg') ? [1024, 768] : [640, 480],
    )
  }
  assert.equal(seen.size, ids.length)
})
test('unknown or missing consoles preview the original without accepting a file path', () => {
  for (const id of [undefined, null, '', 'constructor', '__proto__', '../bad'])
    assert.equal(illustration(id), illustration('original'))
})
