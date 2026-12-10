import { describe, expect, it } from 'vitest'

import { parseLocation } from './parseLocation'

describe('parseLocation', () => {
  it('parses and canonicalises', () => {
    expect(parseLocation(' gd:/Photos//2024/ ')).toEqual({
      ok: true,
      location: { remote: 'gd', path: 'Photos/2024' },
    })
    expect(parseLocation('gd:')).toEqual({ ok: true, location: { remote: 'gd', path: '' } })
  })
  it('rejects bad input', () => {
    expect(parseLocation('nocolon').ok).toBe(false)
    expect(parseLocation(':x').ok).toBe(false)
    expect(parseLocation('gd:a/../b').ok).toBe(false)
    expect(parseLocation('zz:a', ['gd'])).toEqual({ ok: false, error: 'Unknown remote “zz”' })
  })
})
