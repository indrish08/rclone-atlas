import { describe, expect, it } from 'vitest'

import { formatBytes, toBigInt } from './bytes'
import { joinPath, parentOf, segments } from './paths'

describe('remote paths', () => {
  it('joins and splits without OS normalisation', () => {
    const root = { remote: 'gd', path: '' }
    const a = joinPath(root, 'Café')
    expect(a.path).toBe('Café')
    expect(joinPath(a, 'x\\y').path).toBe('Café/x\\y')
    expect(parentOf(a)).toEqual(root)
    expect(parentOf(root)).toBeNull()
    expect(segments({ remote: 'gd', path: 'a/b' }).map((s) => s.path)).toEqual(['', 'a', 'a/b'])
  })
})

describe('byte counts', () => {
  it('handles numbers, big strings and unknown', () => {
    expect(formatBytes(null)).toBe('—')
    expect(formatBytes(1536)).toBe('1.5 KB')
    expect(toBigInt('9007199254740993')).toBe(9007199254740993n)
  })
})
