import { describe, expect, it } from 'vitest'
import appSource from './App.vue?raw'

describe('legacy history navigation', () => {
  it('offers legacy records beside the existing saved and session history views', () => {
    expect(appSource).toContain("ref<'saved'|'legacy'|'ledger'|'session'>('saved')")
    expect(appSource).toContain("historyView='saved'\">任务历史")
    expect(appSource).toContain("historyView='legacy'\">旧版记录")
    expect(appSource).toContain("historyView='session'\">本次会话")
  })

  it('mounts legacy records directly and preserves session-only clearing', () => {
    expect(appSource).toContain("import('./components/LegacyExecutionHistory.vue')")
    expect(appSource).toContain("<LegacyExecutionHistory v-else-if=\"historyView==='legacy'\" :archive-blocked-reason=\"legacyArchiveBlockedReason\" @refresh-migration=\"refreshMigration\" />")
    expect(appSource).toMatch(/<template v-else-if="historyView==='session'">[\s\S]*?@click="clearSessionLog"/)
    expect(appSource).not.toContain('HistoryWorkspace')
  })
})
