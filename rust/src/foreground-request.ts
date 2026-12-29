import { computed, shallowRef } from 'vue'
import { invoke } from '@tauri-apps/api/core'

export function newForegroundRequestId(): string {
  const crypto = globalThis.crypto
  if (crypto?.randomUUID) return crypto.randomUUID()
  if (!crypto?.getRandomValues) throw '当前设备无法创建请求标识'
  const bytes = crypto.getRandomValues(new Uint8Array(16))
  bytes[6] = (bytes[6]! & 15) | 64
  bytes[8] = (bytes[8]! & 63) | 128
  const hex = Array.from(bytes, b => b.toString(16).padStart(2, '0')).join('')
  return `${hex.slice(0,8)}-${hex.slice(8,12)}-${hex.slice(12,16)}-${hex.slice(16,20)}-${hex.slice(20)}`
}

type Command = 'shop_catalog_query' | 'public_profile_query' | 'public_partner_query'
  | 'public_nickname_search' | 'formation_query' | 'formation_query_hallows' | 'formation_preview' | 'formation_apply'
  | 'query_activity_snapshot' | 'query_activity_detail' | 'preview_activity_claims' | 'query_saved_account_roles'
  | 'labyrinth_merchant_snapshot' | 'labyrinth_merchant_buy'

export function useForegroundRequest() {
  const active = shallowRef<{ id: string; current: () => boolean } | null>(null)
  const stopping = shallowRef<string | null>(null)
  const busy = computed(() => active.value !== null)
  const canStop = computed(() => !!active.value?.current() && stopping.value !== active.value?.id)
  const stopId = computed(() => canStop.value ? active.value!.id : null)
  async function run<T>(command: Command, args: Record<string, unknown>, current: () => boolean) {
    if (active.value || !current()) throw '当前请求已变化'
    const ticket = { id: newForegroundRequestId(), current }
    active.value = ticket
    try {
      const result = await invoke<T>(command, { ...args, requestId: ticket.id })
      if (active.value !== ticket || !current()) throw '原请求所属页面或角色已变化'
      return result
    }
    finally {
      if (active.value === ticket) active.value = null
      if (stopping.value === ticket.id) stopping.value = null
    }
  }
  async function stop(requestId: string | null, afterInvalidation = false): Promise<boolean> {
    const ticket = active.value
    if (!ticket || ticket.id !== requestId || (!afterInvalidation && !ticket.current()) || stopping.value === ticket.id) return false
    stopping.value = ticket.id
    try {
      const stopped = await invoke<boolean>('stop_foreground_request', { requestId: ticket.id })
      if (!stopped && active.value === ticket && stopping.value === ticket.id) stopping.value = null
      return stopped && active.value === ticket && (afterInvalidation || ticket.current())
    } catch (cause) {
      if (active.value !== ticket || (!afterInvalidation && !ticket.current())) return false
      stopping.value = null
      throw cause
    }
  }
  function forget() { active.value = null; stopping.value = null }
  return { busy, stopId, run, stop, forget }
}
