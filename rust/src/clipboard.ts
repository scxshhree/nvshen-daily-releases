import { invoke, isTauri } from '@tauri-apps/api/core'

export function writeClipboardText(text: string): Promise<void> {
  if (isTauri()) {
    return invoke<void>('application_write_clipboard', { text })
  }
  return navigator.clipboard.writeText(text)
}
