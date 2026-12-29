<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { NButton, NCheckbox, NInputNumber, NModal, NRadioButton, NRadioGroup } from 'naive-ui'
import { ListChecks, RotateCcw, Save } from '@lucide/vue'
import { applySavedSettings, settingsBusy, settingsLoaded, settingsState, type SettingsSnapshot } from '../settings'

type Mode = 'single' | 'tiers'
interface Choice {
  id: string; plot: number; diamonds: number; steps: number; choices: string[];
  defaultEnabled: boolean; enabled: boolean; times: number; locked: boolean
}
interface EditorState {
  revision: string | null; mode: Mode; choices: Choice[]; retainedRows: number;
  retainedRuns: number; retainedDiamonds: number; dailyLimit: number
}
type Edit = { mode: 'single' } | { mode: 'tiers'; choices: Pick<Choice, 'id' | 'enabled' | 'times'>[] }
const props = defineProps<{ revision: string | null; disabled: boolean }>()
const emit = defineEmits<{ busy: [value: boolean]; saved: [] }>()
const native = isTauri()
const opened = ref(false), reading = ref(false), saving = ref(false)
const notice = ref(''), error = ref(''), mode = ref<Mode>('single'), clearConfirmed = ref(false)
const original = ref<EditorState | null>(null), rows = ref<Choice[]>([])
const blocked = computed(() => !native || props.disabled || !settingsLoaded.value || settingsBusy.value || props.revision !== settingsState.value.revision)
let request = 0, alive = true

const whole = (value: unknown, min: number, max: number): value is number =>
  typeof value === 'number' && Number.isSafeInteger(value) && value >= min && value <= max
function readState(value: unknown, revision: string | null): EditorState {
  const state = value as EditorState | null
  if (!state || state.revision !== revision || (state.mode !== 'single' && state.mode !== 'tiers') ||
      !whole(state.dailyLimit, 1, 100) || !whole(state.retainedRows, 0, 20) ||
      !whole(state.retainedRuns, 0, 200) || !whole(state.retainedDiamonds, 0, Number.MAX_SAFE_INTEGER) ||
      !Array.isArray(state.choices) || !state.choices.length || state.choices.length > 20 ||
      !state.choices.every(row => row && whole(row.plot, 1, 0xffffffff) && whole(row.diamonds, 0, 0xffffffff) &&
        row.id === `${row.plot}_${row.diamonds}` && whole(row.steps, 1, 256) && whole(row.times, 0, 10) &&
        [row.defaultEnabled, row.enabled, row.locked].every(flag => typeof flag === 'boolean') &&
        Array.isArray(row.choices) && row.choices.length && row.choices.every(label => typeof label === 'string' && !!label)) ||
      new Set(state.choices.map(row => row.id)).size !== state.choices.length) {
    throw Error()
  }
  return state
}
function close() {
  request++; opened.value = false; reading.value = false; saving.value = false
  original.value = null; rows.value = []; clearConfirmed.value = false
  emit('busy', false)
}
watch([blocked, () => props.revision], () => {
  if (opened.value) { close(); notice.value = '设置或运行状态已变化，请重新打开档位设置。' }
}, { flush: 'sync' })
onBeforeUnmount(() => { alive = false; close() })
async function open() {
  if (blocked.value || opened.value) return
  const revision = props.revision, token = ++request
  opened.value = true; reading.value = true; notice.value = ''; error.value = ''
  emit('busy', true)
  try {
    const data = await invoke<unknown>('hotel_date_editor_state', { revision })
    if (token !== request) return
    const state = readState(data, revision)
    original.value = state; mode.value = state.mode
    rows.value = state.choices.map(row => ({ ...row }))
  } catch { if (token === request) error.value = '无法读取已保存的约会档位。' }
  finally { if (token === request) reading.value = false }
}
const canEdit = computed(() => opened.value && original.value !== null && !blocked.value && !reading.value && !saving.value)
function chooseMode(value: Mode) {
  if (!canEdit.value || (value !== 'single' && value !== 'tiers')) return
  mode.value = value; clearConfirmed.value = false; error.value = ''
}
function check(row: Choice, enabled: boolean) {
  if (canEdit.value && mode.value === 'tiers' && !row.locked) { row.enabled = enabled; error.value = '' }
}
function count(row: Choice, value: number | null) {
  if (canEdit.value && mode.value === 'tiers' && !row.locked && row.enabled && whole(value, 0, 10)) {
    row.times = value; error.value = ''
  }
}
const selections = [
  { key: 'high', label: '只选 200 档' }, { key: 'low', label: '只选 100 档' },
  { key: 'all', label: '全选' }, { key: 'none', label: '全不选' },
] as const
function bulk(key: 'high' | 'low' | 'all' | 'none' | 'default') {
  if (!canEdit.value || mode.value !== 'tiers') return
  for (const row of rows.value) {
    if (row.locked) continue
    check(row, key === 'all' || key === 'high' && row.diamonds >= 200 ||
      key === 'low' && row.diamonds < 200 || key === 'default' && row.defaultEnabled)
    if (key === 'default') row.times = 5
  }
}
const totals = computed(() => rows.value.reduce((out, row) => {
  if (row.enabled && !row.locked) { out.runs += row.times; out.diamonds += row.times * row.diamonds }
  return out
}, { runs: original.value?.retainedRuns ?? 0, diamonds: original.value?.retainedDiamonds ?? 0 }))
const changes = computed(() => rows.value.flatMap((row, index) => {
  const saved = original.value?.choices[index]
  return row.locked || !saved || saved.enabled === row.enabled && saved.times === row.times ? [] :
    [{ id: row.id, enabled: row.enabled, times: row.times }]
}))
const removesTiers = computed(() => original.value?.mode === 'tiers' && mode.value === 'single')
const canSave = computed(() => canEdit.value && (removesTiers.value ? clearConfirmed.value :
  mode.value === 'tiers' && (original.value?.mode === 'single' || changes.value.length > 0)))
async function save() {
  if (!canSave.value) return
  const revision = props.revision, token = request
  const edit: Edit = mode.value === 'single' ? { mode: 'single' } : { mode: 'tiers', choices: changes.value }
  saving.value = true; error.value = ''
  try {
    const saved = await invoke<SettingsSnapshot>('save_hotel_date_tier_settings', { revision, edit })
    if (!saved?.params?.date || (saved.revision !== null && typeof saved.revision !== 'string')) throw Error()
    const active = alive && token === request && !blocked.value
    if (active) close()
    applySavedSettings(saved, revision)
    if (!active) return
    notice.value = '约会档位已保存'; emit('saved')
  } catch {
    if (alive && token === request) error.value = '约会档位保存失败，请核对当前设置后重试。'
  } finally { if (token === request) saving.value = false }
}
function dismiss() { if (!saving.value) close() }
</script>

<template>
  <section v-if="native" class="date-editor" aria-label="约会档位">
    <NButton :disabled="blocked || opened" @click="open"><template #icon><ListChecks :size="15" /></template>约会档位</NButton>
    <p v-if="notice" role="status">{{ notice }}</p>
    <NModal :show="opened" preset="card" title="酒店约会档位" aria-label="酒店约会档位" :mask-closable="false"
      :closable="!saving" :close-on-esc="!saving" :style="{ width: 'min(42rem, calc(100% - 1rem))' }"
      :content-style="{ overflow: 'auto', maxHeight: '65dvh' }" @update:show="value => { if (!value) dismiss() }">
      <p v-if="reading" role="status">读取约会档位...</p>
      <template v-if="original">
        <NRadioGroup :value="mode" :disabled="!canEdit" aria-label="约会档位模式" @update:value="chooseMode">
          <NRadioButton value="single">单档</NRadioButton><NRadioButton value="tiers">多档</NRadioButton>
        </NRadioGroup>
        <template v-if="mode === 'tiers'">
          <div class="date-bulk">
            <NButton v-for="action in selections" :key="action.key" :disabled="!canEdit" size="small" @click="bulk(action.key)">{{ action.label }}</NButton>
            <NButton :disabled="!canEdit" size="small" @click="bulk('default')"><template #icon><RotateCcw :size="14" /></template>恢复档位默认</NButton>
          </div>
          <div v-if="original.retainedRows" role="status">继续保留 {{ original.retainedRows }} 条其他已保存档位，合计 {{ original.retainedRuns }} 次。</div>
          <ul class="date-choices">
            <li v-for="row in rows" :key="row.id">
              <NCheckbox :checked="row.enabled" :disabled="!canEdit || row.locked" :aria-label="`启用 ${row.id}`" @update:checked="value => check(row,value)">
                剧情 {{ row.plot }} · {{ row.diamonds }} 钻档
              </NCheckbox>
              <NInputNumber :value="row.times" :min="0" :max="10" :precision="0"
                :disabled="!canEdit || row.locked || !row.enabled" :input-props="{ 'aria-label': `${row.id} 次数` }" @update:value="value => count(row,value)" />
              <span class="date-branches">{{ row.steps }} 步 · {{ row.choices.join('；') }}<span v-if="row.locked"> · 保留原分支</span></span>
            </li>
          </ul>
          <p role="status">共 {{ totals.runs }} 次，所选分支配置合计 {{ totals.diamonds }} 钻。</p>
          <p v-if="totals.runs > original.dailyLimit" role="status">超过每日 {{ original.dailyLimit }} 次；实际次数取决于剩余次数。</p>
        </template>
        <NCheckbox v-else-if="removesTiers" :checked="clearConfirmed" :disabled="!canEdit" @update:checked="clearConfirmed=$event">
          清除全部已保存档位，改用单档剧情及次数
        </NCheckbox>
      </template>
      <p v-if="error" class="login-error" role="alert">{{ error }}</p>
      <template #footer>
        <div class="date-bulk">
          <NButton :disabled="saving" @click="dismiss">取消</NButton>
          <NButton type="primary" :disabled="!canSave" :loading="saving" @click="save"><template #icon><Save :size="15" /></template>保存档位设置</NButton>
        </div>
      </template>
    </NModal>
  </section>
</template>

<style scoped>
.date-bulk{display:flex;flex-wrap:wrap;gap:8px;margin-block:8px}
.date-choices{list-style:none;padding:0;margin-block:8px}
.date-choices li{display:grid;grid-template-columns:minmax(0,1fr) 7rem;gap:4px 8px;align-items:center;padding:8px 0;border-bottom:1px solid var(--n-border-color)}
.date-branches{grid-column:1/-1;overflow-wrap:anywhere}
</style>
