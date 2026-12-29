import { describe, expect, it } from 'vitest'
import { applyUiTokens, palette, uiTokens, workspaceTheme } from './ui-theme'

function luminance(hex: string) {
  const channels = hex.slice(1).match(/../g)!.map(value => parseInt(value, 16) / 255)
    .map(value => value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4)
  return channels[0] * 0.2126 + channels[1] * 0.7152 + channels[2] * 0.0722
}
function contrast(left: string, right: string) {
  const values = [luminance(left), luminance(right)].sort((a, b) => b - a)
  return (values[0] + 0.05) / (values[1] + 0.05)
}

describe('workspace visual tokens', () => {
  it('keeps all three text levels readable across dark surfaces', () => {
    for (const text of [palette.text, palette.secondary, palette.muted]) {
      for (const background of [palette.canvas, palette.surface, palette.raised, palette.overlay]) {
        expect(contrast(text, background), `${text} on ${background}`).toBeGreaterThanOrEqual(4.5)
      }
    }
  })
  it('keeps selected, semantic and action text readable without changing the brand', () => {
    expect(contrast(palette.actionText, palette.actionSubtle)).toBeGreaterThanOrEqual(4.5)
    expect(contrast(palette.canvas, palette.action)).toBeGreaterThanOrEqual(4.5)
    for (const color of [palette.action, palette.info, palette.warning, palette.danger]) {
      expect(contrast(color, palette.raised)).toBeGreaterThanOrEqual(4.5)
    }
  })
  it('uses the same tokens for custom surfaces and library components', () => {
    expect(workspaceTheme.common?.primaryColor).toBe(uiTokens['--ui-action'])
    expect(workspaceTheme.DataTable?.tdTextColor).toBe(uiTokens['--ui-text'])
    expect(workspaceTheme.common?.borderRadius).toBe(uiTokens['--ui-radius'])
    const target = document.createElement('div')
    applyUiTokens(target)
    for (const [key, value] of Object.entries(uiTokens)) expect(target.style.getPropertyValue(key)).toBe(value)
  })
})
