import type { GlobalThemeOverrides } from 'naive-ui'

export const palette = {
  canvas: '#101214',
  surface: '#15181c',
  raised: '#191c20',
  overlay: '#20242a',
  border: '#30343a',
  divider: '#292e34',
  text: '#e9ebee',
  secondary: '#a6adb7',
  muted: '#97a2af',
  action: '#66d4be',
  actionHover: '#8ae3cf',
  actionPressed: '#3ab39a',
  actionSubtle: '#20332f',
  actionText: '#81ddc7',
  info: '#8aade1',
  warning: '#e3b56e',
  danger: '#f28c98',
} as const

export const uiTokens = {
  '--ui-canvas': palette.canvas,
  '--ui-surface': palette.surface,
  '--ui-raised': palette.raised,
  '--ui-overlay': palette.overlay,
  '--ui-border': palette.border,
  '--ui-divider': palette.divider,
  '--ui-text': palette.text,
  '--ui-secondary': palette.secondary,
  '--ui-muted': palette.muted,
  '--ui-action': palette.action,
  '--ui-action-subtle': palette.actionSubtle,
  '--ui-action-text': palette.actionText,
  '--ui-info': palette.info,
  '--ui-warning': palette.warning,
  '--ui-danger': palette.danger,
  '--ui-space-1': '4px',
  '--ui-space-2': '8px',
  '--ui-space-3': '12px',
  '--ui-space-4': '16px',
  '--ui-space-6': '24px',
  '--ui-space-8': '32px',
  '--ui-radius': '5px',
} as const

export function applyUiTokens(target: HTMLElement) {
  for (const [name, value] of Object.entries(uiTokens)) target.style.setProperty(name, value)
}

export const workspaceTheme: GlobalThemeOverrides = {
  common: {
    primaryColor: palette.action,
    primaryColorHover: palette.actionHover,
    primaryColorPressed: palette.actionPressed,
    bodyColor: palette.canvas,
    cardColor: palette.raised,
    modalColor: palette.overlay,
    popoverColor: palette.overlay,
    borderColor: palette.border,
    textColorBase: palette.text,
    textColor1: palette.text,
    textColor2: palette.secondary,
    textColor3: palette.muted,
    placeholderColor: palette.muted,
    borderRadius: uiTokens['--ui-radius'],
    fontFamily: '"Microsoft YaHei UI", "Segoe UI", sans-serif',
    fontSize: '13px',
  },
  DataTable: {
    thColor: palette.raised,
    tdColor: palette.surface,
    tdColorHover: palette.overlay,
    borderColor: palette.divider,
    thTextColor: palette.secondary,
    tdTextColor: palette.text,
  },
  Button: { fontWeight: '500' },
}
