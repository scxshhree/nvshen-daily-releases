import rules from '../data/guildsecret-native-rules.json'

const bosses = new Map(Object.values(rules.bosses).map(boss => [boss.id, {
  id: boss.id,
  label: `${boss.name} · ${boss.difficulty}`,
  cost: boss.activeCost,
}]))

export const guildsecretBossOptions = [
  { value: 0, label: '未选择领主' },
  ...[...bosses.values()].sort((a, b) => a.id - b.id).map(boss => ({ value: boss.id, label: boss.label })),
]

export function guildsecretBoss(id: unknown) {
  return typeof id === 'number' ? bosses.get(id) : undefined
}
