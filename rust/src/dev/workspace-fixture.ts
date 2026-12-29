import type { AccountStoreSnapshot } from '../types'

export function workspaceFixture(): AccountStoreSnapshot {
  return {
    revision: null,
    accounts: Array.from({ length: 12 }, (_, index) => ({
      id: `preview-${index + 1}`,
      account: `preview-account-${String(index + 1).padStart(2, '0')}`,
      channel: index % 2 ? 'h365' : 'gjx',
      note: '',
      enabled: true,
      hasPassword: false,
      primaryRole: { rid: index + 1, serverId: `demo_${index + 1}`, name: `示例角色 ${String(index + 1).padStart(2, '0')}` },
    })),
  }
}
