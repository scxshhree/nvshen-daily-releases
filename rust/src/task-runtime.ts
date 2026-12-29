import type { CoreStatus, InventorySnapshot, LoginSnapshot, ResourceSnapshot } from './types'

export function runnableKeys(keys: string[], core: CoreStatus | null, orderedPreset = false): boolean {
  return keys.length > 0 && (orderedPreset || new Set(keys).size === keys.length)
    && keys.every(key => core?.executableTaskKeys.includes(key))
}
export function sameTaskSession(result: Pick<ResourceSnapshot, 'role' | 'generation'> | null, session: LoginSnapshot | null): boolean {
  return !!result && !!session && result.generation === session.generation
    && result.role.rid === session.selected?.rid && result.role.serverId === session.selected?.serverId
    && result.role.name === session.selected?.name
}
export function sameResourceSession(result: Pick<ResourceSnapshot, 'role' | 'generation'> | null, session: LoginSnapshot | null): boolean {
  return !!session?.connected && sameTaskSession(result, session)
}
export function sameInventorySession(result:InventorySnapshot|null,session:LoginSnapshot|null):boolean {
  return sameResourceSession(result,session) && result?.epoch===(session?.inventoryEpoch ?? 0)
}
