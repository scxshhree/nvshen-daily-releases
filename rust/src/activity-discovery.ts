import type { ActivitySnapshot } from './types'

const POLL_MS = 300_000

export function activityDiscoveryDelay(snapshot: ActivitySnapshot): number {
  const nativeDelay = snapshot.discovery?.delay
  if (typeof nativeDelay === 'number' && Number.isInteger(nativeDelay) && nativeDelay >= 5 && nativeDelay <= 300)
    return nativeDelay * 1000
  let delay = POLL_MS
  if (Number.isFinite(snapshot.serverTime)) {
    for (const event of snapshot.activities) {
      const end = event.endsAt
      if (end === null || !Number.isFinite(end) || end <= 0) continue
      delay = Math.min(delay, end <= snapshot.serverTime ? 30_000 : (end + 2 - snapshot.serverTime) * 1000)
    }
  }
  return Math.max(5000, delay)
}

export function activityDiscoveryRetry(failures: number): number {
  return Math.min(POLL_MS, 30_000 * 2 ** Math.min(Math.max(0, failures - 1), 4))
}
